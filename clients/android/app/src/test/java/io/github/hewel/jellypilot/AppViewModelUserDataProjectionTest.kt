package io.github.hewel.jellypilot

import androidx.lifecycle.ViewModelStore
import androidx.test.core.app.ApplicationProvider
import io.github.hewel.jellypilot.ffi.*
import io.github.hewel.jellypilot.ui.AppUiState
import io.github.hewel.jellypilot.ui.Destination
import io.github.hewel.jellypilot.ui.PersonalListKind
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper

/** Deterministic interleaving checks for confirmed user-data projection across suspended reads. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = JellyPilotApplication::class)
class AppViewModelUserDataProjectionTest {

  private class Gate {
    val entered = CompletableDeferred<Unit>()
    val release = CompletableDeferred<Unit>()
    suspend fun await() {
      entered.complete(Unit)
      release.await()
    }
  }

  private class FakeToken(private val scope: ProfileScopeRef) : OperationToken(NoHandle) {
    @Volatile private var cancelled = false
    override fun cancel() { cancelled = true }
    override fun isCancelled(): Boolean = cancelled
    override fun scopeRef(): ProfileScopeRef = scope
  }

  private class FakeSdk : JellypilotSdk(NoHandle) {
    val scope = ProfileScopeRef("profile-1", 1uL)
    val profile = ActiveProfile(
      key = "profile-1",
      provider = Provider.JELLYFIN,
      serverUrl = "https://media.example.invalid",
      serverName = "Fixture Server",
      userId = "user-1",
      userName = "Ada",
      capabilities = ProviderCapabilities(
        quickConnect = true,
        introSkipper = false,
        remoteControl = false,
        remoteControlAvailable = false,
        remoteControlWarning = null,
      ),
    )
    val library = VideoLibraryShortcut("lib-movies", "Movies", "movies", 10, null)

    val favorites = ConcurrentHashMap.newKeySet<String>()
    val played = ConcurrentHashMap.newKeySet<String>()
    val watchlist = ConcurrentHashMap.newKeySet<String>()

    var libraryLatestGate: Gate? = null
    var itemDetailGates = ConcurrentHashMap<String, Gate>()
    var updateUserDataGates = ConcurrentHashMap<String, Gate>()
    var failFavoriteFor: String? = null
    var favoritesPageGate = AtomicReference<Gate?>(null)
    var favoritesCatalog = listOf("movie-1", "series-1")
    var staleLatestPayload = false

    fun libraryItem(
      id: String,
      name: String = id,
      type: String = "Movie",
      seriesId: String? = null,
      favorite: Boolean = id in favorites,
      isPlayed: Boolean = id in played,
    ) = VideoLibraryItem(
      id = id,
      name = name,
      itemType = type,
      productionYear = 2025,
      premiereDate = null,
      communityRating = null,
      episodeCount = null,
      lastPlayedDate = null,
      runtimeSeconds = 3600.0,
      played = isPlayed,
      favorite = favorite,
      artworkImageId = null,
      backdropImageId = null,
      logoImageId = null,
      seriesPosterImageId = null,
      episodeThumbImageId = null,
      seriesThumbImageId = null,
      seriesBackdropImageId = null,
      seasonPosterImageId = null,
      seasonNumber = if (type == "Episode") 1 else null,
      episodeNumber = if (type == "Episode") 1 else null,
      indexNumberEnd = null,
      seriesId = seriesId,
      seriesName = if (seriesId != null) "Series 1" else null,
      endYear = null,
      seriesContinuing = false,
      unplayedItemCount = null,
      resumePositionSeconds = if (type == "Episode" || id == "movie-1") 120.0 else null,
      playedPercentage = null,
      overview = "Overview for $id",
    )

    override fun activeProfile(): ActiveProfile = profile
    override fun isScopeActive(scope: ProfileScopeRef): Boolean = scope == this.scope
    override fun contentMutationsBlocked(): Boolean = false
    override fun signOutCleanupPending(): Boolean = false
    override fun newOperationToken(): OperationToken = FakeToken(scope)
    override fun loginPrefill(): LoginPrefill = LoginPrefill("", "", Provider.JELLYFIN, true)
    override fun businessPreferences(): BusinessPreferences = BusinessPreferences(
      autoLogin = true,
      playbackTargetName = "Fixture",
      subtitleLanguages = emptyList(),
      preferOriginalAudio = true,
      rememberSeasonVolume = true,
      introMode = IntroSkipMode.MANUAL,
      autoPlayNext = true,
    )
    override suspend fun savedProfiles(): SavedProfilesSnapshot = SavedProfilesSnapshot(
      profiles = listOf(SavedProfile(profile.key, profile.provider, profile.serverUrl, profile.serverName, profile.userName, "Ada@Fixture")),
      lastActivatedKey = profile.key,
    )
    override suspend fun localPlaybackRecovery(token: OperationToken): LocalPlaybackRecovery? = null
    override suspend fun libraryShortcuts(token: OperationToken): List<VideoLibraryShortcut> = listOf(library)
    override suspend fun watchlistItems(token: OperationToken): List<WatchlistEntry> =
      watchlist.sorted().map { id -> WatchlistEntry(id, 1uL, id, "Movie", null, null, null) }

    override suspend fun watchlistAdd(token: OperationToken, item: VideoLibraryItem): Boolean = watchlist.add(item.id)
    override suspend fun watchlistRemove(token: OperationToken, itemId: String): Boolean = watchlist.remove(itemId)

    override suspend fun videoHome(token: OperationToken): VideoHome = VideoHome(
      continueWatching = listOf(libraryItem("movie-1", "Movie 1"), libraryItem("episode-1", "Episode 1", "Episode", seriesId = "series-1")),
      nextUp = listOf(libraryItem("movie-1", "Movie 1")),
    )

    override suspend fun libraryLatest(token: OperationToken, libraryId: String): List<VideoLibraryItem> {
      val snapshot = if (staleLatestPayload) {
        listOf(
          libraryItem("movie-1", "Movie 1", favorite = false, isPlayed = false),
          libraryItem("movie-2", "Movie 2", favorite = false, isPlayed = false),
        )
      } else {
        listOf(libraryItem("movie-1", "Movie 1"), libraryItem("movie-2", "Movie 2"))
      }
      val gate = libraryLatestGate
      if (gate != null) {
        libraryLatestGate = null
        gate.await()
      }
      return snapshot
    }

    override fun homeFeaturedItems(home: VideoHome, latestRows: List<List<VideoLibraryItem>>): List<VideoLibraryItem> =
      home.continueWatching

    override suspend fun videoItemsByIds(token: OperationToken, itemIds: List<String>): List<VideoLibraryItem> =
      itemIds.map { id ->
        if (staleLatestPayload && id == "series-1") libraryItem(id, "Series 1", "Series", favorite = false, isPlayed = false)
        else libraryItem(id, id, if (id == "series-1") "Series" else "Movie")
      }

    override suspend fun itemDetail(token: OperationToken, itemId: String): VideoItemDetail {
      itemDetailGates.remove(itemId)?.await()
      return VideoItemDetail(
        id = itemId,
        name = itemId,
        itemType = "Movie",
        overview = "Detail $itemId",
        originalLanguage = null,
        productionYear = 2025,
        runtimeSeconds = 3600.0,
        seriesId = null,
        seriesName = null,
        seasonNumber = null,
        episodeNumber = null,
        genres = emptyList(),
        played = itemId in played,
        favorite = itemId in favorites,
        playedPercentage = null,
        resumePositionSeconds = null,
        canResume = false,
        canPlay = true,
        artworkImageId = null,
        backdropImageId = null,
        logoImageId = null,
        seriesPosterImageId = null,
        mediaInfo = null,
        metadata = VideoDetailMetadata(null, null, emptyList(), emptyList()),
      )
    }

    override suspend fun similarVideo(token: OperationToken, itemId: String): List<VideoLibraryItem> = emptyList()

    override suspend fun favorites(token: OperationToken, startIndex: Int, limit: Int): FavoritesPage {
      if (startIndex > 0) {
        favoritesPageGate.getAndSet(null)?.await()
      }
      val activeFavorites = favoritesCatalog.filter { it in favorites }
      val slice = activeFavorites.drop(startIndex).take(limit).map { id -> libraryItem(id, id) }
      return FavoritesPage(
        startIndex = startIndex,
        limit = limit,
        totalRecordCount = activeFavorites.size,
        hasMore = startIndex + slice.size < activeFavorites.size,
        items = slice,
      )
    }

    override suspend fun updateUserData(token: OperationToken, itemId: String, action: VideoUserDataAction): VideoUserDataUpdate {
      updateUserDataGates.remove(itemId)?.await()
      if (action == VideoUserDataAction.FAVORITE && itemId == failFavoriteFor) error("Favorite write failed")
      when (action) {
        VideoUserDataAction.FAVORITE -> favorites.add(itemId)
        VideoUserDataAction.UNFAVORITE -> favorites.remove(itemId)
        VideoUserDataAction.MARK_PLAYED -> played.add(itemId)
        VideoUserDataAction.MARK_UNPLAYED -> played.remove(itemId)
      }
      return VideoUserDataUpdate(itemId = itemId, played = itemId in played, favorite = itemId in favorites)
    }
  }

  private fun withModel(sdk: FakeSdk = FakeSdk(), block: (AppViewModel, FakeSdk) -> Unit) {
    val app = ApplicationProvider.getApplicationContext<JellyPilotApplication>()
    val store = ViewModelStore()
    val model = AppViewModel(app, sdk).also { store.put("test", it) }
    try {
      settled(model, "initial home load") { it.activeName == "Ada" && it.homeRows.isNotEmpty() }
      block(model, sdk)
    } finally {
      store.clear()
      ShadowLooper.idleMainLooper()
      app.player.close()
    }
  }

  private fun drainUntil(description: String, condition: () -> Boolean) {
    val deadline = System.nanoTime() + 5_000_000_000L
    while (true) {
      ShadowLooper.idleMainLooper()
      if (condition()) return
      check(System.nanoTime() < deadline) { "Timed out waiting for: $description" }
      Thread.yield()
    }
  }

  private fun settled(model: AppViewModel, description: String, predicate: (AppUiState) -> Boolean): AppUiState {
    drainUntil(description) {
      val state = model.state.value
      !state.busy && predicate(state)
    }
    return model.state.value
  }

  @Test fun confirmedUserDataDuringSuspendedHomeRefreshSurvivesPublishDetailAndLists() = withModel { model, sdk ->
    sdk.staleLatestPayload = true
    val latestGate = Gate()
    val pendingPlayedGate = Gate()
    sdk.libraryLatestGate = latestGate
    sdk.updateUserDataGates["movie-2"] = pendingPlayedGate

    model.refresh()
    drainUntil("libraryLatest gate entered") { latestGate.entered.isCompleted }

    // While Home refresh is suspended after videoHome returned pre-write flags,
    // confirm Favorite + Watchlist writes and keep another write in flight.
    model.setFavorite("movie-1", true)
    model.setFavorite("series-1", true)
    model.setPlayed("movie-2", true)
    drainUntil("pendingPlayedGate entered") { pendingPlayedGate.entered.isCompleted }
    drainUntil("favorite writes settled") {
      val state = model.state.value
      val movie = state.items.firstOrNull { it.id == "movie-1" }
      val series = state.featured.firstOrNull { it.id == "series-1" }
      movie?.favorite == true && !movie.updating &&
        series?.favorite == true && !series.updating
    }
    model.setWatchlist("movie-1", true)
    drainUntil("watchlist write settled") {
      val movie = model.state.value.items.firstOrNull { it.id == "movie-1" }
      movie?.inWatchlist == true && !movie.updating
    }

    latestGate.release.complete(Unit)
    val home = settled(model, "home refresh after gate release") { state -> state.homeRows.any { it.id == sdk.library.id } }

    // Every Home surface (Continue Watching, Next Up, latest shelf, featured hero, flat items)
    // must keep the confirmed Favorite/Watchlist state and live pending flag.
    for (row in home.homeRows.filter { row -> row.items.any { it.id == "movie-1" } }) {
      val item = row.items.first { it.id == "movie-1" }
      assertTrue("row ${row.id} lost confirmed favorite", item.favorite)
      assertTrue("row ${row.id} lost confirmed watchlist", item.inWatchlist)
      assertFalse("row ${row.id} should not stay updating", item.updating)
    }
    val featuredMovie = home.featured.first { it.id == "movie-1" }
    assertTrue("featured movie lost confirmed favorite", featuredMovie.favorite)
    assertTrue("featured movie lost confirmed watchlist", featuredMovie.inWatchlist)
    val featuredSeries = home.featured.first { it.id == "series-1" }
    assertTrue("featured parent series lost confirmed favorite", featuredSeries.favorite)
    val featuredEpisode = requireNotNull(featuredSeries.playbackEpisode)
    assertEquals("Episode 1", featuredEpisode.title)
    assertEquals(120.0, featuredEpisode.resumeSeconds, 0.0)
    assertEquals(featuredSeries.playTargetId, featuredEpisode.id)
    val pendingMovie = home.items.first { it.id == "movie-2" }
    assertTrue("in-flight write pending state must survive Home publish", pendingMovie.updating)

    pendingPlayedGate.release.complete(Unit)
    val afterPending = settled(model, "pending played write completion") { state ->
      state.items.firstOrNull { it.id == "movie-2" }?.let { it.played && !it.updating } == true
    }
    assertTrue(afterPending.items.first { it.id == "movie-2" }.played)

    model.showDetail("movie-1")
    val detailState = settled(model, "detail load for movie-1") { it.detail?.id == "movie-1" }
    val detailItem = requireNotNull(detailState.detail)
    assertTrue("detail lost confirmed favorite", detailItem.favorite)
    assertTrue("detail lost confirmed watchlist", detailItem.inWatchlist)

    model.navigate(Destination.Lists)
    model.selectList(PersonalListKind.Favorites)
    val lists = settled(model, "favorites list load") {
      it.destination == Destination.Lists && it.selectedList == PersonalListKind.Favorites && it.listItems.size == 2
    }
    assertTrue(lists.listItems.first { it.id == "movie-1" }.favorite)
    assertTrue(lists.listItems.first { it.id == "series-1" }.favorite)
  }

  @Test fun confirmedWriteWhileLoadingNextDetailSurvivesBackNavigation() = withModel { model, sdk ->
    model.showDetail("movie-1")
    settled(model, "initial detail movie-1") { it.detail?.id == "movie-1" }

    val nextDetailGate = Gate()
    sdk.itemDetailGates["movie-2"] = nextDetailGate
    model.showDetail("movie-2")
    drainUntil("movie-2 detail gate entered") { nextDetailGate.entered.isCompleted }

    model.setFavorite("movie-1", true)
    drainUntil("movie-1 favorite settled") {
      val detail = model.state.value.detail
      detail?.id == "movie-1" && detail.favorite && !detail.updating
    }
    model.setPlayed("movie-1", true)
    drainUntil("movie-1 played settled") {
      val detail = model.state.value.detail
      detail?.id == "movie-1" && detail.played && !detail.updating
    }

    nextDetailGate.release.complete(Unit)
    settled(model, "movie-2 detail loaded") { it.detail?.id == "movie-2" }

    model.back()
    val restored = requireNotNull(model.state.value.detail)
    assertEquals("movie-1", restored.id)
    assertTrue("back stack restored stale favorite", restored.favorite)
    assertTrue("back stack restored stale played", restored.played)
    assertFalse("back stack restored stale updating", restored.updating)
  }

  @Test fun nextUpCannotStartOrSendAnUnrelatedEpisodeEvenWhenItIsTheOnlyCandidate() {
    val sdk = FakeSdk()
    val presentation = CatalogPresentation(sdk.scope, emptySet())
    val next = sdk.libraryItem("episode-1", type = "Episode", seriesId = "series-1")
    val show = VideoShowDetail(
      "series-1", "Series 1", null, null, emptyList(), false, null, false, true,
      null, null, null, next, emptyList(), VideoDetailMetadata(null, null, emptyList(), emptyList()),
    )
    val owned = presentation.show(show)
    assertEquals(next.id, AppUiState(detail = owned).remotePlayItem(owned)?.itemId)
    for (wrong in listOf(next.copy(seriesId = "series-2"), next.copy(seriesId = null), next.copy(itemType = "Movie"))) {
      val detail = presentation.show(show.copy(nextEpisode = wrong))
      assertFalse(detail.playable)
      assertEquals(null, detail.playTargetId)
      assertEquals(null, AppUiState(detail = detail).remotePlayItem(detail))
    }
  }

  @Test fun undoFollowsTheConfirmedCollectionAcrossTabsAndOnlyOffersUnrestoredItems() = withModel { model, sdk ->
    sdk.favorites.addAll(sdk.favoritesCatalog)
    model.navigate(Destination.Lists)
    model.selectList(PersonalListKind.Favorites)
    val loaded = settled(model, "favorites") { it.listItems.size == 2 }
    val first = loaded.listItems.first()
    val last = loaded.listItems.last()
    val gate = Gate()
    sdk.updateUserDataGates[first.id] = gate
    model.removeListItems(listOf(first.id, last.id))
    drainUntil("removal in progress") { gate.entered.isCompleted }
    model.selectList(PersonalListKind.Watchlist)
    gate.release.complete(Unit)
    val removed = settled(model, "confirmed removal") { !it.listBusy && it.listUndo != null }
    assertEquals(PersonalListKind.Favorites, removed.listUndo?.kind)
    assertEquals(2, removed.listUndo?.count)
    assertEquals(null, removed.listUndo?.itemTitle)

    sdk.failFavoriteFor = last.id
    model.undoListRemoval()
    val partial = settled(model, "partial Undo") { it.listUndo?.error != null && !it.listUndo.busy }
    assertEquals(setOf(first.id), sdk.favorites)
    assertEquals(1, partial.listUndo?.count)
    assertEquals(last.title, partial.listUndo?.itemTitle)
    assertTrue(partial.listItems.isEmpty())

    sdk.failFavoriteFor = null
    model.undoListRemoval()
    settled(model, "retry succeeded") { it.listUndo == null }
    model.selectList(PersonalListKind.Favorites)
    val restored = settled(model, "restored favorites") { it.listItems.size == 2 }
    assertEquals(listOf(first.id, last.id), restored.listItems.map { it.id })
    assertEquals(2, restored.favoriteCount)
  }

  @Test fun confirmedPlayedDuringPersonalListPaginationSurvivesPageMerge() = withModel { model, sdk ->
    val ids = (1..60).map { "fav-$it" }
    sdk.favoritesCatalog = ids
    sdk.favorites.addAll(ids)

    model.navigate(Destination.Lists)
    model.selectList(PersonalListKind.Favorites)
    settled(model, "first favorites page") { it.listItems.size == 50 && it.listHasMore }

    val page2Gate = Gate()
    sdk.favoritesPageGate.set(page2Gate)
    model.loadMoreList()
    drainUntil("page 2 gate entered") { page2Gate.entered.isCompleted }

    model.setPlayed("fav-1", true)
    drainUntil("fav-1 played settled") {
      model.state.value.listItems.firstOrNull { it.id == "fav-1" }?.let { it.played && !it.updating } == true
    }

    page2Gate.release.complete(Unit)
    val merged = settled(model, "merged favorites pages") { it.listItems.size == 60 }
    assertTrue("existing page lost confirmed played after pagination merge", merged.listItems.first { it.id == "fav-1" }.played)

    // Retained list must also hold the merged confirmed state across tab switches.
    model.selectList(PersonalListKind.Watchlist)
    model.selectList(PersonalListKind.Favorites)
    assertTrue("retained Favorites list lost confirmed played", model.state.value.listItems.first { it.id == "fav-1" }.played)
  }
}
