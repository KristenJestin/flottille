// The Android app (`docs/remote.md`, "The Android app"). `core` wraps the mobile core
// (`crates/flottille-mobile`): its library built for the phone and the emulator, and its Kotlin
// bindings, which the screens never see. `app` is the screens.
//
// Maven Central answers a busy CI with 429, Too Many Requests: Google's mirror of it is read first,
// Maven Central after it, so a refusal of one does not fail the build (#1823).
// (`pluginManagement` sees nothing of this script, so each block says the address.)
pluginManagement {
    repositories {
        google()
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2/") }
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositories {
        google()
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2/") }
        mavenCentral()
    }
}
rootProject.name = "flottille-android"
include(":core")
include(":app")
