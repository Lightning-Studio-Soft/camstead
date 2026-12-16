import java.util.Properties
import java.util.Base64

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

// Push builds explicitly opt in; ordinary LAN builds include no Firebase
// project resources, even if a developer has a local configuration file.
val pushEnabled = (findProperty("dart-defines") as String?)?.split(",")?.any {
    String(Base64.getDecoder().decode(it), Charsets.UTF_8) == "ENABLE_PUSH=true"
} == true
if (pushEnabled && file("google-services.json").exists()) {
    apply(plugin = "com.google.gms.google-services")
}

// Release signing comes from android/key.properties (gitignored). Without it,
// release builds fall back to the debug key so `flutter run --release` works.
val keyProperties = Properties().apply {
    val f = rootProject.file("key.properties")
    if (f.exists()) f.inputStream().use { load(it) }
}

android {
    namespace = "com.mycamstead.app"
    compileSdk = 37
    ndkVersion = flutter.ndkVersion

    compileOptions {
        isCoreLibraryDesugaringEnabled = true
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "com.mycamstead.app"
        // flutter_webrtc and mobile_scanner need 21+; 26 is Camstead's floor (Android 8).
        minSdk = 26
        targetSdk = 36
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    signingConfigs {
        if (keyProperties.isNotEmpty()) {
            create("release") {
                keyAlias = keyProperties["keyAlias"] as String
                keyPassword = keyProperties["keyPassword"] as String
                storeFile = file(keyProperties["storeFile"] as String)
                storePassword = keyProperties["storePassword"] as String
            }
        }
    }

    buildTypes {
        release {
            signingConfig = if (keyProperties.isNotEmpty()) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

dependencies {
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs:2.1.5")
    // JVM tests of the ring sound's limits and WAV (src/test, ADR 0119).
    testImplementation("junit:junit:4.13.2")
}

// UnifiedPush's connector brings Tink for the JVM; flutter_secure_storage
// brings tink-android, the same classes built for Android. Keep one.
configurations.configureEach {
    exclude(group = "com.google.crypto.tink", module = "tink")
}
