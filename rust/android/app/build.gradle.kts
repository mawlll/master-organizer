plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// la versione dell'APK sta in android/versione.properties (passata da costruisci.sh), non e' quella del PC
val versione: String = (project.findProperty("versione") as String?) ?: "0.0.0"
val codice: Int = (project.findProperty("codice") as String?)?.toIntOrNull() ?: 1

android {
    namespace = "space.multiutility.organizer"
    compileSdk = 35
    ndkVersion = "27.2.12479018"

    defaultConfig {
        applicationId = "space.multiutility.organizer"
        // l'accesso ai file e la cache di tutte le app esistono da Android 11
        minSdk = 30
        targetSdk = 35
        versionCode = codice
        versionName = versione
        // solo le architetture per cui c'e' il nucleo Rust (i telefoni veri: ARM)
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a") }
    }

    buildTypes {
        release {
            // il codice e' open source: niente offuscamento (F-Droid lo preferisce leggibile)
            isMinifyEnabled = false
            // la firma la mette costruisci.sh con apksigner, fuori da Gradle
            signingConfig = null
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
    buildFeatures {
        compose = true
    }
    dependenciesInfo {
        // F-Droid: niente blocco di dipendenze cifrato con la chiave di Google
        includeInApk = false
        includeInBundle = false
    }
    packaging {
        jniLibs.useLegacyPackaging = false
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2024.12.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-core")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    // lettore di QR libero (Apache 2.0), senza servizi Google
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
}
