package io.github.hewel.jellypilot

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.ContextCompat
import java.net.InetAddress
import java.net.URI
import java.net.URISyntaxException
import java.net.UnknownHostException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal const val LocalNetworkPermissionApi = 37

internal fun Context.hasLocalNetworkPermission(): Boolean =
  Build.VERSION.SDK_INT < LocalNetworkPermissionApi ||
    ContextCompat.checkSelfPermission(this, Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

internal fun Context.openAppSettings() {
  val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null))
  if (this !is Activity) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
  runCatching { startActivity(intent) }
}

private fun serverHost(raw: String): String? {
  val value = raw.trim()
  if (value.isEmpty()) return null
  val uri = try {
    URI(if ("://" in value) value else "http://$value")
  } catch (_: URISyntaxException) { return null }
  if (uri.port > 65535) return null
  return uri.host?.removeSurrounding("[", "]")?.substringBefore('%')?.removeSuffix(".")?.lowercase()
    ?.takeIf { it.isNotEmpty() }
}

internal fun isLocalInetAddress(address: InetAddress): Boolean {
  if (address.isSiteLocalAddress || address.isLinkLocalAddress || address.isLoopbackAddress) return true
  val bytes = address.address
  return when (bytes.size) {
    4 -> bytes[0].toInt() == 100 && bytes[1].toInt() in 64..127
    16 -> (bytes[0].toInt() and 0xfe) == 0xfc
    else -> false
  }
}

private val localSuffixes = listOf(".localhost", ".local", ".lan", ".home", ".home.arpa", ".internal")

// Only URI-validated literals reach getByName here. Never resolve a name on the UI thread.
private fun isLocalHost(host: String): Boolean {
  if (':' in host || host.all { it in '0'..'9' || it == '.' }) {
    if (':' !in host && host.count { it == '.' } != 3) return false
    return try { isLocalInetAddress(InetAddress.getByName(host)) } catch (_: UnknownHostException) { false }
  }
  return '.' !in host || localSuffixes.any { host.endsWith(it) }
}

internal fun isLocalNetworkHostString(raw: String): Boolean = serverHost(raw)?.let(::isLocalHost) == true

internal suspend fun requiresLocalNetworkAccess(raw: String): Boolean {
  val host = serverHost(raw) ?: return false
  if (isLocalHost(host)) return true
  return withContext(Dispatchers.IO) {
    runCatching { InetAddress.getAllByName(host).any(::isLocalInetAddress) }.getOrDefault(false)
  }
}
