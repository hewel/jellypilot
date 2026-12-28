package io.github.hewel.jellypilot.bridge

import android.content.Context
import android.media.MediaCodecList
import android.os.Build
import android.util.Log
import io.github.hewel.jellypilot.ffi.JellypilotSdk
import io.github.hewel.jellypilot.ffi.SdkConfig
import io.github.hewel.jellypilot.ffi.SdkHooks

/**
 * Entry point for the shared business SDK on Android.
 *
 * Owns the [JellypilotSdk] handle for the application process. Create once
 * from [android.app.Application.onCreate] (or a DI singleton), call
 * [JellypilotSdk.shutdown] before disposing its generated handle, and never
 * create one per composition or per screen.
 */
object CoreBridge {
  /**
   * Creates the SDK bound to this app's private storage and the
   * Keystore-protected credential adapter.
   *
   * @param hooks optional platform teardown seam invoked while the previous
   *   profile is still active during activation, disconnect, and sign-out.
   *   Returning `false` declines activation or disconnect. Sign-out has already
   *   deleted protected credentials and reports cleanup failure in its outcome.
   */
  fun create(context: Context, deviceName: String, hooks: SdkHooks? = null): JellypilotSdk {
    val appContext = context.applicationContext
    val sdk = JellypilotSdk(
      config = SdkConfig(
        storageDir = appContext.filesDir.absolutePath,
        deviceName = deviceName,
      ),
      credentialStore = KeystoreCredentialStore(appContext),
      hooks = hooks,
    )
    // Normal playback always uses Direct Play by default; transcoding is
    // requested on demand when the user long-presses Play and chooses Transcode.
    return sdk
  }

  /**
   * Queries Android's [MediaCodecList] for hardware-accelerated HEVC (falling
   * back to AVC) decoder maximum supported resolution.
   */
  fun detectHardwareVideoLimit(): Pair<Int, Int>? {
    val codecs = runCatching { MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos }
      .getOrNull() ?: return null
    for (mime in listOf("video/hevc", "video/avc")) {
      var bestW = 0
      var bestH = 0
      for (info in codecs) {
        if (info.isEncoder) continue
        val lower = info.name.lowercase()
        val isSoftware = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
          info.isSoftwareOnly || !info.isHardwareAccelerated
        } else {
          lower.startsWith("omx.google.") || lower.startsWith("c2.android.") || lower.startsWith("c2.google.")
        }
        if (isSoftware) continue
        val caps = runCatching { info.getCapabilitiesForType(mime) }.getOrNull() ?: continue
        val video = caps.videoCapabilities ?: continue
        val w = video.supportedWidths.upper
        val h = video.supportedHeights.upper
        if (w * h > bestW * bestH) {
          bestW = w
          bestH = h
        }
      }
      if (bestW > 0 && bestH > 0) {
        return bestW to bestH
      }
    }
    return null
  }
}
