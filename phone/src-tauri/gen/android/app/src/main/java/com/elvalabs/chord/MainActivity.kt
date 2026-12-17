package com.elvalabs.chord

import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

/**
 * The app's one activity. The page is drawn edge to edge, under the system's bars, and learns where they cover it
 * from the bridge this puts on the page as `ChordSystem`: the insets in CSS pixels, read when the page asks and
 * announced with a `chord-insets` event when they change, and the bars' appearance, which the page sets from its
 * own theme. The bridge answers nothing else, and never a key or a token.
 *
 * The window starts shielded from the recent apps and screenshots, before the page draws anything; the app's lock
 * lifts the shield once it is open, through `SystemPlugin`. The recent apps never get a picture of the screen, which
 * the system takes as the app leaves the foreground, before the lock can shield it: from Android 13 the activity
 * turns the picture off, and before that the window is shielded while the app is paused.
 */
class MainActivity : TauriActivity() {
  @Volatile private var insets = """{"top":0,"right":0,"bottom":0,"left":0}"""

  /** Whether the lock holds the shield up. Read and written on the main thread. */
  private var shielded = true

  override fun onCreate(savedInstanceState: Bundle?) {
    window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) setRecentsScreenshotEnabled(false)
  }

  override fun onPause() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
      window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }
    super.onPause()
  }

  override fun onResume() {
    super.onResume()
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

  override fun onWebViewCreate(webView: WebView) {
    webView.addJavascriptInterface(ChordSystem(), "ChordSystem")
    ViewCompat.setOnApplyWindowInsetsListener(webView) { view, windowInsets ->
      val covered = windowInsets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      val density = view.resources.displayMetrics.density
      insets = """{"top":${covered.top / density},"right":${covered.right / density},""" +
        """"bottom":${covered.bottom / density},"left":${covered.left / density}}"""
      webView.evaluateJavascript("window.dispatchEvent(new Event('chord-insets'))", null)
      windowInsets
    }
    ViewCompat.requestApplyInsets(webView)
  }

  private inner class ChordSystem {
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
