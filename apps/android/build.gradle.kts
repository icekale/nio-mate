plugins { id("com.android.application") version "9.5.3" }

// 版本号跟随仓库，不单独维护
val appVersion = Regex("\"version\": \"([\\d.]+)\"").find(file("../../package.json").readText())!!.groupValues[1]

android {
    namespace = "io.github.icekale.niomate"
    compileSdk = 36
    defaultConfig {
        applicationId = "io.github.icekale.niomate"
        minSdk = 29
        targetSdk = 36
        versionName = appVersion
        versionCode = appVersion.split('.').fold(0) { code, part -> code * 100 + part.toInt() }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            // 正式发布前换成长期保存的密钥；换密钥后旧版不能直接升级
            signingConfig = signingConfigs["debug"]
        }
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20250517")
}
