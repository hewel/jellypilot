package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

internal data class TabletDetailActions(
  val back: () -> Unit,
  val selectSeason: (String) -> Unit,
  val loadMore: () -> Unit,
  val preview: suspend (String) -> MediaUi?,
  val play: (String, Boolean) -> Unit,
  val favorite: (String, Boolean) -> Unit,
  val watchlist: (String, Boolean) -> Unit,
  val watched: (String, Boolean) -> Unit,
  val loadTracks: (String) -> Unit,
  val audio: (Int?) -> Unit,
  val subtitle: (Int?) -> Unit,
  val detail: (String) -> Unit,
  val remotePlay: (MediaUi) -> Unit = {},
  val playTranscode: (String, Boolean) -> Unit = { id, fromBeginning -> play(id, fromBeginning) },
)

@Composable
internal fun DetailScreen(state: AppUiState, model: AppViewModel, tablet: Boolean) {
  val actions = remember(model) {
    TabletDetailActions(model::back, model::selectSeason, model::loadMoreEpisodes, model::loadDetailEpisodePreview,
      { id, fromBeginning -> model.playItem(id, fromBeginning, transcode = false) },
      model::setFavorite, model::setWatchlist, model::setPlayed,
      { model.loadDetailTracks(it) }, model::selectDetailAudio, model::selectDetailSubtitle, model::showDetail, model::playOnAnotherDevice,
      { id, fromBeginning -> model.playItem(id, fromBeginning, transcode = true) })
  }
  AdaptiveDetailContent(state, tablet, actions) { phoneState, selectionResolved ->
    PhoneDetailScreen(phoneState, model, actions, selectionResolved)
  }
}

/** Selection and all three scroll anchors outlive changes between one, two, and compact panes. */
@Composable
internal fun AdaptiveDetailContent(state: AppUiState, tablet: Boolean, actions: TabletDetailActions, phone: @Composable (AppUiState, Boolean) -> Unit) {
  val backPreview = LocalBackPreview.current
  val detail = state.detail ?: return
  val initialSeason by rememberSaveable(detail.id) { mutableStateOf(state.selectedSeasonId) }
  var adaptiveSelection by rememberSaveable(detail.id) { mutableStateOf(tablet) }
  var selectedId by rememberSaveable(detail.id, state.selectedSeasonId) { mutableStateOf<String?>(null) }
  val portraitScroll = rememberLazyListState()
  val previewScroll = rememberLazyListState()
  val episodeScroll = rememberLazyListState()
  var previousTwoPanes by remember { mutableStateOf<Boolean?>(null) }
  val initialTarget = if (initialSeason == state.selectedSeasonId) detail.playTargetId?.takeUnless { it == detail.id }
    ?: state.detailItems.firstOrNull()?.id ?: detail.playTargetId else state.detailItems.firstOrNull()?.id
  val targetId = selectedId ?: initialTarget
  val candidate = state.detailItems.firstOrNull { it.id == targetId }
  var preview by remember(detail.id, targetId) { mutableStateOf<MediaUi?>(null) }
  var previewBusy by remember(detail.id, targetId) { mutableStateOf(false) }
  var previewFailed by remember(detail.id, targetId) { mutableStateOf(false) }
  var retry by remember(detail.id, targetId) { mutableIntStateOf(0) }
  var audioSheet by rememberSaveable(detail.id, targetId) { mutableStateOf<Boolean?>(null) }
  LaunchedEffect(tablet, detail.id, state.selectedSeasonId, initialTarget, backPreview) {
    if (backPreview) return@LaunchedEffect
    if (tablet) {
      adaptiveSelection = true
      if (selectedId == null) selectedId = targetId
    }
  }
  LaunchedEffect(detail.id, targetId, selectedId, retry, backPreview) {
    if (backPreview) return@LaunchedEffect
    if (selectedId != null && targetId != null && targetId != detail.id) {
      previewBusy = true
      previewFailed = false
      try {
        val loaded = actions.preview(targetId)
        currentCoroutineContext().ensureActive()
        preview = loaded
        previewFailed = preview == null
      } catch (cancelled: CancellationException) { throw cancelled }
      catch (_: Exception) { previewFailed = true }
      finally { previewBusy = false }
    }
  }
  // The loaded metadata must not roll back newer favorite/watched/list mutations from the page.
  val retainedPreview = state.detailPreview?.takeIf { it.ownerId == detail.id && it.seasonId == state.selectedSeasonId && it.item.id == targetId }?.item
  val currentFlags = state.detailItems.firstOrNull { it.id == targetId } ?: detail.takeIf { it.id == targetId } ?: retainedPreview
  val selected = ((retainedPreview ?: preview)?.let { loaded -> currentFlags?.let { loaded.copy(favorite = it.favorite, played = it.played, inWatchlist = it.inWatchlist, updating = it.updating) } ?: loaded }
    ?: candidate ?: detail).let {
      it.copy(playable = it.playable && targetId != null && it.id == targetId && !previewBusy && !previewFailed)
    }
  val tracks = state.detailTracks?.takeIf { it.targetId == targetId }
  val selectionResolved = targetId != null && selected.id == targetId
  if (!tablet) {
    val originalPhone = !adaptiveSelection && selectedId == null
    phone(if (originalPhone) state else state.copy(detail = selected.copy(seasons = detail.seasons, related = detail.related), detailItems = state.detailItems), originalPhone || selectionResolved)
    audioSheet?.takeUnless { backPreview }?.let { audio ->
      DetailTrackSheet(audio, tracks, { audioSheet = null }, { targetId?.let(actions.loadTracks) }, if (audio) actions.audio else actions.subtitle)
    }
    return
  }
  val openTracks: (Boolean) -> Unit = { audio ->
    audioSheet = audio
    targetId?.let(actions.loadTracks)
  }
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val twoPanes = detail.itemType == "Series" && tabletDetailHasTwoPanes(maxWidth.value, LocalDensity.current.fontScale)
    LaunchedEffect(twoPanes, backPreview) {
      if (backPreview) return@LaunchedEffect
      if (previousTwoPanes != null && previousTwoPanes != twoPanes) {
        val index = state.detailItems.indexOfFirst { it.id == targetId }
        val scroll = if (twoPanes) episodeScroll else portraitScroll
        if (index >= 0 && scroll.layoutInfo.visibleItemsInfo.none { it.key == "episode-$targetId" }) {
          scroll.scrollToItem(index + if (twoPanes) 1 else 2)
        }
      }
      previousTwoPanes = twoPanes
    }
    val enabled = !backPreview && !state.signOutCleanupPending
    val palette = if (MaterialTheme.colorScheme.background.luminance() > 0.5f) rememberHeroPalette(selected) else null
    val atmosphere = palette?.animatedColors(state.preferences.reducedMotion)
    val previewContent: LazyListScope.() -> Unit = {
      item(key = "preview") {
        DetailIntro(state, selected, selected, actions, enabled && selectionResolved, tracks, openTracks,
          selected.quality, palette, atmosphere, showStatus = true, wide = true, busy = previewBusy,
          retry = if (previewFailed) ({ retry++ }) else null)
      }
      if (!twoPanes) tabletEpisodes(state, targetId, { selectedId = it }, actions)
      detailShelves(selected.cast.ifEmpty { detail.cast }, detail.related.ifEmpty { selected.related },
        enabled, actions.detail, gutter = 24.dp)
    }
    val bottom = PaddingValues(bottom = 32.dp)
    if (twoPanes) Row(Modifier.fillMaxSize().testTag("tablet-detail-two-panes")) {
      LazyColumn(state = episodeScroll, modifier = Modifier.weight(0.42f).statusBarsPadding().testTag("tablet-episodes-scroll"),
        contentPadding = bottom, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        tabletEpisodes(state, targetId, { selectedId = it }, actions)
      }
      LazyColumn(state = previewScroll, modifier = Modifier.weight(0.58f).testTag("tablet-preview-scroll"),
        contentPadding = bottom, content = previewContent)
    } else Box(Modifier.fillMaxSize().testTag("tablet-detail-one-pane")) {
      LazyColumn(state = portraitScroll, modifier = Modifier.fillMaxSize().testTag("tablet-detail-scroll"),
        contentPadding = bottom, verticalArrangement = Arrangement.spacedBy(8.dp), content = previewContent)
    }
  }
  audioSheet?.takeUnless { backPreview }?.let { audio ->
    DetailTrackSheet(audio, tracks, { audioSheet = null }, { targetId?.let(actions.loadTracks) }, if (audio) actions.audio else actions.subtitle)
  }
}

private fun LazyListScope.tabletEpisodes(state: AppUiState, selectedId: String?, select: (String) -> Unit, actions: TabletDetailActions) {
  if (state.detail?.itemType != "Series") return
  item(key = "episodes-header") {
    Column(Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, top = 12.dp),
      verticalArrangement = Arrangement.spacedBy(8.dp)) {
      Text(state.detail.title, style = MaterialTheme.typography.sectionHeading)
      if (state.detail.seasons.isNotEmpty()) {
        SeasonPicker(state.detail.seasons, state.selectedSeasonId, !state.signOutCleanupPending && !LocalBackPreview.current,
          actions.selectSeason, Modifier.fillMaxWidth())
      }
    }
  }
  if (state.detailItems.isEmpty()) item(key = "episodes-empty") {
    if (state.busy) Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
    else Text(stringResource(R.string.season_empty), Modifier.padding(horizontal = 24.dp, vertical = 16.dp), color = LocalPilotColors.current.metadata)
  }
  items(state.detailItems, key = { "episode-${it.id}" }) { item ->
    TabletEpisodeRow(item, selectedId == item.id, { select(item.id) }, { actions.play(item.id, item.played) })
  }
  if (state.episodesHaveMore) item(key = "episodes-more") {
    TextButton(onClick = actions.loadMore, enabled = !state.busy, modifier = Modifier.fillMaxWidth()) { Text(stringResource(R.string.load_more)) }
  }
}

@Composable
internal fun TabletEpisodeRow(item: MediaUi, selected: Boolean, select: () -> Unit, play: () -> Unit) {
  val enlarged = LocalDensity.current.fontScale > 1.3f
  val dark = MaterialTheme.colorScheme.background.luminance() <= 0.5f
  val fill = if (dark) PilotPlayerTokens.phonePanelSelected else LocalPilotColors.current.trackSelection
  Surface(Modifier.padding(horizontal = 24.dp), color = if (selected) fill else Color.Transparent, shape = RoundedCornerShape(12.dp)) {
    Row(Modifier.fillMaxWidth().selectable(selected, role = Role.RadioButton, onClick = select).heightIn(min = 88.dp).padding(horizontal = 10.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
      Box(Modifier.width(if (enlarged) 88.dp else 120.dp)) {
        Artwork(item.backdrop ?: item.artwork, null, Modifier.fillMaxWidth().aspectRatio(16f / 9f))
        if (item.progress > 0f) LinearProgressIndicator(progress = { item.progress }, modifier = Modifier.fillMaxWidth().height(3.dp).align(Alignment.BottomCenter), drawStopIndicator = {})
        if (item.played) PilotIcon(R.drawable.ic_circle_check, stringResource(R.string.watched),
          Modifier.align(Alignment.TopEnd).padding(4.dp).size(18.dp), tint = MaterialTheme.colorScheme.tertiary)
      }
      Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(listOfNotNull(item.episodeCode, item.title).joinToString(" "), style = MaterialTheme.typography.titleMedium, maxLines = if (enlarged) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis)
        Text(listOfNotNull(item.runtimeMinutes?.let { stringResource(R.string.runtime_minutes, it) },
          if (item.progress > 0f && !item.played) mediaCaption(item.copy(episodeCode = null)) else stringResource(if (item.played) R.string.watch_status_watched else R.string.watch_status_unwatched)).joinToString(" · "),
          style = MaterialTheme.typography.bodySmall, color = if (selected) MaterialTheme.colorScheme.secondary else LocalPilotColors.current.metadata)
      }
      FilledIconButton(onClick = play, enabled = item.playable && !item.updating, modifier = Modifier.size(48.dp),
        shape = MaterialTheme.shapes.medium, colors = IconButtonDefaults.filledIconButtonColors(
          containerColor = if (selected) LocalPilotColors.current.action else MaterialTheme.colorScheme.surfaceContainerHigh,
          contentColor = if (selected) Color.White else MaterialTheme.colorScheme.onSurface)) {
        PilotIcon(R.drawable.ic_player_play, playbackLabel(item))
      }
    }
  }
}
