import org.gradle.process.ExecOperations
import javax.inject.Inject

plugins {
    alias(libs.plugins.android)
    alias(libs.plugins.compose)
}

val folio: Directory = layout.projectDirectory.dir("../..")

/** Which processors: `-Pfolio.abis=arm64-v8a,x86_64`. A phone has the first, an emulator on a PC the second. */
val processors = providers.gradleProperty("folio.abis").getOrElse("arm64-v8a").split(",")
val folioVersion = providers.environmentVariable("FOLIO_VERSION").filter { it.isNotBlank() }.orElse(
    providers.fileContents(folio.file("Cargo.toml")).asText.map { Regex("(?m)^version = \"(.*)\"").find(it)!!.groupValues[1] },
)

/** The core (crates/mobile) for one processor, and what Kotlin needs to call it. */
abstract class Core @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:Input abstract val abis: ListProperty<String>
    @get:Input abstract val ndk: Property<String>
    @get:Internal abstract val root: DirectoryProperty
    @get:OutputDirectory abstract val libs: DirectoryProperty
    @get:OutputDirectory abstract val calls: DirectoryProperty

    // Cargo knows what has changed.
    init { outputs.upToDateWhen { false } }

    @TaskAction
    fun build() {
        val host = if (System.getProperty("os.name").startsWith("Mac")) "darwin-x86_64" else if (System.getProperty("os.name").startsWith("Windows")) "windows-x86_64" else "linux-x86_64"
        val bin = File(ndk.get(), "toolchains/llvm/prebuilt/$host/bin")
        val cmd = if (host.startsWith("windows")) ".cmd" else ""
        val exe = if (host.startsWith("windows")) ".exe" else ""
        libs.get().asFile.deleteRecursively()
        var one: File? = null
        for (abi in abis.get()) {
            val target = mapOf("arm64-v8a" to "aarch64-linux-android", "x86_64" to "x86_64-linux-android").getValue(abi)
            val low = target.replace('-', '_')
            val made = File(System.getenv("CARGO_TARGET_DIR") ?: "${root.get()}/target", "$target/phone/libfolio_mobile.so")
            // Who speaks (sherpa-onnx): its build script brings them, and leaves them here for every processor. A cache that kept
            // what it said but not the libraries has to forget it, or they are not brought again (as in
            // tools/ci/sherpa-prebuilt.sh).
            val brought = File(made.parentFile.parentFile.parentFile, "sherpa-onnx-prebuilt")
            fun voice(name: String) = brought.walkTopDown().firstOrNull { it.isFile && it.name == name && it.parentFile.name == abi }
            val voices = listOf("libsherpa-onnx-c-api.so", "libonnxruntime.so")
            if (File(made.parentFile, "build").isDirectory && voices.any { voice(it) == null }) {
                brought.deleteRecursively()
                exec.exec {
                    workingDir = root.get().asFile
                    commandLine("cargo", "clean", "--locked", "--profile", "phone", "--target", target, "-p", "sherpa-onnx-sys")
                }
            }
            exec.exec {
                workingDir = root.get().asFile
                environment("ANDROID_NDK_ROOT", ndk.get())
                environment("ANDROID_NDK_HOME", ndk.get())
                environment("CC_$low", "$bin/${target}28-clang$cmd")
                environment("CXX_$low", "$bin/${target}28-clang++$cmd")
                environment("AR_$low", "$bin/llvm-ar$exe")
                environment("RANLIB_$low", "$bin/llvm-ranlib$exe")
                environment("CARGO_TARGET_${low.uppercase()}_LINKER", "$bin/${target}28-clang$cmd")
                environment("PATH", "$bin${File.pathSeparator}${System.getenv("PATH")}")
                // whisper.cpp, through CMake. The processors of a phone have had `dotprod` since 2018; an older one does not
                // transcribe (`folio_mobile::meeting::hears`). An emulator may have nothing beyond SSE4.2.
                environment("CMAKE_TOOLCHAIN_FILE", "${root.get()}/android/cmake/android.toolchain.cmake")
                environment("FOLIO_ANDROID_ABI", abi)
                if (abi == "arm64-v8a") environment("GGML_CPU_ARM_ARCH", "armv8.2-a+dotprod+fp16")
                else for (x in listOf("AVX", "AVX2", "FMA", "F16C", "BMI2")) environment("GGML_$x", "OFF")
                commandLine("cargo", "build", "--locked", "--lib", "-p", "folio-mobile", "--profile", "phone", "--target", target)
            }
            for (n in voices) (voice(n) ?: error("sherpa-onnx left no $n for $abi in $brought")).copyTo(libs.file("$abi/$n").get().asFile, overwrite = true)
            made.copyTo(libs.file("$abi/libfolio_mobile.so").get().asFile, overwrite = true)
            File(bin.parentFile, "sysroot/usr/lib/$target/libc++_shared.so").copyTo(libs.file("$abi/libc++_shared.so").get().asFile, overwrite = true)
            one = made
        }
        exec.exec {
            workingDir = root.get().asFile
            commandLine("cargo", "run", "--locked", "-q", "-p", "folio-calls", "--", "generate", "--language", "kotlin", "--no-format", "--out-dir", calls.get().asFile.path, one!!.path)
        }
    }
}

val core = tasks.register<Core>("core") {
    abis = processors
    root = folio
    libs = layout.buildDirectory.dir("core/libs")
    calls = layout.buildDirectory.dir("core/kotlin")
}

android {
    namespace = "app.folio"
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "app.folio"
        minSdk = 28
        targetSdk = 36
        versionCode = providers.environmentVariable("FOLIO_VERSION_CODE").getOrElse("1").toInt()
        versionName = folioVersion.get()
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += processors }
    }

    // The key of the releases is only in GitHub's secrets (docs/FOLIO_MOVIL.md).
    val key = System.getenv("FOLIO_ANDROID_KEYSTORE")
    if (key != null) {
        signingConfigs.create("folio") {
            storeFile = file(key)
            storePassword = System.getenv("FOLIO_ANDROID_KEYSTORE_PASSWORD")
            keyAlias = "folio"
            keyPassword = System.getenv("FOLIO_ANDROID_KEYSTORE_PASSWORD")
        }
    }

    buildTypes {
        // Like the Nightly of a computer: another app, with its own data and its own server.
        debug {
            applicationIdSuffix = ".nightly"
            // The release of a nightly already says so in FOLIO_VERSION.
            if ("-nightly" !in folioVersion.get()) versionNameSuffix = "-nightly"
            manifestPlaceholders["server"] = "cloud-dev.folio.com.es"
            resValue("string", "app_name", "Folio Nightly")
            if (key != null) signingConfig = signingConfigs.getByName("folio")
        }
        release {
            isMinifyEnabled = true
            manifestPlaceholders["server"] = "api.folio.com.es"
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            resValue("string", "app_name", "Folio")
            if (key != null) signingConfig = signingConfigs.getByName("folio")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
        resValues = true
    }
    // The icons and the letters are those of the desktop.
    sourceSets.getByName("main").assets.directories.add(folio.dir("crates/ui/assets").asFile.path)
    // The screens on this computer, without a phone (docs/FOLIO_MOVIL.md, «Ver las pantallas sin teléfono»).
    testOptions.unitTests {
        isIncludeAndroidResources = true
        all { t ->
            t.maxHeapSize = "3g"
            t.jvmArgs("--add-exports=java.base/jdk.internal.ref=ALL-UNNAMED")
            t.systemProperty("jna.library.path", providers.gradleProperty("folio.host").getOrElse(""))
            t.systemProperty("robolectric.graphicsMode", "NATIVE")
            // Android itself, which it fetches when it runs: from the same place as the rest of it (settings.gradle.kts).
            t.systemProperty("robolectric.dependency.repo.id", "central-copy")
            t.systemProperty("robolectric.dependency.repo.url", "https://maven-central.storage-download.googleapis.com/maven2")
            t.systemProperty("robolectric.pixelCopyRenderMode", "hardware")
            t.systemProperty("folio.pictures", providers.gradleProperty("folio.pictures").getOrElse(layout.buildDirectory.dir("pictures").get().asFile.path))
            t.systemProperty("user.language", "es")
            // The Spotify of `Pictures.music`: nothing answers there but in that test.
            t.environment("FOLIO_TEST_SPOTIFY", "http://127.0.0.1:43219")
            // The search of the test provider: nothing goes out of here.
            t.environment("FOLIO_QUILL_FAKE_NATIVE_SEARCH", "1")
            t.outputs.upToDateWhen { false }
            t.testLogging.showStandardStreams = true
            t.testLogging.exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
        }
    }
    androidResources.ignoreAssetsPattern = "!search-engines:!brand-*:!JetBrainsMono-Bold*"
}

androidComponents {
    onVariants { v ->
        v.sources.jniLibs?.addGeneratedSourceDirectory(core, Core::libs)
        v.sources.kotlin?.addGeneratedSourceDirectory(core, Core::calls)
    }
    core.configure { ndk = sdkComponents.ndkDirectory.map { it.asFile.path } }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.activity)
    implementation(libs.lifecycle)
    implementation(libs.coroutines)
    // Where a folding screen bends.
    implementation(libs.window)
    implementation(libs.work)
    // Gemini Nano, on the phones that have it.
    implementation(libs.credentials)
    implementation(libs.credentials.play)
    implementation(libs.nano)
    // How UniFFI calls the core.
    implementation(variantOf(libs.jna) { artifactType("aar") })
    testImplementation(libs.jna)
    testImplementation(libs.robolectric)
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.test)
    debugImplementation(libs.compose.test.manifest)
    androidTestImplementation(libs.test.runner)
    androidTestImplementation(libs.test.junit)
    androidTestImplementation(libs.test.uiautomator)
}
