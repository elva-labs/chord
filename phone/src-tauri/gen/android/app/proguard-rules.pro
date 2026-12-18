# The Kotlin part of rustls-platform-verifier is reached from Rust over
# JNI, which R8 cannot see.
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }

# The app's own Kotlin plugin, which Tauri loads by name.
-keep class com.elvalabs.chord.SystemPlugin { *; }
-keep class com.elvalabs.chord.FollowArgs { *; }
-keep class com.elvalabs.chord.ShieldArgs { *; }
-keep class com.elvalabs.chord.UncoverArgs { *; }

# The page calls the system bar and inset bridge through Android WebView.
-keepclassmembers class com.elvalabs.chord.MainActivity$ChordSystem {
    @android.webkit.JavascriptInterface <methods>;
}
