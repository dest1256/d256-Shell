package com.dest1256.d256shell

import android.app.ActivityManager
import android.app.AppOpsManager
import android.app.usage.NetworkStats
import android.app.usage.NetworkStatsManager
import android.app.usage.StorageStatsManager
import android.app.usage.UsageStatsManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.TrafficStats
import android.os.BatteryManager
import android.os.Build
import android.os.Environment
import android.os.PowerManager
import android.os.Process
import android.os.StatFs
import android.os.SystemClock
import android.os.storage.StorageManager
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import org.json.JSONObject
import java.io.File

private const val DAYS = 7

/**
 * What Android tells about the phone. A figure that the system does not give is left out (never a zero in its place).
 * Nothing here is logged or sent anywhere: it goes to the page that shows it.
 */
class PhoneInfo(private val context: Context) {
  fun stats(): JSObject {
    val out = JSObject()
    val memory = ActivityManager.MemoryInfo()
    (context.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager).getMemoryInfo(memory)
    if (memory.totalMem > 0) out.put("mem", JSObject().put("total", memory.totalMem).put("available", memory.availMem))
    try {
      val fs = StatFs(Environment.getDataDirectory().path)
      out.put("storage", JSObject().put("total", fs.totalBytes).put("free", fs.availableBytes))
    } catch (_: Exception) {
    }
    battery()?.let { out.put("battery", it) }
    val rx = TrafficStats.getTotalRxBytes()
    val tx = TrafficStats.getTotalTxBytes()
    if (rx != TrafficStats.UNSUPPORTED.toLong() && tx != TrafficStats.UNSUPPORTED.toLong()) {
      out.put("net", JSObject().put("rx", rx).put("tx", tx))
    }
    cores()?.let { out.put("cores_mhz", it) }
    if (Build.VERSION.SDK_INT >= 29) {
      out.put("thermal", (context.getSystemService(Context.POWER_SERVICE) as PowerManager).currentThermalStatus)
    }
    out.put("uptime", SystemClock.elapsedRealtime() / 1000)
    return out
  }

  private fun battery(): JSObject? {
    val state = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) ?: return null
    if (!state.getBooleanExtra(BatteryManager.EXTRA_PRESENT, true)) return null
    val out = JSObject()
    val level = state.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
    val scale = state.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
    if (level >= 0 && scale > 0) out.put("percent", level * 100 / scale)
    val temperature = state.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, Int.MIN_VALUE)
    if (temperature != Int.MIN_VALUE && temperature != 0) out.put("temperature", temperature / 10.0)
    val status = state.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
    if (status > BatteryManager.BATTERY_STATUS_UNKNOWN) {
      out.put("charging", status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL)
    }
    val manager = context.getSystemService(Context.BATTERY_SERVICE) as BatteryManager
    val current = manager.getIntProperty(BatteryManager.BATTERY_PROPERTY_CURRENT_NOW)
    if (current != Int.MIN_VALUE && current != 0) out.put("current_ua", current)
    return out
  }

  /** The current frequency of every core, where the system lets it be read (it is not the load). */
  private fun cores(): JSArray? {
    val out = JSArray()
    var any = false
    for (i in 0 until Runtime.getRuntime().availableProcessors()) {
      val khz = try {
        File("/sys/devices/system/cpu/cpu$i/cpufreq/scaling_cur_freq").readText().trim().toLong()
      } catch (_: Exception) {
        null
      }
      // (an emulator answers with a few kHz: that is no frequency)
      if (khz != null && khz >= 1000) {
        out.put(khz / 1000)
        any = true
      } else {
        out.put(JSONObject.NULL)
      }
    }
    return if (any) out else null
  }

  @Suppress("DEPRECATION")
  fun usageAllowed(): Boolean {
    val ops = context.getSystemService(Context.APP_OPS_SERVICE) as AppOpsManager
    val mode = if (Build.VERSION.SDK_INT >= 29) {
      ops.unsafeCheckOpNoThrow(AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), context.packageName)
    } else {
      ops.checkOpNoThrow(AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), context.packageName)
    }
    return mode == AppOpsManager.MODE_ALLOWED
  }

  fun apps(): JSObject {
    val out = JSObject().put("access", usageAllowed()).put("days", DAYS)
    if (!usageAllowed()) return out
    val now = System.currentTimeMillis()
    val from = now - DAYS * 24L * 3600 * 1000
    val usage = (context.getSystemService(Context.USAGE_STATS_SERVICE) as UsageStatsManager).queryAndAggregateUsageStats(from, now)
    val wifi = traffic(ConnectivityManager.TYPE_WIFI, from, now)
    val mobile = traffic(ConnectivityManager.TYPE_MOBILE, from, now)
    out.put("mobile", mobile != null)
    val manager = context.packageManager
    val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val apps = JSArray()
    val seen = HashSet<String>()
    for (info in manager.queryIntentActivities(launcher, 0)) {
      val app = info.activityInfo.applicationInfo
      if (!seen.add(app.packageName)) continue
      val row = JSObject().put("id", app.packageName).put("name", manager.getApplicationLabel(app).toString())
      usage[app.packageName]?.let {
        row.put("used_ms", it.totalTimeInForeground)
        if (it.lastTimeUsed > from) row.put("last_used", it.lastTimeUsed)
      }
      if (Build.VERSION.SDK_INT >= 26) {
        try {
          val storage = context.getSystemService(Context.STORAGE_STATS_SERVICE) as StorageStatsManager
          val s = storage.queryStatsForPackage(StorageManager.UUID_DEFAULT, app.packageName, Process.myUserHandle())
          row.put("size", s.appBytes + s.dataBytes)
        } catch (_: Exception) {
        }
      }
      if (wifi != null || mobile != null) {
        row.put("traffic", (wifi?.get(app.uid) ?: 0L) + (mobile?.get(app.uid) ?: 0L))
      }
      apps.put(row)
    }
    return out.put("apps", apps)
  }

  /** Bytes by user id; null where the system does not give them. */
  private fun traffic(type: Int, from: Long, to: Long): Map<Int, Long>? = try {
    val manager = context.getSystemService(Context.NETWORK_STATS_SERVICE) as NetworkStatsManager
    val stats = manager.querySummary(type, null, from, to)
    val sum = HashMap<Int, Long>()
    val bucket = NetworkStats.Bucket()
    while (stats.hasNextBucket()) {
      stats.getNextBucket(bucket)
      sum[bucket.uid] = (sum[bucket.uid] ?: 0L) + bucket.rxBytes + bucket.txBytes
    }
    stats.close()
    sum
  } catch (_: Exception) {
    null
  }
}
