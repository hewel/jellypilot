package io.github.hewel.jellypilot

import android.content.ContextWrapper
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hewel.jellypilot.bridge.KeystoreCredentialStore
import io.github.hewel.jellypilot.ffi.JellypilotSdk
import io.github.hewel.jellypilot.ffi.SdkConfig
import io.github.hewel.jellypilot.player.PlayerStatus
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Exercises native UniFFI cancellation callbacks through a real remote Playback Target. */
@RunWith(AndroidJUnit4::class)
class RemoteTargetLifecycleTest {
  @Test fun backgroundingRegisteredTargetCanReturnAndRegisterAgain() = withFixture { player, coordinator, server, errors ->
    repeat(3) {
      withContext(Dispatchers.Main) { coordinator.setEligible(true) }
      val connection = server.awaitConnection()
      confirmRemoteCommand(connection, player)
      // Same public boundary invoked by Activity.onStop during rotation/backgrounding.
      withContext(Dispatchers.Main) { coordinator.setEligible(false) }
      connection.awaitClosed()
    }
    assertTrue("normal visibility changes must not report a remote error", errors.value == 0)
  }

  @Test fun failedAndCancelledRegistrationCannotRetireAReplacement() = withFixture { player, coordinator, server, errors ->
    val rejected = server.holdNextRegistration().apply { release(403) }
    withContext(Dispatchers.Main) { coordinator.setEligible(true) }
    val failedConnection = server.awaitConnection()
    rejected.awaitRequest("SDK must reach capability registration")
    withTimeout(15_000) { errors.first { it == 1 } }
    failedConnection.awaitClosed()
    withContext(Dispatchers.Main) { coordinator.setEligible(false); coordinator.setEligible(false) }

    val pending = server.holdNextRegistration()
    withContext(Dispatchers.Main) { coordinator.setEligible(true) }
    val cancelledConnection = server.awaitConnection()
    pending.awaitRequest("SDK must reach capability registration")
    // Replace while the old authenticated capability request is held at the server.
    withContext(Dispatchers.Main) { coordinator.profileChanged() }
    val replacement = server.awaitConnection()
    confirmRemoteCommand(replacement, player)
    pending.release(200)
    cancelledConnection.awaitClosed()
    confirmRemoteCommand(replacement, player)

    withContext(Dispatchers.Main) { coordinator.close() }
    replacement.awaitClosed()
    assertTrue("obsolete registration completion must not fail the current target", errors.value == 1)
  }

  private suspend fun confirmRemoteCommand(connection: WebSocketPeer, player: NativePlayback) {
    val before = player.snapshot.value.muted
    connection.sendText("{\"MessageType\":\"GeneralCommand\",\"Data\":{\"Name\":\"ToggleMute\"}}")
    withTimeout(15_000) { player.snapshot.first { it.muted != before } }
  }

  private fun withFixture(test: suspend (NativePlayback, MediaPlaybackCoordinator, RemoteLifecycleServer, MutableStateFlow<Int>) -> Unit) = runBlocking {
    val context = InstrumentationRegistry.getInstrumentation().targetContext
    val directory = File(context.cacheDir, "remote-lifecycle-${UUID.randomUUID()}").apply { mkdirs() }
    val credentials = File(directory, "credentials").apply { mkdirs() }
    val storage = File(directory, "sdk").apply { mkdirs() }
    val credentialContext = object : ContextWrapper(context) { override fun getNoBackupFilesDir(): File = credentials }
    val sdk = JellypilotSdk(SdkConfig(storage.path, "Remote lifecycle fixture"), KeystoreCredentialStore(credentialContext), null)
    val player = (context.applicationContext as JellyPilotApplication).player
    val previousIntent = player.businessIntent
    val previousEligibility = player.admissionEligible
    val previousMuted = player.snapshot.value.muted
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val errors = MutableStateFlow(0)
    val coordinator = withContext(Dispatchers.Main) { MediaPlaybackCoordinator(sdk, player, scope, {}, { errors.value += 1 }, {}) }
    try {
      withTimeout(25_000) { player.ready.first { it } }
      assertTrue("the lifecycle fixture requires no active playback", player.snapshot.value.status == PlayerStatus.IDLE)
      RemoteLifecycleServer().use { server ->
        sdk.loginAndActivate(server.baseUrl, "fixture-user", "fixture-password")
        test(player, coordinator, server, errors)
        assertTrue("fixture should cover every SDK endpoint", server.unexpectedPaths.isEmpty())
      }
    } finally {
      withContext(Dispatchers.Main) { coordinator.close(); scope.cancel() }
      assertTrue(withTimeout(25_000) { player.stopAndWait() })
      withContext(Dispatchers.Main) {
        player.businessIntent = previousIntent; player.setEligible(previousEligibility); player.mute(previousMuted)
      }
      withTimeout(10_000) { player.snapshot.first { it.muted == previousMuted } }
      withTimeout(15_000) { sdk.disconnect() }
      sdk.shutdown(); sdk.destroy(); directory.deleteRecursively()
    }
  }
}

/** Minimal synthetic Jellyfin HTTP/WebSocket peer; authenticated request headers are discarded. */
private class RemoteLifecycleServer : AutoCloseable {
  private val connections = LinkedBlockingQueue<WebSocketPeer>()
  private val registrations = ConcurrentLinkedQueue<ResponseGate>()

  private val server = TestMediaServer(socketTimeoutMs = 20_000, ignoreConnectionErrors = true) { exchange ->
    if (exchange.request.headers["upgrade"]?.equals("websocket", ignoreCase = true) == true) {
      exchange.upgradeWebSocket { connections.put(it) }
      return@TestMediaServer
    }
    val path = exchange.request.path
    val status = if (path == "/Sessions/Capabilities/Full") {
      registrations.poll()?.let { gate -> try { gate.hold(15); gate.status() } finally { gate.complete() } } ?: 200
    } else 200
    val body = when (path) {
      "/Users/AuthenticateByName" -> authResponseJson()
      "/System/Info/Public" -> publicInfoJson()
      "/Sessions/Capabilities/Full" -> "{}"
      "/Sessions" -> "[]" // Session-list visibility is informational, after capability registration.
      else -> { unexpectedPaths += path; "{}" }
    }
    exchange.respondJson(body, status, if (status == 200) "OK" else "Forbidden")
  }

  val baseUrl: String get() = server.baseUrl
  val unexpectedPaths get() = server.unexpectedPaths
  fun awaitConnection(): WebSocketPeer = requireNotNull(connections.poll(15, TimeUnit.SECONDS)) { "remote WebSocket did not connect" }
  fun holdNextRegistration(): ResponseGate = server.trackGate(ResponseGate()).also(registrations::add)
  override fun close() = server.close()
}
