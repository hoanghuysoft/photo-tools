plugins {
    // 9.5.3 is the newest AGP that builds API 37.2 and still runs on Gradle 9.9.0.
    // AGP 9.6.0 requires Gradle 9.9.3.
    id("com.android.application") version "9.5.3" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10" apply false
}
