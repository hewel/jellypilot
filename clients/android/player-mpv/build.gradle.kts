plugins {
  alias(libs.plugins.android.library)
}

// libmpv and its dependencies are staged by `cargo xtask android mpv` at
// <repo>/target/android/mpv/<abi>/{include,lib}. The Gradle build fails
// fast when they are absent rather than silently producing a broken APK.
val androidAbi = providers.environmentVariable("JELLYPILOT_ANDROID_ABI").orElse("arm64-v8a").get()
val mpvStaging = rootProject.file("../../target/android/mpv/$androidAbi")

abstract class StageMpvLibraries : DefaultTask() {
  @get:Input abstract val targetAbi: Property<String>
  @get:InputDirectory abstract val sourceDirectory: DirectoryProperty
  @get:OutputDirectory abstract val outputDirectory: DirectoryProperty
  @get:javax.inject.Inject abstract val fileSystem: FileSystemOperations

  @TaskAction
  fun stage() {
    val source = sourceDirectory.get().asFile
    require(source.resolve("libmpv.so").isFile) {
      "libmpv.so missing at ${source.absolutePath}; run `cargo xtask android mpv` first"
    }
    val abi = targetAbi.get()
    fileSystem.sync {
      from(source) { into(abi); include("*.so") }
      into(outputDirectory)
    }
  }
}

val stageMpvJniLibs = tasks.register<StageMpvLibraries>("stageMpvJniLibs") {
  targetAbi.set(androidAbi)
  sourceDirectory.set(mpvStaging.resolve("lib"))
  outputDirectory.set(layout.buildDirectory.dir("stagedJniLibs"))
}

androidComponents.onVariants { variant ->
  variant.sources.jniLibs?.addGeneratedSourceDirectory(stageMpvJniLibs, StageMpvLibraries::outputDirectory)
}

android {
  namespace = "io.github.hewel.jellypilot.player"
  compileSdk = 37
  ndkVersion = "28.2.13676358"
  defaultConfig {
    minSdk = 26
    ndk { abiFilters += androidAbi }
    consumerProguardFiles("consumer-rules.pro")
    externalNativeBuild {
      cmake {
        arguments += "-DMPV_STAGING=${mpvStaging.absolutePath}"
        targets += "jellypilot_player"
      }
    }
  }
  externalNativeBuild {
    cmake { path = file("src/main/cpp/CMakeLists.txt"); version = "3.22.1" }
  }
  compileOptions {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
  }
  testOptions {
    unitTests.isReturnDefaultValues = true
  }
  packaging {
    jniLibs { useLegacyPackaging = false }
  }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
  implementation(libs.media3.common)
  implementation(libs.media3.datasource)
  implementation(libs.media3.exoplayer)
  implementation(libs.media3.exoplayer.hls)
  implementation(libs.coroutines.android)
  testImplementation(libs.junit)
}
