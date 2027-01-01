package com.dest1256.d256shell

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import androidx.fragment.app.FragmentActivity
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import kotlin.concurrent.thread

@InvokeArg
class Args {
  var on: Boolean = false
  var color: String = ""
  var dark: Boolean = true
  var count: Int = 0
  var title: String = ""
  var text: String = ""
  var channel: String = ""
  var purpose: String = ""
  var dir: String = ""
  var id: String = ""
  var secret: String = ""
  var paths: List<String>? = null
}

/** What the page asks of Android (`ui/src/mobile/native.ts`). */
@TauriPlugin
class NativePlugin(private val first: Activity) : Plugin(first) {
  // not the activity the plugin was made with: that one may be gone, and its window with it
  private val activity: Activity get() = MainActivity.current ?: first
  private val files = FileExchange(first.applicationContext)
  private val phone = PhoneInfo(first.applicationContext)
  private val bio: FingerprintKey get() = FingerprintKey(activity as FragmentActivity)
  private var loaded: WebView? = null
  private val web: WebView? get() = MainActivity.current?.web ?: loaded
  private val targets = HashMap<String, Uri>()
  private var shared = ArrayList<Uri>()
  private var askedNotifications = false
  private var alive: Intent? = null

  override fun load(webView: WebView) {
    loaded = webView
    collect(activity.intent)
  }

  override fun onResume() {
    // Back from a window of the system: the page does not always learn it was covered
    web?.post { web?.evaluateJavascript("window.dispatchEvent(new Event('d256-resume'))", null) }
    // the permission for notifications may just have been given: show the one of the service
    alive?.let { ContextCompat.startForegroundService(activity, it) }
  }

  override fun onNewIntent(intent: Intent) {
    collect(intent)
    if (shared.isNotEmpty()) web?.post { web?.evaluateJavascript("window.__d256Shared && window.__d256Shared()", null) }
  }

  @Suppress("DEPRECATION")
  private fun collect(intent: Intent?) {
    when (intent?.action) {
      Intent.ACTION_SEND -> (intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))?.let { shared.add(it) }
      Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.let { shared.addAll(it) }
      else -> return
    }
    // taken once: a turn of the screen must not offer the same files again
    intent.action = Intent.ACTION_MAIN
  }

  private fun args(invoke: Invoke): Args = invoke.parseArgs(Args::class.java)

  /** Work that may take long runs aside; what goes wrong is told to the page. */
  private fun aside(invoke: Invoke, work: () -> JSObject) {
    thread {
      try {
        invoke.resolve(work())
      } catch (e: Exception) {
        invoke.reject(e.message ?: e.javaClass.simpleName)
      }
    }
  }

  @Command
  fun info(invoke: Invoke) {
    invoke.resolve(JSObject().put("sdk", Build.VERSION.SDK_INT))
  }

  @Command
  fun secure(invoke: Invoke) {
    val on = args(invoke).on
    activity.runOnUiThread {
      if (on) activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
      else activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
      invoke.resolve(JSObject())
    }
  }

  /** The strips behind the system bars take the colour of the program theme. */
  @Command
  fun bars(invoke: Invoke) {
    val a = args(invoke)
    activity.runOnUiThread {
      try {
        activity.window.setBackgroundDrawable(ColorDrawable(Color.parseColor(a.color)))
      } catch (_: IllegalArgumentException) {
      }
      WindowCompat.getInsetsController(activity.window, activity.window.decorView).apply {
        isAppearanceLightStatusBars = !a.dark
        isAppearanceLightNavigationBars = !a.dark
      }
      invoke.resolve(JSObject())
    }
  }

  @Command
  fun keepAlive(invoke: Invoke) {
    val a = args(invoke)
    val intent = Intent(activity, KeepAliveService::class.java)
    if (a.count <= 0) {
      alive = null
      activity.stopService(intent)
    } else {
      if (Build.VERSION.SDK_INT >= 33 && !askedNotifications &&
        ContextCompat.checkSelfPermission(activity, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
      ) {
        askedNotifications = true
        ActivityCompat.requestPermissions(activity, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
      }
      intent.putExtra("title", a.title).putExtra("text", a.text).putExtra("channel", a.channel)
      alive = intent
      ContextCompat.startForegroundService(activity, intent)
    }
    invoke.resolve(JSObject())
  }

  @Command
  fun pickFiles(invoke: Invoke) {
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
      .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
    startActivityForResult(invoke, intent, "filesPicked")
  }

  @ActivityCallback
  fun filesPicked(invoke: Invoke, result: ActivityResult) {
    val data = result.data
    val uris = ArrayList<Uri>()
    data?.clipData?.let { clip -> for (i in 0 until clip.itemCount) uris.add(clip.getItemAt(i).uri) }
    if (uris.isEmpty()) data?.data?.let { uris.add(it) }
    aside(invoke) { JSObject().put("files", copied(uris)) }
  }

  private fun copied(uris: List<Uri>): JSArray {
    val out = JSArray()
    for (uri in uris) {
      val file = files.copyIn(uri)
      out.put(JSObject().put("path", file.path).put("name", file.name))
    }
    return out
  }

  @Command
  fun pickFolder(invoke: Invoke) {
    if (args(invoke).purpose == "share") {
      invoke.resolve(JSObject().put("dir", files.newDir("share").path))
      return
    }
    startActivityForResult(invoke, Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), "folderPicked")
  }

  @ActivityCallback
  fun folderPicked(invoke: Invoke, result: ActivityResult) {
    val tree = result.data?.data
    if (tree == null) {
      invoke.resolve(JSObject())
      return
    }
    if (args(invoke).purpose == "upload") {
      aside(invoke) { JSObject().put("dir", files.copyTreeIn(tree).path) }
    } else {
      val dir = files.newDir("down").path
      targets[dir] = tree
      invoke.resolve(JSObject().put("dir", dir))
    }
  }

  @Command
  fun exportFiles(invoke: Invoke) {
    val a = args(invoke)
    aside(invoke) {
      val tree = targets.remove(a.dir)
      val dir = files.inside(a.dir)
      JSObject().put("count", if (tree != null && dir != null) files.export(dir, tree) else 0)
    }
  }

  @Command
  fun share(invoke: Invoke) {
    val dir = files.inside(args(invoke).dir)
    val list = ArrayList<Uri>()
    dir?.walkTopDown()?.filter { it.isFile }?.forEach {
      list.add(FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", it))
    }
    if (list.isNotEmpty()) {
      val send = Intent(Intent.ACTION_SEND_MULTIPLE).setType("*/*")
        .putParcelableArrayListExtra(Intent.EXTRA_STREAM, list)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      val clip = ClipData.newRawUri("", list[0])
      for (uri in list.drop(1)) clip.addItem(ClipData.Item(uri))
      send.clipData = clip
      // not back into this app: its own files are refused on the way in (see FileExchange.copyIn)
      val chooser = Intent.createChooser(send, null)
        .putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, arrayOf(ComponentName(activity, MainActivity::class.java)))
      activity.startActivity(chooser)
    }
    invoke.resolve(JSObject())
  }

  @Command
  fun takeShared(invoke: Invoke) {
    val uris = shared
    shared = ArrayList()
    aside(invoke) { JSObject().put("files", copied(uris)) }
  }

  /** Without paths: everything left over from earlier (at start). */
  @Command
  fun discard(invoke: Invoke) {
    val paths = args(invoke).paths
    aside(invoke) {
      if (paths == null) files.discardAll() else paths.forEach { p -> files.inside(p)?.deleteRecursively() }
      JSObject()
    }
  }

  @Command
  fun clipboardRead(invoke: Invoke) {
    val clip = (activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).primaryClip
    val text = if (clip != null && clip.itemCount > 0) clip.getItemAt(0).coerceToText(activity).toString() else ""
    invoke.resolve(JSObject().put("text", text))
  }

  @Command
  fun clipboardWrite(invoke: Invoke) {
    val text = args(invoke).text
    (activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("d256 Shell", text))
    invoke.resolve(JSObject())
  }

  @Command
  fun bioAvailable(invoke: Invoke) {
    invoke.resolve(JSObject().put("available", bio.available()).put("enrolled", bio.enrolled()))
  }

  @Command
  fun bioStore(invoke: Invoke) {
    bio.save(args(invoke).secret) { ok -> invoke.resolve(JSObject().put("stored", ok)) }
  }

  @Command
  fun bioRead(invoke: Invoke) {
    bio.read { secret, reason ->
      val out = JSObject()
      if (secret != null) out.put("secret", secret) else out.put("reason", reason)
      invoke.resolve(out)
    }
  }

  @Command
  fun bioPasswordTyped(invoke: Invoke) {
    bio.passwordTyped()
    invoke.resolve(JSObject())
  }

  @Command
  fun bioClear(invoke: Invoke) {
    bio.clear()
    invoke.resolve(JSObject())
  }

  @Command
  fun phoneStats(invoke: Invoke) {
    aside(invoke) { phone.stats() }
  }

  @Command
  fun phoneApps(invoke: Invoke) {
    aside(invoke) { phone.apps() }
  }

  @Command
  fun openUsageSettings(invoke: Invoke) {
    activity.startActivity(Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS))
    invoke.resolve(JSObject())
  }

  @Command
  fun appSettings(invoke: Invoke) {
    activity.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", args(invoke).id, null)))
    invoke.resolve(JSObject())
  }
}
