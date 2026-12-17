package com.elvalabs.chord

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
 * lifts the shield once it is open, through `SystemPlugin`.
 */
class MainActivity : TauriActivity() {
  @Volatile private var insets = """{"top":0,"right":0,"bottom":0,"left":0}"""

  override fun onCreate(savedInstanceState: Bundle?) {
    window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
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
