package com.elvalabs.chord

import android.app.Activity
import android.app.KeyguardManager
import android.app.admin.DevicePolicyManager
import android.content.ActivityNotFoundException
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.provider.Settings
import android.view.ViewTreeObserver
import android.view.WindowManager
import android.webkit.WebView
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class FollowArgs {
  lateinit var channel: Channel
}

@InvokeArg
class ShieldArgs {
  var on: Boolean = true
}

/**
 * What the phone's system says to the app's Rust: whether the phone is locked and has a screen lock, and the
 * network it is on, asked for or followed; the shield that keeps the app's screen out of the recent apps and
 * screenshots; and the settings where a screen lock is set. The screen going off counts as the phone locking. The
 * phone counts as unlocked once the keyguard is gone and the app's window has the focus again, since the prompt that
 * follows is cancelled if it is shown sooner. The page has no permission to call any of it; only the app's Rust does.
 */
@TauriPlugin
class SystemPlugin(private val activity: Activity) : Plugin(activity) {
  private val keyguard = activity.getSystemService(KeyguardManager::class.java)
  private val connectivity = activity.getSystemService(ConnectivityManager::class.java)
  @Volatile private var channel: Channel? = null
  @Volatile private var secured: Boolean? = null
  /** The phone locked and has not been reported unlocked since. */
  @Volatile private var lockedSince = false

  private val screen = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
      when (intent.action) {
        Intent.ACTION_SCREEN_OFF -> {
          lockedSince = true
          send(JSObject().put("kind", "lock").put("locked", true))
        }
      }
    }
  }

  private val networks = object : ConnectivityManager.NetworkCallback() {
    override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) = sendNetwork()
    override fun onLost(network: Network) = sendNetwork()
  }

  override fun load(webView: WebView) {
    val filter = IntentFilter().apply {
      addAction(Intent.ACTION_SCREEN_OFF)
    }
    ContextCompat.registerReceiver(activity, screen, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    connectivity.registerDefaultNetworkCallback(networks)
    activity.window.decorView.viewTreeObserver.addOnWindowFocusChangeListener(focus)
  }

  private val focus = ViewTreeObserver.OnWindowFocusChangeListener { focused ->
    if (focused && !keyguard.isKeyguardLocked) reportUnlocked()
  }

  override fun onDestroy() {
    activity.unregisterReceiver(screen)
    activity.window.decorView.viewTreeObserver.removeOnWindowFocusChangeListener(focus)
    connectivity.unregisterNetworkCallback(networks)
  }

  /** A screen lock set or removed in the settings is heard when the app comes back. */
  override fun onResume() {
    val now = keyguard.isDeviceSecure
    if (secured != now) {
      secured = now
      send(JSObject().put("kind", "secured").put("secured", now))
    }
  }

  private fun reportUnlocked() {
    if (!lockedSince) return
    lockedSince = false
    send(JSObject().put("kind", "lock").put("locked", false))
  }

  private fun send(change: JSObject) {
    channel?.send(change)
  }

  private fun online(): Pair<Boolean, Boolean> {
    val capabilities = connectivity.getNetworkCapabilities(connectivity.activeNetwork)
      ?: return Pair(false, false)
    val online = capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
    val metered = !capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
    return Pair(online, metered)
  }

  private fun sendNetwork() {
    val (online, metered) = online()
    send(JSObject().put("kind", "network").put("online", online).put("metered", metered))
  }

  @Command
  fun state(invoke: Invoke) {
    val (online, metered) = online()
    invoke.resolve(
      JSObject()
        .put("locked", keyguard.isDeviceLocked)
        .put("secured", keyguard.isDeviceSecure)
        .put("online", online)
        .put("metered", metered)
    )
  }

  @Command
  fun follow(invoke: Invoke) {
    channel = invoke.parseArgs(FollowArgs::class.java).channel
    secured = keyguard.isDeviceSecure
    invoke.resolve()
  }

  @Command
  fun shield(invoke: Invoke) {
    val on = invoke.parseArgs(ShieldArgs::class.java).on
    activity.runOnUiThread {
      if (on) {
        activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
      } else {
        activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
      }
      invoke.resolve()
    }
  }

  @Command
  fun openLockSettings(invoke: Invoke) {
    for (action in listOf(DevicePolicyManager.ACTION_SET_NEW_PASSWORD, Settings.ACTION_SECURITY_SETTINGS)) {
      try {
        activity.startActivity(Intent(action))
        invoke.resolve()
        return
      } catch (_: ActivityNotFoundException) {
      }
    }
    invoke.reject("The settings did not open")
  }
}
