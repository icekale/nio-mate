plugins { id("com.android.application") version "9.5.3" }

// 版本号跟随仓库，不单独维护
val appVersion = Regex("\"version\": \"([\\d.]+)\"").find(file("../../package.json").readText())!!.groupValues[1]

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
            // -l 关掉内联，体积小一成；tags 去掉用不到的功能
            commandLine(
                "go", "build", "-buildmode=c-shared", "-trimpath", "-tags=" + go.resolve("tags").readText().trim(),
                "-ldflags=-s -w -buildid= -extldflags=-Wl,-z,max-page-size=16384", "-gcflags=all=-l", "-o", library.path, ".",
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
