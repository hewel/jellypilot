package io.github.hewel.jellypilot

import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.hewel.jellypilot.ffi.JellypilotSdk
import io.github.hewel.jellypilot.ui.AppUiState
import io.github.hewel.jellypilot.ui.BrowseUiStatus
import io.github.hewel.jellypilot.ui.ConnectionHealth
import io.github.hewel.jellypilot.ui.Destination
import io.github.hewel.jellypilot.ui.LoginStep
import java.io.IOException
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

/** Exercises the real AppViewModel -> UniFFI -> authenticated HTTP boundary with isolated accounts. */
@RunWith(AndroidJUnit4::class)
class AccountConnectionHealthTest {
  @Test fun failedProbeRetainsSessionAndRetryDeduplicatesWithoutReauthentication() = fixture { app, model, sdk, server ->
    val scopeToken = sdk.newOperationToken()
    val originalScope = try { scopeToken.scopeRef() } finally { scopeToken.cancel(); scopeToken.destroy() }
    val originalIntent = app.player.businessIntent
    val requestsBefore = server.viewRequests.get()
    val failed = server.holdNextViews(503)
    withContext(Dispatchers.Main) { model.navigate(Destination.Account) }
    failed.awaitRequest("authenticated probe never reached fixture")
    withContext(Dispatchers.Main) { model.retryConnectionCheck(); model.retryConnectionCheck() }
    assertEquals(ConnectionHealth.Checking, model.state.value.connectionHealth)
    assertEquals(requestsBefore + 1, server.viewRequests.get())
    failed.release()
    settled(model) { it.connectionHealth == ConnectionHealth.Failed }
    assertEquals("viewer", model.state.value.activeName)
    assertEquals(originalScope.profileKey, sdk.activeProfile()?.key)
    assertTrue(sdk.isScopeActive(originalScope))
    assertEquals(1, sdk.savedProfiles().profiles.size)

    val retry = server.holdNextViews(200)
    withContext(Dispatchers.Main) { model.retryConnectionCheck(); model.retryConnectionCheck() }
    retry.awaitRequest("authenticated probe never reached fixture")
    assertEquals(requestsBefore + 2, server.viewRequests.get())
    retry.release()
    settled(model) { it.connectionHealth == ConnectionHealth.Connected }
    assertEquals(1, server.authentications.get())
    assertEquals(0, server.unauthenticatedViews.get())
    assertTrue(sdk.isScopeActive(originalScope))
    assertEquals(originalIntent, app.player.businessIntent)

    // A missing media item is a failed request, but a successful independent probe keeps My connected.
    val afterMissingItem = server.holdNextViews(200)
    withContext(Dispatchers.Main) { model.showDetail(MISSING_ITEM) }
    afterMissingItem.awaitRequest("authenticated probe never reached fixture")
    afterMissingItem.release()
    settled(model) { !it.busy && it.error != null && it.connectionHealth == ConnectionHealth.Connected }
    assertTrue(sdk.isScopeActive(originalScope))

    // The SDK browse failure is also only a reason to probe, not evidence of a dead server.
    server.itemsStatus.set(404)
    val afterBrowserFailure = server.holdNextViews(200)
    withContext(Dispatchers.Main) { model.navigate(Destination.Library) }
    afterBrowserFailure.awaitRequest("authenticated probe never reached fixture")
    afterBrowserFailure.release()
    settled(model) { it.browser.status == BrowseUiStatus.Failed && it.connectionHealth == ConnectionHealth.Connected }
  }

  @Test fun accountSwitchAndDisconnectFenceLateProbeResponses() = fixture { _, model, sdk, server ->
    val previousKey = sdk.activeProfile()?.key
    val oldProbe = server.holdNextViews(503)
    withContext(Dispatchers.Main) { model.navigate(Destination.Account) }
    oldProbe.awaitRequest("authenticated probe never reached fixture")
    withContext(Dispatchers.Main) { model.addAccount(); model.changeLoginServer(server.baseUrl); model.connectLoginServer() }
    settled(model) { !it.loginBusy && it.loginStep == LoginStep.Account }
    withContext(Dispatchers.Main) { model.changeLoginUsername("second"); model.submitLogin() }
    settled(model) { !it.loginBusy && !it.busy && it.activeProfileKey != previousKey && it.activeName == "second" }
    withContext(Dispatchers.Main) { model.navigate(Destination.Account) }
    settled(model) { it.connectionHealth == ConnectionHealth.Connected }
    oldProbe.releaseAndAwaitFinished()
    withContext(Dispatchers.Main) {
      assertEquals("second", model.state.value.activeName)
      assertEquals(ConnectionHealth.Connected, model.state.value.connectionHealth)
      assertEquals(sdk.activeProfile()?.key, model.state.value.activeProfileKey)
    }

    val disconnecting = server.holdNextViews(200)
    withContext(Dispatchers.Main) { model.retryConnectionCheck() }
    disconnecting.awaitRequest("authenticated probe never reached fixture")
    withContext(Dispatchers.Main) { model.disconnect() }
    settled(model) { !it.loginBusy && it.activeProfileKey == null }
    disconnecting.releaseAndAwaitFinished()
    withContext(Dispatchers.Main) {
      assertNull(sdk.activeProfile())
      assertEquals(ConnectionHealth.Unchecked, model.state.value.connectionHealth)
    }
  }

  private suspend fun settled(model: AppViewModel, predicate: (AppUiState) -> Boolean): AppUiState =
    withTimeout(15_000) { model.state.first(predicate) }

  private fun fixture(test: suspend (JellyPilotApplication, AppViewModel, JellypilotSdk, HealthFixtureServer) -> Unit) = runBlocking {
    withIsolatedSdk("account-health", "Account health fixture") { app, sdk, store ->
      HealthFixtureServer().use { server ->
        sdk.loginAndActivate(server.baseUrl, "viewer", remember = true)
        val model = withContext(Dispatchers.Main) { AppViewModel(app, sdk).also { store.put("account-health", it) } }
        settled(model) { !it.busy && it.libraries.isNotEmpty() && it.activeName == "viewer" }
        test(app, model, sdk, server)
      }
    }
  }

  private companion object { const val MISSING_ITEM = "000000000000000000000000000000ff" }
}

private class HealthFixtureServer : AutoCloseable {
  private val gates = ConcurrentLinkedQueue<ResponseGate>()
  val viewRequests = AtomicInteger(0)
  val unauthenticatedViews = AtomicInteger(0)
  val authentications = AtomicInteger(0)
  val itemsStatus = AtomicInteger(200)

  private val server = TestMediaServer(pathPrefix = "/media", ignoreConnectionErrors = true) { exchange ->
    val path = exchange.request.path
    val authentication = path.endsWith("/Users/AuthenticateByName")
    val views = path.endsWith("/UserViews") || path.endsWith("/Views")
    var gate: ResponseGate? = null
    try {
      if (views) {
        viewRequests.incrementAndGet()
        if (exchange.request.headers.none { (k, v) -> k.contains("authorization") && v.contains("fixture-token") }) unauthenticatedViews.incrementAndGet()
        gate = gates.poll()
        gate?.hold()
      }
      val status = when {
        gate != null -> gate.status()
        path.endsWith("000000000000000000000000000000ff") -> 404
        path.endsWith("/Items") -> itemsStatus.get()
        else -> 200
      }
      val content = when {
        path.endsWith("/System/Info/Public") -> publicInfoJson("Health fixture", "10.10.0", "Jellyfin Server")
        authentication -> {
          authentications.incrementAndGet()
          val username = exchange.request.bodyJson().optString("Username")
          authResponseJson(if (username == "second") FIXTURE_USER_TWO else FIXTURE_USER_ONE, username, "fixture-token")
        }
        views -> """{"Items":[{"Id":"00000000000000000000000000000010","Name":"Movies","Type":"CollectionFolder","CollectionType":"movies"}],"TotalRecordCount":1}"""
        path.endsWith("/Latest") -> "[]"
        path.endsWith("/Items") || path.endsWith("/Resume") || path.endsWith("/NextUp") -> """{"Items":[],"TotalRecordCount":0}"""
        else -> "{}"
      }
      exchange.respondJson(content, status)
    } catch (_: IOException) { /* Cancellation closes old-scope requests before a held response is released. */ }
    finally { gate?.complete() }
  }

  val baseUrl: String get() = server.baseUrl
  fun holdNextViews(status: Int): ResponseGate = server.trackGate(ResponseGate(status)).also(gates::add)
  override fun close() = server.close()
}
