package io.github.hewel.jellypilot

import androidx.test.ext.junit.runners.AndroidJUnit4
import io.github.hewel.jellypilot.ui.AppUiState
import io.github.hewel.jellypilot.ui.Destination
import io.github.hewel.jellypilot.ui.LoginStep
import io.github.hewel.jellypilot.ui.PersonalListKind
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

/** Retained collection behavior through the real ViewModel -> UniFFI -> HTTP boundary. */
@RunWith(AndroidJUnit4::class)
class PersonalListRetentionTest {
  private var diagnosticServer: PersonalListServer? = null

  @Test fun returningFromDetailRefreshesDirtyWatchlistWithoutLosingLoadedDepth() = fixture { model, _ ->
    onMain { model.navigate(Destination.Lists) }
    settled(model, "Await it.listItems.size == 50 && it.favoriteCount == 75") { it.listItems.size == 50 && it.favoriteCount == 75 }
    onMain { model.loadMoreList() }
    settled(model, "Await it.listItems.size == 75") { it.listItems.size == 75 }
    val added = listItemId(0)
    onMain { model.showDetail(added) }
    settled(model, "Await it.detail?.id == added") { it.detail?.id == added }
    onMain { model.setWatchlist(added, true) }
    settled(model, "Await it.detail?.inWatchlist == true && it.detail.updating == false") { it.detail?.inWatchlist == true && it.detail.updating == false }
    onMain { model.back() }
    val returned = settled(model, "Await it.detail == null && it.listItems.any { item -> item.id == added }") { it.detail == null && it.listItems.any { item -> item.id == added } }
    assertEquals(76, returned.listItems.size)
    assertEquals(76, returned.listCount)
    assertFalse(returned.listHasMore)
  }

  @Test fun queuedPaginationRebuildsDirtyFavoritePrefixBeforeContinuing() = fixture { model, _ ->
    onMain { model.navigate(Destination.Lists); model.selectList(PersonalListKind.Favorites) }
    settled(model, "Await it.listItems.size == 50") { it.listItems.size == 50 }
    val added = listItemId(0)
    onMain { model.showDetail(added) }
    settled(model, "Await it.detail?.id == added") { it.detail?.id == added }
    onMain { model.setFavorite(added, true) }
    settled(model, "Await it.detail?.favorite == true && it.detail.updating == false") { it.detail?.favorite == true && it.detail.updating == false }
    // A queued source-list pagination intent may reach the ViewModel while detail is still open.
    onMain { model.loadMoreList() }
    val paged = settled(model, "Await it.listItems.size == 76") { it.listItems.size == 76 }
    assertEquals(added, paged.listItems.first().id)
    assertEquals(76, paged.favoriteCount)
    assertFalse(paged.listHasMore)
    onMain { model.back() }
    assertEquals(paged.listItems.map { it.id }, model.state.value.listItems.map { it.id })
  }

  @Test fun removalAndUndoResumeDirtyCollectionRefreshAfterTheirBusyGate() = fixture { model, server ->
    onMain { model.navigate(Destination.Lists) }
    settled(model, "Await it.listItems.size == 50 && it.favoriteCount == 75") { it.listItems.size == 50 && it.favoriteCount == 75 }
    onMain { model.loadMoreList() }
    settled(model, "Await it.listItems.size == 75") { it.listItems.size == 75 }
    onMain { model.selectList(PersonalListKind.Favorites) }
    settled(model, "Await it.listItems.size == 50") { it.listItems.size == 50 }
    val removed = model.state.value.listItems.first().id
    suspend fun dirtyWatchlist(id: String) {
      onMain { model.showDetail(id) }
      settled(model, "Await it.detail?.id == id") { it.detail?.id == id }
      onMain { model.setWatchlist(id, true) }
      settled(model, "Await it.detail?.inWatchlist == true && it.detail.updating == false") { it.detail?.inWatchlist == true && it.detail.updating == false }
      onMain { model.back() }
    }
    dirtyWatchlist(listItemId(0))
    val removal = server.holdNextFavoriteMutation()
    onMain { model.removeListItems(listOf(removed)) }
    removal.awaitRequest("request did not start")
    onMain { model.selectList(PersonalListKind.Watchlist) }
    assertTrue(model.state.value.listBusy)
    assertFalse(model.state.value.listItems.any { it.id == listItemId(0) })
    removal.releaseAndAwaitFinished()
    settled(model, "Await !it.listBusy && it.listItems.size == 76") { !it.listBusy && it.listItems.size == 76 }

    onMain { model.selectList(PersonalListKind.Favorites) }
    settled(model, "Await it.listItems.isNotEmpty()") { it.listItems.isNotEmpty() }
    dirtyWatchlist(listItemId(-1))
    val undo = server.holdNextFavoriteMutation()
    onMain { model.undoListRemoval() }
    undo.awaitRequest("request did not start")
    onMain { model.selectList(PersonalListKind.Watchlist) }
    assertTrue(model.state.value.listUndo?.busy == true)
    assertFalse(model.state.value.listItems.any { it.id == listItemId(-1) })
    undo.releaseAndAwaitFinished()
    val restored = settled(model, "Await it.listUndo == null && it.listItems.size == 77") { it.listUndo == null && it.listItems.size == 77 }
    assertEquals(77, restored.listCount)
    assertTrue(restored.listItems.any { it.id == listItemId(-1) })
  }

  @Test fun bothListsRetainLoadedPagesAndRemovalUndoCannotReviveOldMembership() = fixture { model, server ->
    onMain { model.navigate(Destination.Lists) }
    val first = settled(model, "Await it.listItems.size == 50 && it.favoriteCount == 75") { it.listItems.size == 50 && it.favoriteCount == 75 }
    assertEquals(75, first.listCount)
    onMain { model.loadMoreList() }
    val watchlist = settled(model, "Await it.listItems.size == 75") { it.listItems.size == 75 }
    onMain { model.selectList(PersonalListKind.Favorites) }
    settled(model, "Await it.listItems.size == 50") { it.listItems.size == 50 }
    onMain { model.loadMoreList() }
    val favorites = settled(model, "Await it.listItems.size == 75") { it.listItems.size == 75 }
    val requests = server.favoriteRequests.get()
    onMain { model.selectList(PersonalListKind.Watchlist) }
    assertEquals(watchlist.listItems.map { it.id }, model.state.value.listItems.map { it.id })
    onMain { model.selectList(PersonalListKind.Favorites) }
    assertEquals(favorites.listItems.map { it.id }, model.state.value.listItems.map { it.id })
    assertEquals(requests, server.favoriteRequests.get())

    val removed = favorites.listItems[60].id
    onMain { model.removeListItems(listOf(removed)) }
    settled(model, "Await !it.listBusy && it.listUndo != null") { !it.listBusy && it.listUndo != null }
    onMain { model.selectList(PersonalListKind.Watchlist); model.selectList(PersonalListKind.Favorites) }
    val after = settled(model, "Await it.listItems.size == 74") { it.listItems.size == 74 }
    assertFalse(after.listItems.any { it.id == removed })
    assertEquals(74, after.favoriteCount)
    onMain { model.undoListRemoval() }
    val undone = settled(model, "Await it.listUndo == null && it.listItems.size == 75") { it.listUndo == null && it.listItems.size == 75 }
    assertEquals(favorites.listItems.map { it.id }, undone.listItems.map { it.id })
    onMain { model.selectList(PersonalListKind.Watchlist); model.selectList(PersonalListKind.Favorites) }
    assertEquals(favorites.listItems.map { it.id }, model.state.value.listItems.map { it.id })
  }

  @Test fun cancelledPageCannotReplaceAnotherListAndAccountSwitchClearsRetainedContent() = fixture { model, server ->
    onMain { model.navigate(Destination.Lists) }
    settled(model, "Await it.favoriteCount == 75") { it.favoriteCount == 75 }
    onMain { model.selectList(PersonalListKind.Favorites) }
    settled(model, "Await it.listItems.size == 50") { it.listItems.size == 50 }
    val pending = server.holdNextFavoritePage()
    onMain { model.loadMoreList() }
    pending.awaitRequest("request did not start")
    onMain { model.selectList(PersonalListKind.Watchlist) }
    pending.releaseAndAwaitFinished()
    onMain { model.selectList(PersonalListKind.Favorites) }
    assertEquals(50, model.state.value.listItems.size)
    onMain { model.loadMoreList() }
    settled(model, "Await it.listItems.size == 75") { it.listItems.size == 75 }

    val oldRefresh = server.holdNextFavoritePage()
    onMain { model.refreshPersonalList() }
    oldRefresh.awaitRequest("request did not start")
    onMain { model.disconnect() }
    settled(model, "Await !it.loginBusy && it.activeName == null") { !it.loginBusy && it.activeName == null }
    oldRefresh.releaseAndAwaitFinished()
    onMain { model.addAccount(); model.changeLoginServer(server.baseUrl); model.connectLoginServer() }
    settled(model, "Await !it.loginBusy && it.loginStep == LoginStep.Account") { !it.loginBusy && it.loginStep == LoginStep.Account }
    onMain { model.changeLoginUsername("second"); model.submitLogin() }
    settled(model, "Await !it.loginBusy && it.activeName == \"second\"") { !it.loginBusy && it.activeName == "second" }
    onMain { model.navigate(Destination.Lists); model.selectList(PersonalListKind.Favorites) }
    val second = settled(model, "Await it.favoriteCount == 0") { it.favoriteCount == 0 }
    assertTrue(second.listItems.isEmpty())
    assertEquals(0, second.listCount)
  }

  @Test fun failedCountKeepsUsableWatchlistAndRemainsUnknownUntilRetry() = fixture { model, server ->
    server.favoriteStatus.set(503)
    onMain { model.navigate(Destination.Lists) }
    val failed = settled(model, "Await it.error != null") { it.error != null }
    assertEquals(50, failed.listItems.size)
    assertEquals(75, failed.listCount)
    assertNull(failed.favoriteCount)
    server.favoriteStatus.set(200)
    onMain { model.refreshPersonalList() }
    val retried = settled(model, "Await it.favoriteCount == 75") { it.favoriteCount == 75 }
    assertEquals(50, retried.listItems.size)
    assertNull(retried.error)
  }

  private suspend fun settled(model: AppViewModel, stage: String, predicate: (AppUiState) -> Boolean): AppUiState = try {
    withTimeout(15_000) { model.state.first { !it.busy && predicate(it) } }
  } catch (error: TimeoutCancellationException) {
    val state = model.state.value
    throw AssertionError("Timed out: $stage; active=${state.activeName}, destination=${state.destination}, " +
      "busy=${state.busy}, listBusy=${state.listBusy}, loginBusy=${state.loginBusy}, selected=${state.selectedList}, " +
      "items=${state.listItems.size}, watchlist=${state.listCount}, favorites=${state.favoriteCount}, more=${state.listHasMore}, " +
      "detail=${state.detail?.id}, detailUpdating=${state.detail?.updating}, detailWatchlist=${state.detail?.inWatchlist}, " +
      "undo=${state.listUndo}, error=${state.error}, loginError=${state.loginError}; " +
      "requests=${diagnosticServer?.requests}, unexpected=${diagnosticServer?.unexpected}, failures=${diagnosticServer?.failures}", error)
  }

  private suspend fun onMain(action: () -> Unit) = withContext(Dispatchers.Main.immediate) { action() }

  private fun fixture(test: suspend (AppViewModel, PersonalListServer) -> Unit) = runBlocking {
    withIsolatedSdk("personal-lists", "Personal lists fixture") { app, sdk, store ->
      PersonalListServer().use { server ->
        diagnosticServer = server
        sdk.loginAndActivate(server.baseUrl, "first")
        val token = sdk.newOperationToken()
        try {
          val items = sdk.videoItemsByIds(token, (1..75).map(::listItemId))
          assertEquals("Fixture item lookup must return all seeded items; requests=${server.requests}", 75, items.size)
          items.forEach { sdk.watchlistAdd(token, it) }
          assertEquals("Fixture must persist all Watchlist memberships before creating the ViewModel", 75, sdk.watchlistItems(token).size)
        } finally { token.cancel(); token.destroy() }
        val model = withContext(Dispatchers.Main.immediate) { AppViewModel(app, sdk).also { store.put("lists", it) } }
        settled(model, "Fixture initialized with first profile and 75 seeded watchlist records") { it.activeName == "first" && it.listCount == 75 }
        test(model, server)
        assertTrue("unexpected fixture endpoints: ${server.unexpected}", server.unexpected.isEmpty())
        assertTrue("fixture failures: ${server.failures}", server.failures.isEmpty())
      }
    }
  }
}

private class PersonalListServer : AutoCloseable {
  private val favorites = ConcurrentHashMap.newKeySet<String>().apply { addAll((1..75).map(::listItemId)) }
  private val pending = AtomicReference<ResponseGate?>(null)
  private val pendingMutation = AtomicReference<ResponseGate?>(null)
  val favoriteRequests = AtomicInteger()
  val favoriteStatus = AtomicInteger(200)

  private val server = TestMediaServer { exchange ->
    val req = exchange.request
    val path = req.path
    val second = req.headers.values.any { it.contains("token-second") }
    when {
      path == "/Items" && req.query.containsKey("isfavorite") -> {
        favoriteRequests.incrementAndGet()
        val gate = pending.getAndSet(null)
        try {
          gate?.hold()
          val start = req.queryParam("startindex")?.toInt() ?: 0
          val limit = req.queryParam("limit")?.toInt() ?: 50
          val ids = if (second) emptyList() else favorites.sorted()
          exchange.respondJson(pageJson(JSONArray(ids.drop(start).take(limit).map(::item)), ids.size, start), favoriteStatus.get())
        } catch (error: IOException) { if (gate == null) throw error }
        finally { gate?.complete() }
      }
      path.startsWith("/UserFavoriteItems/") -> {
        val gate = pendingMutation.getAndSet(null)
        try {
          gate?.hold()
          val id = path.substringAfterLast('/').replace("-", "")
          if (req.method == "DELETE") favorites.remove(id) else favorites.add(id)
          exchange.respondJson(JSONObject().put("Key", id).put("Played", false).put("IsFavorite", id in favorites))
        } finally { gate?.complete() }
      }
      path.startsWith("/Items/") -> exchange.respondJson(
        if (path.endsWith("/Similar")) pageJson() else item(path.substringAfterLast('/').replace("-", "")),
      )
      path == "/Users/AuthenticateByName" -> {
        val name = req.bodyJson().getString("Username")
        exchange.respondJson(authResponseJson(if (name == "second") FIXTURE_USER_TWO else FIXTURE_USER_ONE, name, "token-$name"))
      }
      path == "/System/Info/Public" -> exchange.respondJson(publicInfoJson("Fixture", "10.10.0", "Jellyfin Server"))
      path in listOf("/UserViews", "/UserItems/Resume", "/Shows/NextUp") -> exchange.respondJson(pageJson())
      path == "/Items" -> {
        val ids = req.queryParam("ids").orEmpty().split(',').filter { it.isNotEmpty() }.map { it.replace("-", "") }
        exchange.respondJson(pageJson(JSONArray(ids.map(::item)), ids.size))
      }
      else -> { unexpectedPaths += path; exchange.respondJson("{}") }
    }
  }

  val baseUrl: String get() = server.baseUrl
  val requests get() = server.recordedRequests
  val unexpected get() = server.unexpectedPaths
  val failures get() = server.failures
  fun holdNextFavoritePage(): ResponseGate = server.trackGate(ResponseGate()).also { check(pending.compareAndSet(null, it)) }
  fun holdNextFavoriteMutation(): ResponseGate = server.trackGate(ResponseGate()).also { check(pendingMutation.compareAndSet(null, it)) }
  private fun item(id: String) = mediaItemJson(id, "Movie ${id.takeLast(4).toInt(16)}", "Movie", favorite = id in favorites)
  override fun close() = server.close()
}

private fun listItemId(index: Int) = (0x100 + index).toString(16).padStart(32, '0')
