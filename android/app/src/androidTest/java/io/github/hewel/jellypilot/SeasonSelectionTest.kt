package io.github.hewel.jellypilot

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.IOException
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Real ViewModel -> UniFFI -> HTTP ordering, without the application's saved account. */
@RunWith(AndroidJUnit4::class)
class SeasonSelectionTest {
  @Test fun cancelledTracksCanReloadAndRestoredOffPageEpisodeMustBelongToTheCurrentSeason() =
    fixture("detail-track-retry", "Detail track retry fixture", holdFirstTracks = true) { model, server ->
      withContext(Dispatchers.Main.immediate) { model.showDetail(SERIES) }
      withTimeout(15_000) { model.state.first { !it.busy && it.detail?.id == SERIES && it.detailItems.isNotEmpty() } }
      withContext(Dispatchers.Main.immediate) { model.loadDetailTracks(EPISODE_A1) }
      server.tracks.awaitRequest("Timed out waiting for the original track request")
      withContext(Dispatchers.Main.immediate) { model.selectSeason(SEASON_B) }
      server.newSeason.awaitRequest("Timed out waiting for season B while tracks are pending")
      server.tracks.releaseAndAwaitFinished()
      server.newSeason.releaseAndAwaitFinished()
      withTimeout(15_000) { model.state.first { !it.busy && it.selectedSeasonId == SEASON_B && it.detailItems.isNotEmpty() } }
      withContext(Dispatchers.Main.immediate) { model.selectSeason(SEASON_A) }
      withTimeout(15_000) { model.state.first { !it.busy && it.selectedSeasonId == SEASON_A && it.detailItems.isNotEmpty() } }
      withContext(Dispatchers.Main.immediate) { model.loadDetailTracks(EPISODE_A1) }
      withTimeout(15_000) { model.state.first { it.detailTracks?.let { tracks -> !tracks.busy && tracks.audio.any { it.index == 41 } } == true } }
      assertEquals(2, server.trackRequests.get())

      val offPage = withContext(Dispatchers.Main.immediate) { model.loadDetailEpisodePreview(EPISODE_A70) }
      assertEquals(EPISODE_A70, offPage?.id)
      assertEquals(EPISODE_A70, model.state.value.detailPreview?.item?.id)
      withContext(Dispatchers.Main.immediate) { model.loadDetailTracks(EPISODE_A70) }
      withTimeout(15_000) { model.state.first { it.detailTracks?.let { tracks -> tracks.targetId == EPISODE_A70 && !tracks.busy && tracks.audio.isNotEmpty() } == true } }
      assertEquals(3, server.trackRequests.get())
      assertNull(withContext(Dispatchers.Main.immediate) { model.loadDetailEpisodePreview(EPISODE_B1) })
      assertNull(withContext(Dispatchers.Main.immediate) { model.loadDetailEpisodePreview(OTHER_SERIES_EPISODE) })
      assertEquals(EPISODE_A70, model.state.value.detailPreview?.item?.id)
      withContext(Dispatchers.Main.immediate) { model.loadDetailTracks(EPISODE_A1) }
      server.relatedTracks.awaitRequest("Timed out waiting for tracks before navigating to a related detail")
      withContext(Dispatchers.Main.immediate) { model.showDetail(EPISODE_B1) }
      withTimeout(15_000) { model.state.first { !it.busy && it.detail?.id == EPISODE_B1 } }
      server.relatedTracks.releaseAndAwaitFinished()
      withContext(Dispatchers.Main.immediate) {
        model.back()
        assertEquals(SERIES, model.state.value.detail?.id)
        assertFalse(model.state.value.detailTracks?.busy == true)
        model.loadDetailTracks(EPISODE_A1)
      }
      withTimeout(15_000) { model.state.first { it.detailTracks?.let { tracks -> tracks.targetId == EPISODE_A1 && !tracks.busy && tracks.audio.any { it.index == 41 } } == true } }
      assertEquals(5, server.trackRequests.get())
    }

  @Test fun switchingSeasonReplacesPendingPageAndLeavingDetailRejectsLateEpisodes() =
    fixture("season-selection", "Season selection fixture", holdFirstTracks = false) { model, server ->
      val instrumentation = InstrumentationRegistry.getInstrumentation()
      withContext(Dispatchers.Main.immediate) { model.showDetail(SERIES) }
      val initial = withTimeout(15_000) { model.state.first { !it.busy && it.detail?.id == SERIES && it.detailItems.isNotEmpty() } }
      assertEquals(SEASON_A, initial.selectedSeasonId)
      assertEquals(listOf("A1"), initial.detailItems.map { it.title })
      assertTrue(initial.episodesHaveMore)

      withContext(Dispatchers.Main.immediate) { model.loadMoreEpisodes() }
      server.olderPage.awaitRequest("Timed out waiting for the original season's second page")
      withContext(Dispatchers.Main.immediate) {
        assertTrue(model.state.value.busy)
        model.loadMoreEpisodes() // Repeated pagination must not replace its own request.
        model.selectSeason(SEASON_B)
        model.selectSeason(SEASON_B) // Repeated selection must not replace its own first page.
        model.loadMoreEpisodes() // Nor may pagination race the new first page.
      }
      server.newSeason.awaitRequest("Timed out waiting for the replacement season's first page while the old page is pending")
      server.olderPage.releaseAndAwaitFinished()
      withContext(Dispatchers.Main.immediate) {
        val loading = model.state.value
        assertEquals(SEASON_B, loading.selectedSeasonId)
        assertTrue(loading.detailItems.isEmpty())
        assertTrue(loading.busy)
      }
      server.newSeason.releaseAndAwaitFinished()
      val replacement = withTimeout(15_000) { model.state.first { !it.busy && it.selectedSeasonId == SEASON_B && it.detailItems.isNotEmpty() } }
      assertEquals(listOf("B1"), replacement.detailItems.map { it.title })
      assertTrue(replacement.episodesHaveMore)
      assertNull(replacement.error)

      withContext(Dispatchers.Main.immediate) { model.loadMoreEpisodes() }
      server.leavingPage.awaitRequest("Timed out waiting for the new season's second page")
      withContext(Dispatchers.Main.immediate) { model.loadMoreEpisodes(); model.back() }
      server.leavingPage.releaseAndAwaitFinished()
      instrumentation.waitForIdleSync()
      val left = model.state.value
      assertNull(left.detail)
      assertTrue(left.detailItems.isEmpty())
      assertFalse(left.busy)
      assertNull(left.error)
      assertEquals(listOf(SEASON_A to 0, SEASON_A to 1, SEASON_B to 0, SEASON_B to 1), server.episodeRequests.toList())
    }

  private fun fixture(prefix: String, deviceName: String, holdFirstTracks: Boolean, test: suspend (AppViewModel, SeasonSelectionServer) -> Unit) = runBlocking {
    withIsolatedSdk(prefix, deviceName) { app, sdk, store ->
      SeasonSelectionServer(holdFirstTracks).use { server ->
        sdk.loginAndActivate(server.baseUrl, "fixture-user", "fixture-password")
        val model = withContext(Dispatchers.Main.immediate) { AppViewModel(app, sdk).also { store.put(prefix, it) } }
        withTimeout(15_000) { model.state.first { !it.busy && it.items.any { item -> item.id == SERIES } } }
        test(model, server)
        assertTrue("unexpected fixture endpoints: ${server.unexpectedPaths}", server.unexpectedPaths.isEmpty())
        assertTrue("fixture failures: ${server.failures}", server.failures.isEmpty())
      }
    }
  }
}

private class SeasonSelectionServer(private val holdFirstTracks: Boolean = false) : AutoCloseable {
  val olderPage = ResponseGate()
  val newSeason = ResponseGate()
  val leavingPage = ResponseGate()
  val tracks = ResponseGate()
  val relatedTracks = ResponseGate()
  val trackRequests = AtomicInteger()
  val episodeRequests = ConcurrentLinkedQueue<Pair<String, Int>>()

  private val server = TestMediaServer { exchange ->
    val req = exchange.request
    val path = req.path
    when {
      path in listOf(EPISODE_A1, EPISODE_A70, EPISODE_B1, OTHER_SERIES_EPISODE).map { "/Items/$it" } -> {
        val id = path.substringAfterLast('/')
        val requestNumber = if (req.rawQuery.contains("fields=MediaStreams")) trackRequests.incrementAndGet() else 0
        val gate = if (!holdFirstTracks) null else when (requestNumber) { 1 -> tracks; 4 -> relatedTracks; else -> null }
        try {
          gate?.hold()
          val code = when (id) { EPISODE_A70 -> 0x145; EPISODE_B1 -> 0x200; OTHER_SERIES_EPISODE -> 0x146; else -> 0x100 }
          val item = media(code, "Episode detail", "Episode")
            .put("SeriesId", if (id == OTHER_SERIES_EPISODE) "00000000000000000000000000000099" else SERIES)
            .put("OriginalLanguage", "en").put("ParentIndexNumber", if (id == EPISODE_B1) 2 else 1)
            .put("IndexNumber", if (id == EPISODE_A70) 70 else 1)
            .put("MediaStreams", JSONArray().put(JSONObject().put("Type", "Audio").put("Index", 41).put("Codec", "aac").put("Language", "en")))
          try { exchange.respondJson(item) }
          catch (error: IOException) { if (gate == null) throw error }
        } finally { gate?.complete() }
      }
      path == "/Shows/$SERIES/Episodes" -> {
        val season = requireNotNull(req.queryParam("seasonId"))
        val start = requireNotNull(req.queryParam("startIndex")).toInt()
        episodeRequests += season to start
        val gate = when (season to start) {
          SEASON_A to 0 -> null; SEASON_A to 1 -> olderPage; SEASON_B to 0 -> newSeason; SEASON_B to 1 -> leavingPage
          else -> error("unexpected episode page $season/$start")
        }
        try {
          gate?.hold()
          val episode = media((if (season == SEASON_A) 0x100 else 0x200) + start, "${if (season == SEASON_A) "A" else "B"}${start + 1}", "Episode")
            .put("SeriesId", SERIES).put("SeriesName", "Fixture show").put("SeasonId", season)
            .put("ParentIndexNumber", if (season == SEASON_A) 1 else 2).put("IndexNumber", start + 1)
          try { exchange.respondJson(pageJson(JSONArray().put(episode), 2, start)) }
          catch (error: IOException) { if (gate !== olderPage && gate !== leavingPage) throw error }
        } finally { gate?.complete() }
      }
      else -> exchange.respondJson(when (path) {
        "/Users/AuthenticateByName" -> authResponseJson()
        "/System/Info/Public" -> publicInfoJson()
        "/UserViews" -> pageJson(JSONArray().put(media(0x20, "Fixture TV", "CollectionFolder").put("CollectionType", "tvshows")), 1).toString()
        "/Items/Latest" -> JSONArray().put(show()).toString()
        "/UserItems/Resume", "/Shows/NextUp", "/Items/$SERIES/Similar", "/Items/$EPISODE_B1/Similar" -> pageJson().toString()
        "/Items/$SERIES" -> show().toString()
        "/Shows/$SERIES/Seasons" -> pageJson(JSONArray()
          .put(media(0xa0, "Season A", "Season").put("IndexNumber", 1))
          .put(media(0xb0, "Season B", "Season").put("IndexNumber", 2)), 2).toString()
        else -> { unexpectedPaths += path; "{}" }
      })
    }
  }.apply { listOf(olderPage, newSeason, leavingPage, tracks, relatedTracks).forEach(::trackGate) }

  val baseUrl: String get() = server.baseUrl
  val unexpectedPaths get() = server.unexpectedPaths
  val failures get() = server.failures
  private fun show() = media(0x10, "Fixture show", "Series").put("OriginalLanguage", "en")
  private fun media(id: Int, name: String, type: String) = mediaItemJson(id.toString(16).padStart(32, '0'), name, type)
  override fun close() = server.close()
}

private const val SERIES = "00000000000000000000000000000010"
private const val SEASON_A = "000000000000000000000000000000a0"
private const val SEASON_B = "000000000000000000000000000000b0"
private const val EPISODE_A1 = "00000000000000000000000000000100"
private const val EPISODE_A70 = "00000000000000000000000000000145"
private const val EPISODE_B1 = "00000000000000000000000000000200"
private const val OTHER_SERIES_EPISODE = "00000000000000000000000000000146"
