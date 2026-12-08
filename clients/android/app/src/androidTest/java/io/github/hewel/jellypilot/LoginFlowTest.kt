package io.github.hewel.jellypilot

import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.hewel.jellypilot.ffi.JellypilotSdk
import io.github.hewel.jellypilot.ffi.Provider
import io.github.hewel.jellypilot.ui.AppUiState
import io.github.hewel.jellypilot.ui.LoginStep
import java.io.IOException
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

/** Real SDK/UniFFI requests with controlled completion; never touches the app's accounts. */
@RunWith(AndroidJUnit4::class)
class LoginFlowTest {
  @Test fun identifiesServerAndKeepsCredentialsForDistinctAuthAndNetworkFailures() = fixture { app, model, sdk, server ->
    withContext(Dispatchers.Main) { model.addAccount(); model.changeLoginServer("media.example.test"); model.connectLoginServer() }
    assertEquals(app.localizedString(R.string.login_invalid_address), settled(model) { it.loginError != null }.loginError)
    assertEquals(0, server.requests.get())
    withContext(Dispatchers.Main) { model.changeLoginServer(server.baseUrl); model.connectLoginServer() }
    val connected = settled(model) { it.loginStep == LoginStep.Account }
    assertEquals("Fixture media room", connected.loginIdentity?.name)
    assertEquals(server.baseUrl, connected.loginIdentity?.address)
    assertEquals(true, connected.loginIdentity?.jellyfin)
    assertTrue(connected.loginIdentity?.providerKnown == true)
    assertNull(sdk.activeProfile())
    assertTrue(sdk.savedProfiles().profiles.isEmpty())

    withContext(Dispatchers.Main) {
      model.changeLoginUsername("viewer"); model.changeLoginPassword("keep-only-in-memory"); model.submitLogin()
    }
    val rejected = settled(model) { it.loginError != null }
    assertEquals(app.localizedString(R.string.login_credentials_failed), rejected.loginError)
    assertEquals("keep-only-in-memory", rejected.loginPassword)
    assertFalse(rejected.loginConnectionLost)
    assertNull(sdk.activeProfile())

    server.authStatus.set(503)
    withContext(Dispatchers.Main) { model.submitLogin() }
    val offline = settled(model) { it.loginConnectionLost }
    assertEquals(app.localizedString(R.string.login_connection_lost), offline.loginError)
    assertEquals("keep-only-in-memory", offline.loginPassword)
    withContext(Dispatchers.Main) { model.loginBack() }
    assertEquals(server.baseUrl, model.state.value.loginServer)
    assertEquals("viewer", model.state.value.loginUsername)
    withContext(Dispatchers.Main) { model.changeLoginServer("${server.baseUrl}/changed") }
    assertNull(model.state.value.loginIdentity)
    assertEquals("", model.state.value.loginPassword)
    withContext(Dispatchers.Main) { model.cancelLogin() }
    assertFalse(model.state.value.showSignIn)
    assertTrue(sdk.savedProfiles().profiles.isEmpty())
  }

  @Test fun backCancelsPendingProbeAndLoginAndLateSuccessCannotActivate() = fixture { _, model, sdk, server ->
    val probe = server.holdNext()
    withContext(Dispatchers.Main) { model.addAccount(); model.changeLoginServer(server.baseUrl); model.connectLoginServer(); model.connectLoginServer() }
    probe.awaitRequest()
    assertEquals(1, server.requests.get())
    withContext(Dispatchers.Main) { model.loginBack() }
    assertFalse(settled(model) { !it.showSignIn }.showSignIn)
    probe.releaseAndAwaitFinished()

    withContext(Dispatchers.Main) { model.addAccount(); model.connectLoginServer() }
    settled(model) { it.loginStep == LoginStep.Account }
    server.authStatus.set(200)
    val login = server.holdNext()
    withContext(Dispatchers.Main) { model.changeLoginUsername("viewer"); model.changeLoginPassword("temporary"); model.submitLogin() }
    login.awaitRequest()
    withContext(Dispatchers.Main) { model.loginBack(); model.cancelLogin() }
    assertFalse(settled(model) { !it.showSignIn }.showSignIn)
    assertEquals("", model.state.value.loginPassword)
    login.releaseAndAwaitFinished()
    // Drive another complete real request after the cancelled response. Its result must own the UI.
    withContext(Dispatchers.Main) { model.addAccount(); model.connectLoginServer() }
    settled(model) { it.loginStep == LoginStep.Account }
    assertNull(sdk.activeProfile())
    assertTrue(sdk.savedProfiles().profiles.isEmpty())
    assertEquals("", model.state.value.loginPassword)
  }

  @Test fun restrictedEmbyAllowsExplicitEmptyPasswordLoginAndCancelledAttemptKeepsCurrentProfile() = fixture { _, model, sdk, server ->
    server.authStatus.set(200)
    sdk.loginAndActivate(server.baseUrl, "previous-account")
    val previousKey = requireNotNull(sdk.activeProfile()).key
    server.publicInfoStatus.set(403)
    withContext(Dispatchers.Main) { model.addAccount(); model.changeLoginServer(server.baseUrl); model.connectLoginServer() }
    settled(model) { it.loginPublicInfoRestricted }
    assertNull(model.state.value.loginIdentity)
    withContext(Dispatchers.Main) {
      model.continueLoginManually(); model.changeLoginUsername("viewer"); model.submitLogin() // A manual flow must not guess the provider.
    }
    assertEquals(previousKey, sdk.activeProfile()?.key)
    assertFalse(model.state.value.loginBusy)
    assertFalse(requireNotNull(model.state.value.loginIdentity).providerSelected)
    assertNull(model.state.value.loginIdentity?.name)
    val cancelled = server.holdNextEmbyAuthentication()
    withContext(Dispatchers.Main) { model.changeLoginProvider(false); model.submitLogin() }
    cancelled.awaitRequest()
    assertEquals(previousKey, sdk.activeProfile()?.key)
    withContext(Dispatchers.Main) { model.loginBack(); model.cancelLogin() }
    settled(model) { !it.showSignIn }
    cancelled.releaseAndAwaitFinished()

    withContext(Dispatchers.Main) { model.addAccount(); model.connectLoginServer() }
    settled(model) { it.loginPublicInfoRestricted }
    assertEquals(previousKey, sdk.activeProfile()?.key)
    withContext(Dispatchers.Main) {
      model.continueLoginManually(); model.changeLoginProvider(false); model.changeLoginRemember(true); model.submitLogin()
    }
    settled(model) { !it.showSignIn && it.activeProfileKey != previousKey }
    assertEquals(Provider.EMBY, sdk.activeProfile()?.provider)
    assertEquals("viewer", sdk.activeProfile()?.userName)
    assertEquals("", model.state.value.loginPassword)
    assertTrue("real Emby fallback must receive an explicitly empty password", server.receivedEmptyEmbyPassword.get())
    assertEquals(1, sdk.savedProfiles().profiles.size)
  }

  private suspend fun settled(model: AppViewModel, predicate: (AppUiState) -> Boolean): AppUiState =
    withTimeout(15_000) { model.state.first { !it.loginBusy && predicate(it) } }

  private fun fixture(test: suspend (JellyPilotApplication, AppViewModel, JellypilotSdk, LoginFixtureServer) -> Unit) = runBlocking {
    withIsolatedSdk("login-flow", "Login flow fixture") { app, sdk, store ->
      val model = withContext(Dispatchers.Main) { AppViewModel(app, sdk).also { store.put("login", it) } }
      LoginFixtureServer().use { server -> test(app, model, sdk, server) }
    }
  }
}

private class LoginFixtureServer : AutoCloseable {
  private val gates = ConcurrentLinkedQueue<ResponseGate>()
  private val embyAuthGates = ConcurrentLinkedQueue<ResponseGate>()
  val requests = AtomicInteger(0)
  val authStatus = AtomicInteger(401)
  val publicInfoStatus = AtomicInteger(200)
  val receivedEmptyEmbyPassword = AtomicBoolean(false)

  private val server = TestMediaServer(pathPrefix = "/media", ignoreConnectionErrors = true) { exchange ->
    val path = exchange.request.path
    val authentication = path.endsWith("/Users/AuthenticateByName")
    val embyAuthentication = authentication && path.contains("/emby/")
    var gate = gates.poll()
    if (embyAuthentication) {
      gate = gate ?: embyAuthGates.poll()
      receivedEmptyEmbyPassword.set(exchange.request.bodyJson().optString("Pw", "missing").isEmpty())
    }
    requests.incrementAndGet()
    try {
      gate?.hold(15)
      val status = when {
        path.endsWith("/System/Info/Public") -> publicInfoStatus.get()
        authentication && publicInfoStatus.get() == 403 && !embyAuthentication -> 403
        authentication -> authStatus.get()
        else -> 200
      }
      val content = when {
        path.endsWith("/System/Info/Public") -> publicInfoJson("Fixture media room", "10.10.0", "Jellyfin Server")
        path.endsWith("/System/Info") -> publicInfoJson("Fixture Emby room", "4.9.3.0")
        authentication -> authResponseJson(FIXTURE_USER_ONE, exchange.request.bodyJson().optString("Username"), "fixture-token")
        else -> "{}"
      }
      exchange.respondJson(content, status)
    } catch (_: IOException) { /* Cancelled requests may close their socket before the released response. */ }
    finally { gate?.complete() }
  }

  val baseUrl: String get() = server.baseUrl
  fun holdNext(): ResponseGate = server.trackGate(ResponseGate()).also(gates::add)
  fun holdNextEmbyAuthentication(): ResponseGate = server.trackGate(ResponseGate()).also(embyAuthGates::add)
  override fun close() = server.close()
}
