plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val keystorePath = System.getenv("PHOTO_TOOLS_KEYSTORE")
    ?: rootProject.file("../signing/release.keystore").absolutePath
val releaseStorePassword = System.getenv("PHOTO_TOOLS_STORE_PASS") ?: "phototools"
val keyAliasName = System.getenv("PHOTO_TOOLS_KEY_ALIAS") ?: "phototools"
val releaseKeyPassword = System.getenv("PHOTO_TOOLS_KEY_PASS") ?: "phototools"

val releaseVersionName = System.getenv("PHOTO_TOOLS_VERSION_NAME")?.takeIf { it.isNotBlank() } ?: "1.0.0"
val releaseVersionCode = System.getenv("PHOTO_TOOLS_VERSION_CODE")?.toIntOrNull()?.takeIf { it > 0 } ?: 1
val unsignedRelease = System.getenv("PHOTO_TOOLS_UNSIGNED") == "true"

android {
    namespace = "rs.phototools"
    compileSdk {
        version = release(37) {
            minorApiLevel = 2
        }
    }

    defaultConfig {
        applicationId = "rs.phototools"
        minSdk = 29
        targetSdk = 37
        versionCode = releaseVersionCode
        versionName = releaseVersionName
        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    signingConfigs {
        if (!unsignedRelease) {
            create("release") {
                storeFile = file(keystorePath)
                storePassword = releaseStorePassword
                keyAlias = keyAliasName
                keyPassword = releaseKeyPassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            signingConfig = if (unsignedRelease) null else signingConfigs.getByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        }
    }

    buildFeatures {
        compose = true
    }

    packaging {
        jniLibs {
            // Only the arm64 library produced by cargo-ndk is packaged.
            excludes += setOf("**/armeabi-v7a/**", "**/x86/**", "**/x86_64/**")
        }
    }

    lint {
        abortOnError = true
    }
}

dependencies {
    // 2026.12.00 includes stable Compose Material 3 1.5.0 with Material 3 Expressive APIs.
    val composeBom = platform("androidx.compose:compose-bom:2026.12.00")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    testImplementation("junit:junit:4.13.2")
}
