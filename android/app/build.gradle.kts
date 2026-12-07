plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose.compiler)
}

android {
    namespace = "com.solais22.nwish"
    compileSdk {
        version = release(libs.versions.compileSdk.get().toInt()) {
            minorApiLevel = libs.versions.compileSdkMinor.get().toInt()
        }
    }

    defaultConfig {
        applicationId = "com.solais22.nwish"
        minSdk = libs.versions.minSdk.get().toInt()
        targetSdk = libs.versions.targetSdk.get().toInt()
        versionCode = 51
        versionName = "0.51.0"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging {
        jniLibs {
            // Bibliotecas sin comprimir y alineadas: lo exige Android 15 con páginas de 16 KB.
            useLegacyPackaging = false
        }
    }

    // La clave de firma no está en el repositorio: GitHub Actions la deja en un archivo temporal
    // y avisa dónde con estas dos variables. Sin ellas, el APK de publicación sale sin firmar.
    val llave = providers.environmentVariable("NWISH_LLAVE").orNull
    val clave = providers.environmentVariable("NWISH_CLAVE").orNull
    if (llave != null && clave != null) {
        signingConfigs {
            create("nwish") {
                storeFile = file(llave)
                storeType = "pkcs12"
                storePassword = clave
                keyAlias = "amaranto"
                keyPassword = clave
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("nwish")
        }
    }
}

dependencies {
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.foundation)
    implementation(libs.androidx.compose.animation)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)

    implementation(libs.kotlinx.coroutines.android)

    testImplementation(libs.junit)
    testImplementation(libs.org.json)
}
