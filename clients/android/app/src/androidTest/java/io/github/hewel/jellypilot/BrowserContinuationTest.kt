package io.github.hewel.jellypilot

import android.os.Looper
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hewel.jellypilot.ffi.*
import io.github.hewel.jellypilot.ui.AppUiState
import io.github.hewel.jellypilot.ui.BrowseUiStatus
import io.github.hewel.jellypilot.ui.Destination
import io.github.hewel.jellypilot.ui.LibrarySort
import io.github.hewel.jellypilot.ui.PlayedFilter
import java.io.File
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Exercises the grid's synchronous setter with a real Main.immediate UniFFI continuation. */
@RunWith(AndroidJUnit4::class)
class BrowserContinuationTest {
  @Test fun displayRangeReturnsWhileMainImmediateSnapshotWaiterResumes() {
    runBlocking {
      val context = InstrumentationRegistry.getInstrumentation().targetContext
      val directory = File(context.cacheDir, "browser-continuation-${UUID.randomUUID()}").apply { mkdirs() }
      val sdk = JellypilotSdk(SdkConfig(directory.path, "Browser continuation fixture"), inMemoryCredentialStore(), null)
      val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
      val mainFinished = CountDownLatch(1)
      val phase = AtomicReference("preparing isolated library")
      val failure = AtomicReference<Throwable?>(null)
      var browser: BrowseSession? = null
      var mainStarted = false
      try {
        browserContinuationServer().use { server ->
          sdk.loginAndActivate(server.baseUrl, "fixture-user", "fixture-password")
          val session = sdk.openBrowser(BrowseQuery.Library(
            VideoLibraryShortcut("00000000000000000000000000000020", "Fixture library", "movies", 24, null),
            BrowsePreferences(VideoLibrarySort.TITLE, VideoLibrarySortDirection.ASCENDING, VideoLibraryPlayedFilter.ALL, false),
          ))
          browser = session
          val initial = awaitReady(session)
          assertTrue("fixture must exercise virtual library windows", initial.isVirtual)
          assertEquals(24u, initial.totalCount)

          mainStarted = true
          scope.launch {
            try {
              coroutineScope {
                for (start in listOf(0u, 6u, 12u, 0u)) {
                  assertEquals(Looper.getMainLooper(), Looper.myLooper())
                  val before = session.snapshot()
                  // UNDISPATCHED registers the real Rust waiter before the synchronous setter.
                  val pending = async(start = CoroutineStart.UNDISPATCHED) { session.nextSnapshot(before.revision) }
                  assertFalse("nextSnapshot must be suspended before changing the window", pending.isCompleted)
                  phase.set("Main.immediate setDisplayRange($start, ${start + 6u}) has not returned")
                  session.setDisplayRange(before.viewportRevision, start, start + 6u)
                  phase.set("waiting for the updated snapshot at $start")
                  val updated = pending.await()
                  assertTrue("the setter must publish a new snapshot", updated.revision > before.revision)
                  assertEquals(start, updated.visibleStart)
                  assertEquals((start.toInt() until start.toInt() + 6).map { "Movie $it" }, updated.items.map { it?.name })
                }
                val before = session.snapshot()
                val pending = async(start = CoroutineStart.UNDISPATCHED) { session.nextSnapshot(before.revision) }
                assertFalse(pending.isCompleted)
                phase.set("Main.immediate setPreferences has not returned")
                session.setPreferences(before.preferences.copy(favoritesOnly = true))
                val changed = pending.await()
                assertTrue(changed.preferences.favoritesOnly)
                assertNotEquals(before.identity, changed.identity)
                assertTrue(changed.viewportRevision > before.viewportRevision)
                val current = awaitReady(session)
                session.setDisplayRange(before.viewportRevision, 12u, 18u)
                assertEquals("old geometry must not advance the edited query", current.revision, session.snapshot().revision)
                assertEquals(0u, session.snapshot().visibleStart)
              }
            } catch (error: Throwable) { failure.set(error) }
            finally { mainFinished.countDown() }
          }
          // A native mutex can block Main itself, so a Main-dispatched coroutine timeout is insufficient.
          val completed = mainFinished.await(15, TimeUnit.SECONDS)
          assertTrue("Browser continuation timed out: ${phase.get()}. A native Main-thread deadlock requires terminating the instrumentation process.", completed)
          failure.get()?.let { throw it }
          assertTrue("fixture received unexpected endpoints: ${server.unexpectedPaths}", server.unexpectedPaths.isEmpty())
          assertTrue("fixture request failures: ${server.failures}", server.failures.isEmpty())
        }
      } finally {
        // Re-entering this session after a native deadlock would also block the instrumentation thread.
        if (!mainStarted || mainFinished.count == 0L) {
          scope.cancel(); browser?.shutdown(); browser?.destroy()
          try { withTimeout(15_000) { sdk.disconnect() } }
          finally { sdk.shutdown(); sdk.destroy(); directory.deleteRecursively() }
        }
      }
    }
  }

  @Test fun libraryEditsKeepTheirOwnerAndRejectOldViewportAcrossRetainedNavigation() = runBlocking {
    suspend fun onMain(action: () -> Unit) = withContext(Dispatchers.Main.immediate) { action() }
    suspend fun ready(model: AppViewModel, predicate: (AppUiState) -> Boolean = { true }): AppUiState =
      withTimeout(15_000) { model.state.first { !it.busy && it.browser.status == BrowseUiStatus.Ready && !it.browser.loadingMore && predicate(it) } }
    withIsolatedSdk("browser-owner", "Browser owner fixture") { app, sdk, store ->
      browserContinuationServer().use { server ->
        sdk.loginAndActivate(server.baseUrl, "fixture")
        val model = withContext(Dispatchers.Main.immediate) { AppViewModel(app, sdk).also { store.put("browse", it) } }
        withTimeout(15_000) { model.state.first { it.activeName != null && !it.busy && it.libraries.size == 2 } }
        onMain { model.navigate(Destination.Library) }
        val initial = ready(model)
        onMain { model.setBrowserDisplayRange(initial.browser.generation, initial.browser.viewportRevision, 12u, 18u) }
        ready(model) { it.browser.visibleStart == 12u }
        onMain { model.setLibrarySort(LibrarySort.Title); model.setLibraryFilters(PlayedFilter.Unplayed, true) }
        val edited = ready(model) { it.librarySort == LibrarySort.Title && it.libraryPlayed == PlayedFilter.Unplayed && it.libraryFavorites }
        assertEquals("condition edits retain the query owner", initial.browser.generation, edited.browser.generation)
        assertNotEquals(initial.browser.identity, edited.browser.identity)
        assertTrue(edited.browser.viewportRevision > initial.browser.viewportRevision)
        assertEquals(0u, edited.browser.visibleStart)
        onMain { model.setBrowserDisplayRange(initial.browser.generation, initial.browser.viewportRevision, 12u, 18u) }
        assertEquals(edited.browser.revision, model.state.value.browser.revision)

        onMain { model.navigate(Destination.Search); model.search("Movie") }
        ready(model)
        assertTrue("search snapshots must not overwrite ephemeral library conditions", model.state.value.libraryFavorites)
        onMain {
          model.search("New title")
          assertTrue("previous results still clickable during debounce", model.state.value.browser.slots.isEmpty())
          model.back()
        }
        val restored = ready(model) { it.destination == Destination.Library }
        assertEquals(edited.browser.generation, restored.browser.generation)
        assertEquals(edited.browser.viewportRevision, restored.browser.viewportRevision)
        assertEquals(PlayedFilter.Unplayed, restored.libraryPlayed)
        onMain { model.selectLibrary(model.state.value.libraries.last().id) }
        val selected = ready(model) { it.browser.generation != edited.browser.generation }
        assertEquals(LibrarySort.Title, selected.librarySort)
        assertEquals(PlayedFilter.Unplayed, selected.libraryPlayed)
        assertTrue(selected.libraryFavorites)

        onMain { model.disconnect() }
        withTimeout(15_000) { model.state.first { !it.loginBusy && it.activeName == null } }
        onMain { model.setBrowserDisplayRange(selected.browser.generation, selected.browser.viewportRevision, 12u, 18u) }
        assertEquals(BrowseUiStatus.Inactive, model.state.value.browser.status)
        assertTrue("fixture received unexpected endpoints: ${server.unexpectedPaths}", server.unexpectedPaths.isEmpty())
        assertTrue("fixture request failures: ${server.failures}", server.failures.isEmpty())
      }
    }
  }

  private suspend fun awaitReady(session: BrowseSession): BrowseSnapshot = withTimeout(15_000) {
    var snapshot = session.snapshot()
    while (snapshot.status != BrowseStatus.READY || snapshot.loadingMore || snapshot.items.any { it == null }) {
      check(snapshot.status != BrowseStatus.FAILED) { "Synthetic library failed: ${snapshot.error}" }
      snapshot = session.nextSnapshot(snapshot.revision)
    }
    snapshot
  }

  /** One-page synthetic library; no app account, persisted credential, or external server is used. */
  private fun browserContinuationServer(): TestMediaServer = TestMediaServer { exchange ->
    exchange.respondJson(when (val path = exchange.request.path) {
      "/Users/AuthenticateByName" -> authResponseJson()
      "/System/Info/Public" -> publicInfoJson()
      "/UserViews" -> pageJson(JSONArray((0..1).map { i ->
        JSONObject().put("Id", (0x20 + i).toString(16).padStart(32, '0')).put("Name", "Library $i")
          .put("Type", "CollectionFolder").put("CollectionType", "movies")
      }), 2).toString()
      "/Items/Latest" -> "[]"
      "/UserItems/Resume", "/Shows/NextUp" -> pageJson().toString()
      "/Items" -> {
        val filtered = exchange.request.queryParam("isfavorite") == "true"
        val count = if (filtered) 12 else 24
        val items = JSONArray().apply {
          repeat(count) { i -> put(mediaItemJson(i.toString(16).padStart(32, '0'), "Movie $i", "Movie", favorite = filtered)) }
        }
        pageJson(items, count).toString()
      }
      else -> { unexpectedPaths += path; "{}" }
    })
  }
}
