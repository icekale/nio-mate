import java.util.Properties

plugins { id("com.android.application") version "9.5.3" }

// 版本号跟随仓库，不单独维护
val appVersion = Regex("\"version\": \"([\\d.]+)\"").find(file("../../package.json").readText())!!.groupValues[1]

// 发布密钥在仓库外面，由 scripts/bundle-android.mjs 指定；平时构建没有它，用本机的调试密钥
val releaseKey = providers.environmentVariable("NIO_ANDROID_SIGNING").orNull?.let(::file)

android {
    namespace = "io.github.icekale.niomate"
    compileSdk = 36
    ndkVersion = "28.2.13676358"
    // 压缩后安装包从 16 MB 变成 5 MB，安装后也只占解压后的一份
    packaging { jniLibs { useLegacyPackaging = true } }
    defaultConfig {
        applicationId = "io.github.icekale.niomate"
        minSdk = 29
        targetSdk = 36
        versionName = appVersion
        ndk { abiFilters += "arm64-v8a" }
        versionCode = appVersion.split('.').fold(0) { code, part -> code * 100 + part.toInt() }
    }
    if (releaseKey != null) signingConfigs.create("release") {
        val key = Properties().apply { releaseKey.reader().use(::load) }
        storeFile = releaseKey.resolveSibling(key.getProperty("storeFile"))
        storePassword = key.getProperty("storePassword")
        keyAlias = key.getProperty("keyAlias")
        keyPassword = storePassword
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            // 两种签名的安装包不能互相升级，要先卸载
            signingConfig = signingConfigs[if (releaseKey != null) "release" else "debug"]
        }
    }
}

/** 应用内的 Tailscale。改了 tailnet/ 才会重新编译。 */
abstract class BuildTailnet @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val source: ConfigurableFileCollection
    @get:Internal abstract val directory: DirectoryProperty
    @get:Internal abstract val ndk: DirectoryProperty
    @get:OutputDirectory abstract val output: DirectoryProperty

    @TaskAction
    fun build() {
        val go = directory.get().asFile
        val library = output.get().file("arm64-v8a/libtailnet.so").asFile
        val host = if (System.getProperty("os.name").startsWith("Mac")) "darwin-x86_64" else "linux-x86_64"
        exec.exec {
            workingDir(go)
            environment("CGO_ENABLED" to "1", "GOOS" to "android", "GOARCH" to "arm64")
            environment("CC", ndk.get().file("toolchains/llvm/prebuilt/$host/bin/aarch64-linux-android29-clang").asFile.path)
            // -l 关掉内联，体积小一成；tags 去掉用不到的功能；pack-dyn-relocs 压缩地址表，安卓 9 起能读
            commandLine(
                "go", "build", "-buildmode=c-shared", "-trimpath", "-tags=" + go.resolve("tags").readText().trim(),
                "-ldflags=-s -w -buildid= -extldflags=-Wl,-z,max-page-size=16384,--pack-dyn-relocs=android+relr,--use-android-relr-tags", "-gcflags=all=-l", "-o", library.path, ".",
            )
        }
        library.resolveSibling("libtailnet.h").delete()
    }
}

val buildTailnet = tasks.register<BuildTailnet>("buildTailnet") {
    source.from(fileTree("tailnet") { exclude("*_test.go") })
    directory = layout.projectDirectory.dir("tailnet")
    ndk = androidComponents.sdkComponents.ndkDirectory
}
androidComponents.onVariants { it.sources.jniLibs?.addGeneratedSourceDirectory(buildTailnet, BuildTailnet::output) }

dependencies {
    // 只用它给 WebView 设置代理，系统没有提供这个接口
    implementation("androidx.webkit:webkit:1.14.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20250517")
}
