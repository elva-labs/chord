package com.elvalabs.chord

import android.app.Activity
import android.app.KeyguardManager
import android.app.admin.DevicePolicyManager
import android.content.ActivityNotFoundException
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.PowerManager
import android.os.UserManager
import android.provider.Settings
import android.view.ViewTreeObserver
import androidx.camera.lifecycle.ProcessCameraProvider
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
  var direct = false
}

@InvokeArg
class LocalArgs {
  lateinit var device: String
}

@InvokeArg
class ShieldArgs {
  var on: Boolean = true
}

@InvokeArg
class UncoverArgs {
  var cover: Int = 0
}

/** The broadcast the plugin sends the app itself, with the number of the cover it is for. */
private const val SETTLE = "com.elvalabs.chord.SETTLE"
private const val COVER = "cover"

/** Google's services, which the manifest names among the packages the app may see. */
private const val GOOGLE_SERVICES = "com.google.android.gms"

/**
 * Whether the phone is locked. Android can go on saying that the device is locked after the person at the phone has
 * passed the keyguard, until it is locked and unlocked again. With the screen on and no keyguard on it, not even one
 * under an activity shown over it, the phone is in use. A profile, such as one for work, can have a lock of its own that
 * locks it with the screen on and no keyguard, so there Android's word stands.
 */
internal fun deviceLocked(deviceLocked: Boolean, keyguardUp: Boolean, screenOn: Boolean, profile: Boolean): Boolean =
  deviceLocked && (keyguardUp || !screenOn || profile)

internal fun deviceLocked(app: Context): Boolean {
  val keyguard = app.getSystemService(KeyguardManager::class.java)
  val screenOn = app.getSystemService(PowerManager::class.java).isInteractive
  val profile = app.getSystemService(UserManager::class.java).isProfile
  return deviceLocked(keyguard.isDeviceLocked, keyguard.isKeyguardLocked, screenOn, profile)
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
 *
 * A screen-off may reach the app after its window has the focus again: up to Android 13 it goes to one app at a time,
 * behind any slow to take it, and from Android 14 it is held back from an app Android has cached until the app is in
 * use. So the activity is covered whenever it leaves the screen, and as it comes back the plugin sends the app a
 * broadcast of its own. That is ordered and in the foreground's queue, as the screen-off is up to Android 13, where a
 * broadcast that is not ordered overtakes those that are. So it arrives behind any screen-off already sent, the Rust
 * passes it on behind the changes those made, and the cover is lifted once the page has drawn what those left it at.
 */
@TauriPlugin
class SystemPlugin(activity: Activity) : Plugin(activity) {
  private val app = activity.applicationContext
  private val keyguard = app.getSystemService(KeyguardManager::class.java)
  private val power = app.getSystemService(PowerManager::class.java)
  private val connectivity = app.getSystemService(ConnectivityManager::class.java)
  /** The activity there is now, or none between two. Read and written on the main thread. */
  private var shown: MainActivity? = null
  /** Whether the lock holds the shield up, for the next activity too. Read and written on the main thread. */
  private var shield = true
  /** Counts the covers laid, so a word about an earlier one does not lift the last. Main thread only. */
  private var covers = 0
  @Volatile private var channel: Channel? = null
  @Volatile private var secured: Boolean? = null
  /** The phone locked and has not been reported unlocked since. */
  @Volatile private var lockedSince = false

  private val screen = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
      when (intent.action) {
        Intent.ACTION_SCREEN_OFF -> {
          Notifications.lock(app, true)
          lockedSince = true
          send(JSObject().put("kind", "lock").put("locked", true))
          // Held back until after the phone was unlocked and the window took the focus, which says nothing more.
          val focused = shown?.window?.decorView?.hasWindowFocus() == true
          if (power.isInteractive && focused && !keyguard.isKeyguardLocked) reportUnlocked()
        }
        SETTLE -> {
          val cover = intent.getIntExtra(COVER, 0)
          // With no one following, the app never opened and the page has nothing to hide.
          if (channel == null) uncover(cover) else send(JSObject().put("kind", "settled").put("cover", cover))
        }
      }
    }
  }

  @Volatile private var direct = false
  private var lastLocal: LocalNetwork? = null
  private var lastDefault: Network? = null

  /** A change of default already reaches the runner through sendNetwork. */
  @Synchronized private fun localChanged(network: Network?) {
    if (!direct) return
    val current = network?.let { localNetwork(connectivity) }
    if (current != lastLocal && (network == lastDefault || current == null)) {
      send(JSObject().put("kind", "localNetwork"))
    }
    lastLocal = current
    lastDefault = network
  }

  private val networks = object : ConnectivityManager.NetworkCallback() {
    override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
      localChanged(network)
      sendNetwork(network)
    }
    override fun onLinkPropertiesChanged(network: Network, properties: android.net.LinkProperties) = localChanged(network)
    override fun onLost(network: Network) {
      localChanged(null)
      sendNetwork()
    }
  }

  private val focus = ViewTreeObserver.OnWindowFocusChangeListener { focused ->
    if (!focused) return@OnWindowFocusChangeListener
    reportSecured()
    if (!keyguard.isKeyguardLocked) reportUnlocked()
  }

  init {
    // Not for the screen going on: Android drops a screen-off it holds back for a receiver that hears both.
    val filter = IntentFilter(Intent.ACTION_SCREEN_OFF).apply { addAction(SETTLE) }
    ContextCompat.registerReceiver(app, screen, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    connectivity.registerDefaultNetworkCallback(networks)
    attach(activity as MainActivity)
  }

  private fun followView(activity: MainActivity) {
    activity.directEnabled = direct
    activity.localQuestion.follow(if (direct) { device ->
      send(JSObject().put("kind", "viewing").put("device", device))
    } else null)
  }

  private fun attach(activity: MainActivity) {
    shown?.localQuestion?.follow(null)
    shown = activity
    followView(activity)
    activity.localGrant = { send(JSObject().put("kind", "localGrant")) }
    activity.window.decorView.viewTreeObserver.addOnWindowFocusChangeListener(focus)
    activity.shield(shield)
  }

  override fun onResume(activity: AppCompatActivity) {
    if (activity is MainActivity && activity !== shown) {
      attach(activity)
      cover(activity)
    }
    send(JSObject().put("kind", "foreground").put("foreground", true))
    reportSecured()
    if (shown?.covered == true) {
      val settle = Intent(SETTLE).setPackage(app.packageName).putExtra(COVER, covers)
      // Ordered and in the foreground's queue, so it does not overtake a screen-off.
      app.sendOrderedBroadcast(settle.addFlags(Intent.FLAG_RECEIVER_FOREGROUND), null)
    }
  }

  override fun onStop(activity: AppCompatActivity) {
    send(JSObject().put("kind", "foreground").put("foreground", false))
    if (activity is MainActivity && activity === shown) cover(activity)
  }

  private fun cover(activity: MainActivity) {
    covers += 1
    activity.covered = true
  }

  private fun uncover(cover: Int) {
    val activity = shown ?: return
    activity.whenDrawn { if (cover == covers) activity.covered = false }
  }

  override fun onDestroy(activity: AppCompatActivity) {
    if (activity !== shown) return
    activity.window.decorView.viewTreeObserver.removeOnWindowFocusChangeListener(focus)
    shown?.localQuestion?.follow(null)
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

  private fun online(network: Network? = connectivity.activeNetwork): Triple<Boolean, Boolean, Long> {
    val capabilities = connectivity.getNetworkCapabilities(network)
      ?: return Triple(false, false, 0L)
    val online = capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
    val metered = !capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
    return Triple(online, metered, network?.networkHandle ?: 0L)
  }

  private fun sendNetwork(network: Network? = connectivity.activeNetwork) {
    val (online, metered, identity) = online(network)
    send(JSObject().put("kind", "network").put("online", online).put("metered", metered).put("identity", identity))
  }

  @Command
  fun localNetwork(invoke: Invoke) {
    val activity = shown
    if (!direct) return invoke.reject("disabled")
    if (activity == null || lockedSince || !activity.inFront()) return invoke.reject("locked")
    val permission = activity.localState()
    if (permission != LocalPermission.ALLOWED && permission != LocalPermission.FIRST) return invoke.reject("denied")
    var reason = "interface"
    val local = localNetwork(connectivity) { reason = it } ?: return invoke.reject(reason)
    invoke.resolve(local.report(permission == LocalPermission.ALLOWED))
  }

  @Command
  fun requestLocal(invoke: Invoke) {
    val device = invoke.parseArgs(LocalArgs::class.java).device
    if (!direct || lockedSince || localNetwork(connectivity) == null || shown?.askLocal(device) != true) {
      return invoke.reject("deferred")
    }
    invoke.resolve()
  }

  @Command
  fun noBackupFolder(invoke: Invoke) {
    invoke.resolve(JSObject().put("path", app.noBackupFilesDir.absolutePath))
  }

  @Command
  fun state(invoke: Invoke) {
    val (online, metered, identity) = online()
    invoke.resolve(
      JSObject()
        .put("locked", deviceLocked(app))
        .put("secured", keyguard.isDeviceSecure)
        .put("online", online)
        .put("metered", metered)
        .put("identity", identity)
    )
  }

  /**
   * The phone itself: the name its owner gave it, or its model, whether it has a camera, and whether Google's
   * services, which the barcode scanner reads codes with, are installed.
   */
  /** Runs after the scanner's provider listener on the same main executor. */
  @Command
  fun settleCamera(invoke: Invoke) {
    val provider = ProcessCameraProvider.getInstance(app)
    provider.addListener({ invoke.resolve() }, ContextCompat.getMainExecutor(app))
  }

  @Command
  fun device(invoke: Invoke) {
    val given = Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME)
    val name = if (given.isNullOrBlank()) Build.MODEL else given
    val packages = app.packageManager
    val services = try {
      packages.getApplicationInfo(GOOGLE_SERVICES, 0).enabled
    } catch (_: PackageManager.NameNotFoundException) {
      false
    }
    invoke.resolve(
      JSObject()
        .put("name", name)
        .put("camera", packages.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY))
        .put("services", services)
    )
  }

  @Command
  fun follow(invoke: Invoke) {
    val args = invoke.parseArgs(FollowArgs::class.java)
    channel = args.channel
    direct = args.direct
    shown?.let(::followView)
    localChanged(connectivity.activeNetwork)
    secured = keyguard.isDeviceSecure
    invoke.resolve()
  }

  @Command
  fun shield(invoke: Invoke) {
    shield = invoke.parseArgs(ShieldArgs::class.java).on
    Notifications.lock(app, shield)
    shown?.shield(shield)
    invoke.resolve()
  }

  /** The page has heard every change sent before the broadcast that named this cover. */
  @Command
  fun uncover(invoke: Invoke) {
    uncover(invoke.parseArgs(UncoverArgs::class.java).cover)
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
