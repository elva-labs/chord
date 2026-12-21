buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        if (providers.gradleProperty("chordFcm").orNull == "true") {
            check(file("app/google-services.json").isFile) {
                "chordFcm=true requires app/google-services.json from Firebase for this build."
            }
            classpath("com.google.gms:google-services:4.6.0")
        }
        classpath("com.android.tools.build:gradle:9.5.3")
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.5.0")
    }
}

allprojects {
    repositories {
        google()
        mavenCentral()
    }
}

tasks.register("clean").configure {
    delete("build")
}

