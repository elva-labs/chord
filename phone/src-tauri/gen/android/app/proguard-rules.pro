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

# The barcode reader makes its registrars by name, through the constructor
# without arguments. Its own rule keeps the classes only, and R8 in full
# mode then drops the constructor, so the reader cannot start.
-keep class * implements com.google.firebase.components.ComponentRegistrar {
    public <init>();
}

# JNI callbacks and persisted WorkManager class names.
-keep class com.elvalabs.chord.NotificationWorker { *; }
-keep class com.elvalabs.chord.Notifications { *; }
-keep class com.elvalabs.chord.MailWorker { *; }
-keep class com.elvalabs.chord.Mailing { *; }
