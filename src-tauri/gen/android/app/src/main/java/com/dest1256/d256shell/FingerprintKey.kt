package com.dest1256.d256shell

import android.content.Context
import android.provider.Settings
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Fingerprint unlock. What is stored is the key of the vault (never the master password), encrypted by a key of the
 * Android Keystore that works only right after a fingerprint, ends when fingerprints are added, and is not used after a
 * restart of the phone until the password was typed again.
 */
class FingerprintKey(private val activity: FragmentActivity) {
  private val store = activity.getSharedPreferences("d256_bio", Context.MODE_PRIVATE)
  private val strong = BiometricManager.Authenticators.BIOMETRIC_STRONG

  fun available(): Boolean = BiometricManager.from(activity).canAuthenticate(strong) == BiometricManager.BIOMETRIC_SUCCESS

  fun enrolled(): Boolean = store.contains("data")

  private fun bootCount(): Int = Settings.Global.getInt(activity.contentResolver, Settings.Global.BOOT_COUNT, -1)

  fun clear() {
    store.edit().clear().apply()
    keystore().let { if (it.containsAlias(ALIAS)) it.deleteEntry(ALIAS) }
  }

  private fun keystore(): KeyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

  private fun newKey(): SecretKey {
    val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .setUserAuthenticationRequired(true)
      .setInvalidatedByBiometricEnrollment(true)
      .build()
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply { init(spec) }.generateKey()
  }

  /** `done(null)`: the user closed the question. */
  private fun ask(cipher: Cipher, done: (Cipher?) -> Unit) {
    activity.runOnUiThread {
      val callback = object : BiometricPrompt.AuthenticationCallback() {
        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = done(result.cryptoObject?.cipher)
        override fun onAuthenticationError(errorCode: Int, errString: CharSequence) = done(null)
      }
      val info = BiometricPrompt.PromptInfo.Builder()
        .setTitle("d256 Shell")
        .setNegativeButtonText(activity.getString(android.R.string.cancel))
        .setAllowedAuthenticators(strong)
        .build()
      BiometricPrompt(activity, ContextCompat.getMainExecutor(activity), callback)
        .authenticate(info, BiometricPrompt.CryptoObject(cipher))
    }
  }

  fun save(secret: String, done: (Boolean) -> Unit) {
    clear()
    val cipher = Cipher.getInstance(TRANSFORM).apply { init(Cipher.ENCRYPT_MODE, newKey()) }
    ask(cipher) { c ->
      if (c == null) {
        clear()
        done(false)
      } else {
        val data = c.doFinal(secret.toByteArray())
        store.edit()
          .putString("data", Base64.encodeToString(data, Base64.NO_WRAP))
          .putString("iv", Base64.encodeToString(c.iv, Base64.NO_WRAP))
          .putInt("boot", bootCount())
          .apply()
        done(true)
      }
    }
  }

  /** `done(secret, reason)`: reason is "reboot", "changed" or "cancelled" when there is no secret. */
  fun read(done: (String?, String?) -> Unit) {
    val data = store.getString("data", null) ?: return done(null, "none")
    val iv = store.getString("iv", null) ?: return done(null, "none")
    if (store.getInt("boot", -2) != bootCount()) {
      // the password is needed once after a restart; then the fingerprint works again
      return done(null, "reboot")
    }
    val cipher = try {
      val key = keystore().getKey(ALIAS, null) as SecretKey
      Cipher.getInstance(TRANSFORM).apply { init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, Base64.decode(iv, Base64.NO_WRAP))) }
    } catch (e: Exception) {
      clear()
      return done(null, "changed")
    }
    ask(cipher) { c ->
      if (c == null) done(null, "cancelled")
      else done(String(c.doFinal(Base64.decode(data, Base64.NO_WRAP))), null)
    }
  }

  /** The master password was typed: fingerprints are trusted again for this start of the phone. */
  fun passwordTyped() {
    if (enrolled()) store.edit().putInt("boot", bootCount()).apply()
  }

  companion object {
    private const val ALIAS = "d256_vault_key"
    private const val TRANSFORM = "AES/GCM/NoPadding"
  }
}
