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
import androidx.appcompat.app.AppCompatActivity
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
 *
 * There is one plugin for the process's life, while Android makes the activity again when a setting such as the font
 * size changes. What the phone says is therefore heard through the app's own context, and what belongs to a window, its
 * focus and the shield, is put on each activity as it comes to the front.
 */
@TauriPlugin
class SystemPlugin(activity: Activity) : Plugin(activity) {
  private val app = activity.applicationContext
  private val keyguard = app.getSystemService(KeyguardManager::class.java)
  private val connectivity = app.getSystemService(ConnectivityManager::class.java)
  /** The activity there is now, or none between two. Read and written on the main thread. */
  private var shown: MainActivity? = null
  /** Whether the lock holds the shield up, for the next activity too. Read and written on the main thread. */
  private var shield = true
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

  private val focus = ViewTreeObserver.OnWindowFocusChangeListener { focused ->
    if (!focused) return@OnWindowFocusChangeListener
    reportSecured()
    if (!keyguard.isKeyguardLocked) reportUnlocked()
  }

  init {
    val filter = IntentFilter(Intent.ACTION_SCREEN_OFF)
    ContextCompat.registerReceiver(app, screen, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    connectivity.registerDefaultNetworkCallback(networks)
    attach(activity as MainActivity)
  }

  private fun attach(activity: MainActivity) {
    shown = activity
    activity.window.decorView.viewTreeObserver.addOnWindowFocusChangeListener(focus)
    activity.shield(shield)
  }

  override fun onResume(activity: AppCompatActivity) {
    if (activity is MainActivity && activity !== shown) attach(activity)
    reportSecured()
  }

  override fun onDestroy(activity: AppCompatActivity) {
    if (activity !== shown) return
    activity.window.decorView.viewTreeObserver.removeOnWindowFocusChangeListener(focus)
    shown = null
  }

  /** A screen lock set or removed in the settings is heard when the app comes back or its window takes the focus. */
  private fun reportSecured() {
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
    shield = invoke.parseArgs(ShieldArgs::class.java).on
    shown?.shield(shield)
    invoke.resolve()
  }

  @Command
  fun openLockSettings(invoke: Invoke) {
    val activity = shown ?: return invoke.reject("The app is not on screen")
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
