import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

android {
    compileSdk = 37
    namespace = "com.elvalabs.chord"
    defaultConfig {
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "com.elvalabs.chord"
        // Only a live development server needs network access in the WebView.
        buildConfigField("boolean", "LIVE_DEV_SERVER", (System.getenv("TAURI_DEV_HOST") != null).toString())
        minSdk = 30
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    buildTypes {
        // A debug build installs beside the release, under its own id, which
        // the Tauri CLI writes here from tauri.conf.json, and its own name,
        // and talks to the development stage; see the stage module.
        getByName("debug") {
            applicationIdSuffix = ".dev"
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_17
    }
}

rust {
    rootDirRel = "../../../"
}

// The Kotlin part of rustls-platform-verifier, which the app's Rust checks
// TLS through. Its version is the one in the workspace's lock file, since
// the two halves must match. The library is published only on a branch of
// its own repository, so its files are kept in `maven/` here and a build
// does not depend on that host. A new version's `.aar` and `.pom` come from
// github.com/rustls/rustls-platform-verifier, branch `maven-archive`.
repositories {
    maven {
        url = uri(rootProject.layout.projectDirectory.dir("maven"))
        content { includeGroup("org.rustls") }
    }
}

abstract class RustlsVersion : ValueSource<String, RustlsVersion.Params> {
    interface Params : ValueSourceParameters {
        val lockFile: RegularFileProperty
    }

    override fun obtain(): String {
        val lines = parameters.lockFile.get().asFile.readLines()
        val name = lines.indexOfFirst { it.trim() == "name = \"rustls-platform-verifier-android\"" }
        return lines.drop(name + 1)
            .takeIf { name >= 0 }
            ?.firstOrNull { it.trimStart().startsWith("version = ") }
            ?.substringAfter('"')
            ?.substringBefore('"')
            ?: error("rustls-platform-verifier-android is not in the lock file")
    }
}

val rustlsVersion = providers.of(RustlsVersion::class.java) {
    parameters.lockFile.set(layout.projectDirectory.file("../../../../../src-tauri/Cargo.lock"))
}

dependencies {
    implementation("androidx.work:work-runtime:2.12.0")
    implementation("androidx.camera:camera-lifecycle:1.5.1")
    implementation(rustlsVersion.map { "org.rustls:rustls-platform-verifier:$it" })
    implementation("androidx.webkit:webkit:1.18.0")
    implementation("androidx.appcompat:appcompat:1.8.0")
    implementation("androidx.activity:activity-ktx:1.13.0")
    implementation("androidx.core:core-ktx:1.20.0")
    implementation("com.google.android.material:material:1.14.0")
    implementation("androidx.lifecycle:lifecycle-process:2.11.1")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
}

apply(from = file("tauri.build.gradle.kts"))

// Provider-free builds need neither Firebase configuration nor its SDK.
if (providers.gradleProperty("chordFcm").orNull == "true") {
    apply(plugin = "com.google.gms.google-services")
    android.sourceSets.getByName("main").java.srcDir("src/fcm/java")
    listOf("debug", "release").forEach { android.sourceSets.getByName(it).manifest.srcFile("src/fcm/AndroidManifest.xml") }
    dependencies.add("implementation", "com.google.firebase:firebase-messaging:26.0.3")
} else {
    android.sourceSets.getByName("main").java.srcDir("src/noFcm/java")
}
