package com.elvalabs.chord

import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.activity.result.contract.ActivityResultContracts
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.webkit.ProxyConfig
import androidx.webkit.ProxyController
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.util.UUID
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

/**
 * Hides the page and takes its taps and, with the focus, its keys. A view of its own class, so the device check finds
 * it by name.
 */
class Cover(context: Context) : View(context) {
  init {
    setBackgroundResource(R.color.ground)
    isClickable = true
    isFocusable = true
    isFocusableInTouchMode = true
    defaultFocusHighlightEnabled = false
    importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    visibility = GONE
  }
}

/**
 * The app's one activity. The page is drawn edge to edge, under the system's bars, and learns where they cover it
 * from the bridge this puts on the page as `ChordSystem`: the insets in CSS pixels, read when the page asks and
 * announced with a `chord-insets` event when they change, and the bars' appearance, which the page sets from its
 * own theme. The notification bridge passes only system state and an opaque event id.
 *
 * The window starts shielded from the recent apps and screenshots, before the page draws anything; the app's lock
 * lifts the shield once it is open, through `SystemPlugin`. The recent apps never get a picture of the screen, which
 * the system takes as the app leaves the foreground, before the lock can shield it: from Android 13 the activity
 * turns the picture off, and before that the window is shielded while the app is paused.
 *
 * `SystemPlugin` lays a cover over the page while the page may show more than the lock allows.
 */
class MainActivity : TauriActivity() {
  @Volatile private var insets = """{"top":0,"right":0,"bottom":0,"left":0}"""

  /** Whether the lock holds the shield up. Read and written on the main thread. */
  private var shielded = true

  private lateinit var cover: Cover
  private var page: WebView? = null

  /**
   * Whether the page is covered, which keeps the focus and screen readers off it too. Read and written on the main
   * thread.
   */
  var covered: Boolean
    get() = cover.visibility == View.VISIBLE
    set(on) {
      if (on == covered) return
      // What holds the page, which is there before the page is.
      val content = findViewById<ViewGroup>(android.R.id.content)
      if (on) {
        cover.visibility = View.VISIBLE
        cover.requestFocus()
        content.descendantFocusability = ViewGroup.FOCUS_BLOCK_DESCENDANTS
        content.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
      } else {
        content.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        content.descendantFocusability = ViewGroup.FOCUS_BEFORE_DESCENDANTS
        page?.requestFocus()
        cover.visibility = View.GONE
      }
    }

  @Volatile private var pending: String? = null
  private val permission = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
    Notifications.register(applicationContext)
    changed()
  }
  private var foreground = false
  private var requestingLocal = false
  private var directDevice = ""
  private var free = false
  internal var viewing: ((String) -> Unit)? = null
  internal var localGrant: (() -> Unit)? = null
  private var lastAllowed = false

  private val localLauncher = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
    requestingLocal = false
    refreshLocal()
  }

  private fun refreshLocal() {
    val allowed = localState() == LocalPermission.ALLOWED
    if (allowed && !lastAllowed) localGrant?.invoke()
    lastAllowed = allowed
    page?.evaluateJavascript("window.dispatchEvent(new Event('chord-local'))", null)
  }

  internal fun localState(): LocalPermission = localPermission(
    Build.VERSION.SDK_INT, granted(LOCAL), asks.getBoolean(LOCAL, false), shouldShowRequestPermissionRationale(LOCAL)
  )

  internal fun inFront() = foreground && !shielded && !covered && !deviceLocked(this)

  /** The automatic question needs a current offer and a free conversation. */
  internal fun askLocal(device: String?) {
    if (!inFront() || requestingLocal || !hasWindowFocus()) return
    val state = localState()
    if (device != null) {
      if (!free || device != directDevice || state != LocalPermission.FIRST) return
      if (ViewCompat.getRootWindowInsets(window.decorView)?.isVisible(WindowInsetsCompat.Type.ime()) != false) return
      free = false
    } else if (state == LocalPermission.SETTINGS) {
      startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, android.net.Uri.parse("package:$packageName")))
      return
    } else if (state != LocalPermission.RETRY) return
    asks.edit().putBoolean(LOCAL, true).apply()
    requestingLocal = true
    localLauncher.launch(LOCAL)
  }

  private val refreshNotices: () -> Unit = { runOnUiThread { changed() } }

  /** The permissions Android was told to ask for. */
  private val asks by lazy { getSharedPreferences("asked", MODE_PRIVATE) }
  private fun granted(name: String) = checkSelfPermission(name) == android.content.pm.PackageManager.PERMISSION_GRANTED

  private fun changed() {
    page?.evaluateJavascript("window.dispatchEvent(new Event('chord-notifications'))", null)
  }

  private fun accept(source: Intent) {
    if (source.action != "chord.open" || source.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
    val id = source.identifier ?: return
    pending = wakeId(mapOf("id" to id)) ?: return
    changed()
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    accept(intent)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    accept(intent)
    lastAllowed = localState() == LocalPermission.ALLOWED
    window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    Notifications.start(applicationContext)
    // On the window itself, since the page replaces the content view.
    cover = Cover(this)
    (window.decorView as ViewGroup).addView(cover, ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) setRecentsScreenshotEnabled(false)
  }

  override fun onPause() {
    foreground = false
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
      window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }
    if (Notifications.changed === refreshNotices) Notifications.changed = null
    super.onPause()
  }

  override fun onResume() {
    super.onResume()
    foreground = true
    refreshLocal()
    Notifications.changed = refreshNotices
    changed()
    if (!shielded) window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
  }

  /** Raises or lowers the shield. Called on the main thread. */
  fun shield(on: Boolean) {
    shielded = on
    if (on) {
      window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    } else {
      window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }
  }

  /** Calls `then` once the page has drawn what it holds now. Called on the main thread. */
  fun whenDrawn(then: () -> Unit) {
    val page = page ?: return then()
    page.postVisualStateCallback(0, object : WebView.VisualStateCallback() {
      override fun onComplete(requestId: Long) = then()
    })
  }

  override fun onWebViewCreate(webView: WebView) {
    page = webView
    val proxySupported = WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE)
    val ready = java.util.concurrent.atomic.AtomicBoolean(BuildConfig.DEBUG && BuildConfig.LIVE_DEV_SERVER)
    if (!ready.get()) {
      webView.settings.blockNetworkLoads = true
      // Speculative connects can bypass blockNetworkLoads. A proxy keeps
      // those local, though explicit DNS prefetch can still reach a resolver.
      if (proxySupported) {
        val proxy = ProxyConfig.Builder().addProxyRule("127.0.0.1:1").removeImplicitRules().build()
        ProxyController.getInstance().setProxyOverride(proxy, mainExecutor) {
          ready.set(true)
          webView.evaluateJavascript("window.dispatchEvent(new Event('chord-page-ready'))", null)
        }
      }
    }
    // Java interfaces are visible in every frame. Only the main
    // document receives the capability to call this WebView's interface.
    if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER) &&
        WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
      val key = UUID.randomUUID().toString()
      webView.addJavascriptInterface(Device(key, ready), "ChordDevice")
      WebViewCompat.addDocumentStartJavaScript(webView, """
        if (window === window.top) (() => {
          const key = "$key";
          const call = (method, arg = "") => window.ChordDevice.call(key, method, String(arg));
          window.ChordSystem = {
            pageScripts: $proxySupported,
            get proxyReady() { return call("proxyReady") === "true"; },
            pendingNotice: () => call("pendingNotice"),
            consumedNotice: id => call("consumedNotice", id),
            noticeState: () => call("noticeState"),
            retryNotices: () => call("retryNotices"),
            directView: view => call("directView", view),
            directDenied: () => call("directDenied") === "true",
            allowDirect: () => call("allowDirect"),
            allowNotices: () => call("allowNotices"),
            noticeSettings: kind => call("noticeSettings", kind),
            insets: () => call("insets"),
            bars: dark => call("bars", dark)
          };
        })();
      """.trimIndent(), setOf("*"))
    } else {
      // The viewer uses an empty sandbox on these WebViews.
      webView.addJavascriptInterface(ChordSystem(), "ChordSystem")
    }
    ViewCompat.setOnApplyWindowInsetsListener(webView) { view, windowInsets ->
      val covered = windowInsets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      // The keyboard's inset takes in the navigation bar under it, so the
      // page lifts what stands at its foot by the larger of the two.
      val keyboard = windowInsets.getInsets(WindowInsetsCompat.Type.ime()).bottom
      val density = view.resources.displayMetrics.density
      insets = """{"top":${covered.top / density},"right":${covered.right / density},""" +
        """"bottom":${covered.bottom / density},"left":${covered.left / density},""" +
        """"keyboard":${keyboard / density}}"""
      webView.evaluateJavascript("window.dispatchEvent(new Event('chord-insets'))", null)
      windowInsets
    }
    ViewCompat.requestApplyInsets(webView)
  }

  private inner class Device(private val key: String, private val ready: java.util.concurrent.atomic.AtomicBoolean) {
    private val system = ChordSystem()

    @JavascriptInterface
    fun call(proof: String?, method: String?, argument: String?): String? {
      if (proof != key || argument == null) return null
      when (method) {
        "proxyReady" -> return ready.get().toString()
        "pendingNotice" -> return system.pendingNotice()
        "consumedNotice" -> system.consumedNotice(argument)
        "noticeState" -> return system.noticeState()
        "retryNotices" -> system.retryNotices()
        "directView" -> system.directView(argument)
        "directDenied" -> return system.directDenied().toString()
        "allowDirect" -> system.allowDirect()
        "allowNotices" -> system.allowNotices()
        "noticeSettings" -> system.noticeSettings(argument)
        "insets" -> return system.insets()
        "bars" -> system.bars(argument == "true")
      }
      return null
    }
  }

  private inner class ChordSystem {
    @JavascriptInterface
    fun pendingNotice(): String? = pending

    @JavascriptInterface
    fun consumedNotice(id: String) {
      runOnUiThread { if (pending == id) pending = null }
    }

    @JavascriptInterface
    fun noticeState(): String {
      val name = android.Manifest.permission.POST_NOTIFICATIONS
      return Notices(applicationContext).state(
        wasAsked(Build.VERSION.SDK_INT, granted(name), asks.getBoolean(name, false), shouldShowRequestPermissionRationale(name)))
    }

    @JavascriptInterface
    fun retryNotices() {
      if (PushAddress.available && Notifications.problem.isNotEmpty()) Notifications.register(applicationContext)
    }

    @JavascriptInterface
    fun directView(view: String) {
      runOnUiThread {
        val device = view.drop(1)
        free = view.startsWith("+")
        if (directDevice != device) {
          directDevice = device
          viewing?.invoke(device)
        }
      }
    }

    @JavascriptInterface
    fun directDenied() = Build.VERSION.SDK_INT >= 37 && asks.getBoolean(LOCAL, false) && !granted(LOCAL)

    @JavascriptInterface
    fun allowDirect() { runOnUiThread { askLocal(null) } }

    @JavascriptInterface
    fun allowNotices() {
      runOnUiThread {
        if (Build.VERSION.SDK_INT < 33) return@runOnUiThread changed()
        val name = android.Manifest.permission.POST_NOTIFICATIONS
        if (needsPrompt(Build.VERSION.SDK_INT, granted(name))) {
          asks.edit().putBoolean(name, true).apply()
          permission.launch(name)
        } else changed()
      }
    }

    @JavascriptInterface
    fun noticeSettings(kind: String) {
      runOnUiThread {
        val action = if (kind in channels) Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS else Settings.ACTION_APP_NOTIFICATION_SETTINGS
        startActivity(Intent(action).putExtra(Settings.EXTRA_APP_PACKAGE, packageName).putExtra(Settings.EXTRA_CHANNEL_ID, kind))
      }
    }

    @JavascriptInterface
    fun insets(): String = this@MainActivity.insets

    /** Light icons over a dark page, dark icons over a light one. */
    @JavascriptInterface
    fun bars(dark: Boolean) {
      runOnUiThread {
        val controller = WindowCompat.getInsetsController(window, window.decorView)
        controller.isAppearanceLightStatusBars = !dark
        controller.isAppearanceLightNavigationBars = !dark
      }
    }
  }
}
