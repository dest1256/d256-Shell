package com.dest1256.d256shell

import android.app.AlertDialog
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.WebViewCompat

/** The oldest Android System WebView the interface runs in. */
private const val MIN_WEBVIEW = 110

/** So many failures of the screen within [CRASH_WINDOW_MS] and it is not drawn again without asking. */
private const val CRASH_LIMIT = 3
private const val CRASH_WINDOW_MS = 60_000L

class MainActivity : TauriActivity() {
  companion object {
    /** The activity on screen now. Android may replace it while the plugins live on. */
    var current: MainActivity? = null
      private set

    /** When the render process of the screen died lately: it outlives the activity that is made again. */
    private val crashes = ArrayDeque<Long>()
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
    // the page of a window that is gone must not run on beside the new one: both would answer for the sessions
    web?.let {
      (it.parent as? ViewGroup)?.removeView(it)
      it.destroy()
      web = null
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    web = webView
    // after the client of Tauri is set; the system tells of a dead render process since Android 8
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      webView.post {
        if (web === webView) webView.webViewClient = SurvivingWebViewClient(webView.webViewClient, ::renderGone)
      }
    }
  }

  /** The render process of the WebView is gone (it crashed, or the system took its memory). The program, its
   * connections and terminals run on: the screen is made again and the page takes them over. */
  private fun renderGone(view: WebView) {
    (view.parent as? ViewGroup)?.removeView(view)
    if (web === view) web = null
    view.destroy()
    val now = SystemClock.elapsedRealtime()
    crashes.addLast(now)
    while (crashes.first() < now - CRASH_WINDOW_MS) crashes.removeFirst()
    if (crashes.size <= CRASH_LIMIT) return recreate()
    AlertDialog.Builder(this)
      .setTitle(R.string.screen_failed_title)
      .setMessage(R.string.screen_failed_text)
      .setCancelable(false)
      .setPositiveButton(R.string.screen_failed_retry) { _, _ ->
        crashes.clear()
        recreate()
      }
      .setNegativeButton(R.string.screen_failed_background) { _, _ -> moveTaskToBack(true) }
      .show()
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
