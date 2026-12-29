plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

import java.util.Properties

// The same upload key as bia deploy's APK (installers/android/keystore.properties).
val keystoreProperties = Properties().apply {
    val file = rootProject.file("../android/keystore.properties")
    if (file.exists()) load(file.inputStream())
}

val biaVersion: String = rootProject.file("../../Cargo.toml").readLines()
    .first { it.startsWith("version = ") }
    .substringAfter('"').substringBefore('"')
val biaVersionCode: Int = System.getenv("BIA_VERSION_CODE")?.toIntOrNull()
    ?: (System.currentTimeMillis() / 60_000).toInt()

android {
    namespace = "com.ownbia.phoneconnect"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.ownbia.phoneconnect"
        minSdk = 26
        // Sideloaded, never in a store. Above 28 Android takes an app's say over Wi-Fi away,
        // and the phone must join and leave networks for bia.
        targetSdk = 28
        versionCode = biaVersionCode
        versionName = biaVersion
        ndk { abiFilters += listOf("arm64-v8a") }
    }

    signingConfigs {
        create("release") {
            storeFile = file("${System.getProperty("user.home")}/biaDeployPlayKeys.jks")
            storePassword = keystoreProperties.getProperty("storePassword")
            keyAlias = keystoreProperties.getProperty("keyAlias")
            keyPassword = keystoreProperties.getProperty("keyPassword")
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.getByName("release")
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    lint {
        // not for Google Play
        disable += "ExpiredTargetSdkVersion"
    }
    packaging {
        // libbiacall.so is run as a program, so Android must unpack it, from the app bundle too
        jniLibs { useLegacyPackaging = true }
        resources { excludes += "/META-INF/{AL2.0,LGPL2.1}" }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    // the QR scanner works without Google services
    implementation("androidx.camera:camera-camera2:1.4.1")
    implementation("androidx.camera:camera-lifecycle:1.4.1")
    implementation("androidx.camera:camera-view:1.4.1")
    implementation("com.google.zxing:core:3.5.3")
    // UniFFI's Kotlin bindings call the Rust link through JNA
    implementation("net.java.dev.jna:jna:5.17.0@aar")
}
