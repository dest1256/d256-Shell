package com.dest1256.d256shell

import android.app.AlertDialog
import android.os.Bundle
import android.view.View
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.WebViewCompat

/** The oldest Android System WebView the interface runs in. */
private const val MIN_WEBVIEW = 110

class MainActivity : TauriActivity() {
  companion object {
    /** The activity on screen now. Android may replace it while the plugins live on. */
    var current: MainActivity? = null
      private set
  }

  var web: WebView? = null
    private set

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    current = this
    // the system bars and the phone keyboard take their room from the page: nothing of it hides under them
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val i = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime()
      )
      view.setPadding(i.left, i.top, i.right, i.bottom)
      WindowInsetsCompat.CONSUMED
    }
    // "Back" closes what is open in the page; with nothing left the app goes to the background, its sessions stay
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val w = web ?: return run { moveTaskToBack(true) }
        w.evaluateJavascript("!!(window.__d256Back && window.__d256Back())") { handled ->
          if (handled != "true") moveTaskToBack(true)
        }
      }
    })
    checkWebView()
  }

  override fun onDestroy() {
    if (current === this) current = null
    super.onDestroy()
  }

  override fun onWebViewCreate(webView: WebView) {
    web = webView
  }

  private fun checkWebView() {
    val version = WebViewCompat.getCurrentWebViewPackage(this)?.versionName ?: return
    val major = version.substringBefore('.').toIntOrNull() ?: return
    if (major >= MIN_WEBVIEW) return
    AlertDialog.Builder(this)
      .setTitle(R.string.webview_old_title)
      .setMessage(getString(R.string.webview_old_text, MIN_WEBVIEW, version))
      .setPositiveButton(android.R.string.ok, null)
      .show()
  }
}
