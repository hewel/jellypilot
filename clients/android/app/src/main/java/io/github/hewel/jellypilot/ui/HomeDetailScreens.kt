@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.hewel.jellypilot.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.remotePlayItem
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeParseException
import java.time.format.FormatStyle

@Composable
internal fun PhoneDetailScreen(state: AppUiState, model: AppViewModel, actions: TabletDetailActions, itemActionsEnabled: Boolean) {
  val detail = state.detail ?: return
  val targetId = detail.playTargetId
  val tracks = state.detailTracks?.takeIf { it.targetId == targetId }
  val next = detail.playbackEpisode?.let { episode -> state.detailItems.firstOrNull { it.id == episode.id } ?: episode }
  val playback = next ?: detail
  val series = detail.itemType == "Series"
  val movie = detail.itemType == "Movie"
  val preview = LocalBackPreview.current
  val actionsEnabled = itemActionsEnabled && !state.signOutCleanupPending && !preview
  val canAdjustTracks = detail.playable && targetId != null && actionsEnabled
  var audioSheet by rememberSaveable(detail.id, targetId) { mutableStateOf<Boolean?>(null) }
  val quality = rememberHeroQuality(detail, state.activeProfileKey, model, load = next != null && !preview)
  val showStatus = !series || detail.seasons.isEmpty()
  val showOverview = detail.overview.isNotBlank()
  val background = MaterialTheme.colorScheme.background
  val palette = if (background.luminance() > 0.5f) rememberHeroPalette(detail) else null
  val atmosphere = palette?.animatedColors(state.preferences.reducedMotion)

  LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 32.dp)) {
    item(key = "hero") {
      DetailIntro(state, detail, playback, actions, actionsEnabled, tracks, { audioSheet = it },
        quality, palette, atmosphere, showStatus, wide = false)
    }
    if (detail.seasons.isNotEmpty()) item(key = "seasons") {
      val wash = if (showStatus || showOverview) Modifier else Modifier.heroWash(atmosphere) {
        Brush.verticalGradient(0f to it.mist, 1f to background)
      }
      Row(wash.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        SeasonPicker(detail.seasons, state.selectedSeasonId, actionsEnabled, model::selectSeason, Modifier.weight(1f))
        if (series) DetailWatchMenu(detail, playback, actionsEnabled, model)
      }
    } else if (state.detailItems.isNotEmpty()) item(key = "episodes") {
      SectionHeading(stringResource(R.string.episodes))
    }
    items(state.detailItems, key = { "episode-${it.id}" }) { child ->
      EpisodeRow(child, model, current = child.id == targetId, enabled = actionsEnabled)
    }
    if (state.episodesHaveMore) item(key = "moreEpisodes") {
      if (state.busy && state.detailItems.isEmpty()) {
        Box(Modifier.fillMaxWidth().height(56.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp)) }
      } else TextButton(onClick = model::loadMoreEpisodes, enabled = actionsEnabled && !state.busy,
        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text(stringResource(R.string.load_more)) }
    }
    if (!movie && detail.genres.isNotEmpty()) item(key = "genres") {
      Text(detail.genres.joinToString(" · "), Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
    }
    detailShelves(detail.cast, detail.related, actionsEnabled, actions.detail)
  }
  audioSheet?.takeIf { canAdjustTracks }?.let { audio ->
    // A restored sheet can outlive a cancelled request. Re-open it against this exact target.
    LaunchedEffect(detail.id, targetId, audio) { model.loadDetailTracks(targetId) }
    DetailTrackSheet(audio, tracks, { audioSheet = null }, { model.loadDetailTracks(targetId) },
      if (audio) model::selectDetailAudio else model::selectDetailSubtitle)
  }
}

internal fun LazyListScope.detailShelves(
  castMembers: List<CastUi>, relatedItems: List<MediaUi>, enabled: Boolean, open: (String) -> Unit, gutter: Dp = 16.dp,
) {
  if (castMembers.isNotEmpty()) item(key = "cast") {
    Column(Modifier.padding(top = 12.dp).padding(horizontal = gutter - 16.dp)) {
      SectionHeading(stringResource(R.string.cast))
      LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        items(castMembers, key = { it.id }) { cast ->
          val enlarged = LocalDensity.current.fontScale > 1.3f
          Column(Modifier.width(if (enlarged) 144.dp else 104.dp),
            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Artwork(cast.artwork, null, Modifier.size(72.dp).clip(CircleShape), rounded = false)
            Text(cast.name, Modifier.fillMaxWidth(), minLines = 2, maxLines = if (enlarged) Int.MAX_VALUE else 2,
              overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelLarge, textAlign = TextAlign.Center)
            if (cast.role.isNotBlank()) Text(cast.role, Modifier.fillMaxWidth(), maxLines = if (enlarged) Int.MAX_VALUE else 2,
              overflow = TextOverflow.Ellipsis, color = LocalPilotColors.current.metadata,
              style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
          }
        }
      }
    }
  }
  if (relatedItems.isNotEmpty()) item(key = "related") {
    Column(Modifier.padding(top = 12.dp).padding(horizontal = gutter - 16.dp)) {
      SectionHeading(stringResource(R.string.related))
      LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        items(relatedItems, key = { it.id }) { related ->
          Poster(related, Modifier.width(112.dp), enabled = enabled) { open(related.id) }
        }
      }
    }
  }
}

@Composable
internal fun DetailIntro(
  state: AppUiState, detail: MediaUi, playback: MediaUi, actions: TabletDetailActions, enabled: Boolean,
  tracks: DetailTracksUi?, openTracks: (Boolean) -> Unit, quality: List<String>, palette: HeroPalette?,
  atmosphere: (() -> LightHeroAtmosphere)?, showStatus: Boolean, wide: Boolean,
  busy: Boolean = false, retry: (() -> Unit)? = null,
) {
  val movie = detail.itemType == "Movie"
  val gutter = if (wide) 24.dp else 16.dp
  val background = MaterialTheme.colorScheme.background
  val showOverview = detail.overview.isNotBlank()
  val minimumHeight = if (wide) 460.dp else if (movie) 414.dp else 404.dp
  Column {
    CinemaHero(detail, minimumHeight, if (movie) 14.dp else 18.dp, 6.dp, palette, atmosphere,
      horizontalPadding = gutter, contentMaxWidth = if (wide) 560.dp else Dp.Unspecified,
      artworkTag = if (wide) "tablet-static-preview" else null, toolbar = {
        CinemaIconButton(R.drawable.ic_chevron_left, stringResource(R.string.back), actions.back, circle = true)
        if (busy) CircularProgressIndicator(Modifier.size(24.dp), color = Color.White)
        if (state.remotePlayItem(detail) != null) {
          Surface(
            onClick = { actions.remotePlay(detail) }, enabled = enabled && !detail.updating && !playback.updating,
            modifier = Modifier.weight(1f, fill = false).heightIn(min = 48.dp), shape = CircleShape,
            color = Color.Black.copy(alpha = 0.62f), contentColor = Color.White,
          ) {
            Row(Modifier.padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
              horizontalArrangement = Arrangement.spacedBy(8.dp)) {
              PilotIcon(R.drawable.ic_device_tv)
              Text(stringResource(R.string.play_on_another_device), style = MaterialTheme.typography.labelLarge)
            }
          }
        }
      }) {
      CinemaTitle(detail, if (movie) 224.dp else 190.dp, if (movie) 66.dp else 61.dp, episodeCode = detail.episodeCode)
      val metadata = buildList {
        detail.metadata.takeIf { it.isNotBlank() }?.let(::add)
        if (detail.itemType == "Series") add(stringResource(R.string.media_series))
        detail.runtimeMinutes?.let { add(stringResource(R.string.runtime_minutes, it)) }
        detail.rating?.let { add(stringResource(R.string.detail_community_rating, it)) }
        detail.officialRating?.let(::add)
        addAll(quality)
      }.joinToString(" · ")
      if (metadata.isNotBlank()) Text(metadata, color = PilotPlayerTokens.secondary, style = MaterialTheme.typography.bodySmall)
      if (movie && detail.genres.isNotEmpty()) Text(detail.genres.joinToString(" · "), color = PilotPlayerTokens.secondary, style = MaterialTheme.typography.bodySmall)
      if (detail.playable && detail.playTargetId != null) Row(
        Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(12.dp),
      ) {
        CinemaTrackButton(R.drawable.ic_headphones, stringResource(if (wide) R.string.audio_tracks else R.string.detail_audio),
          detailTrackValue(tracks, true, detail.audioLabel),
          Modifier.weight(1f).fillMaxHeight(), enabled) { openTracks(true) }
        CinemaTrackButton(R.drawable.ic_subtitles, stringResource(R.string.subtitle_tracks), detailTrackValue(tracks, false, detail.subtitleLabel),
          Modifier.weight(1f).fillMaxHeight(), enabled) { openTracks(false) }
      }
      val context = if (playback !== detail) heroPlaybackCaption(playback, includeEpisodeTitle = true) else remainingTime(detail)
      context?.let { Text(it, color = Color.White, style = MaterialTheme.typography.bodyMedium) }
      CinemaPlayActions(detail, playback, enabled, actions.play, actions.favorite, actions.watchlist,
        progressEdge = false, compactLabel = !wide, playTranscode = actions.playTranscode)
    }
    if (showStatus) {
      DetailWatchStatus(detail, playback, enabled, actions, Modifier.heroWash(atmosphere) {
        Brush.verticalGradient(0f to it.mist, 1f to if (showOverview) it.parchment else background)
      }.padding(horizontal = gutter))
    }
    if (showOverview) {
      Synopsis(detail, Modifier.heroWash(atmosphere) {
        val start = if (showStatus) it.parchment else it.mist
        Brush.verticalGradient(0f to start, 0.46f to lerp(start, background, 0.55f), 1f to background)
      }.padding(horizontal = gutter))
    }
    if (retry != null) Row(Modifier.fillMaxWidth().padding(horizontal = gutter), verticalAlignment = Alignment.CenterVertically) {
      Text(stringResource(R.string.sdk_request_failed), Modifier.weight(1f), color = MaterialTheme.colorScheme.error)
      TextButton(onClick = retry) { Text(stringResource(R.string.retry)) }
    }
  }
}

@Composable
internal fun CinemaHero(
  item: MediaUi,
  minimumHeight: Dp,
  bottomPadding: Dp,
  gap: Dp,
  palette: HeroPalette?,
  atmosphere: (() -> LightHeroAtmosphere)?,
  bandHeight: Dp = 310.dp,
  horizontalPadding: Dp = 16.dp,
  contentMaxWidth: Dp = Dp.Unspecified,
  artworkTag: String? = null,
  openDetail: (() -> Unit)? = null,
  toolbar: @Composable RowScope.() -> Unit,
  content: @Composable ColumnScope.() -> Unit,
) {
  val blur = LocalBrowseBlurEnabled.current
  val band = if (atmosphere != null) {
    Modifier.lightHeroBand(atmosphere, bandHeight, blur)
  } else {
    val cinema = PilotPlayerTokens.back.copy(alpha = 1f)
    Modifier.drawWithCache {
      val fade = 112.dp.toPx()
      val scrim = Brush.verticalGradient(*smoothColorStops(cinema, 0f, 1f), startY = -fade, endY = size.height)
      onDrawBehind { drawRect(scrim, Offset(0f, -fade), Size(size.width, size.height + fade)) }
    }
  }
  Box(Modifier.fillMaxWidth()) {
    val artworkModifier = if (openDetail == null) Modifier else {
      val label = stringResource(R.string.detail_open, item.title)
      Modifier.clickable(role = Role.Button, onClick = openDetail).semantics { contentDescription = label }
    }
    val artwork = if (artworkTag == null) artworkModifier else artworkModifier.testTag(artworkTag)
    LandscapeArtwork(item, Modifier.matchParentSize().then(artwork), onCinema = true, palette = palette)
    val topScrim = remember { Brush.verticalGradient(*smoothColorStops(Color.Black, 0.58f, 0f, steps = 10)) }
    Box(Modifier.fillMaxWidth().height(144.dp).background(topScrim))
    Column(Modifier.fillMaxWidth().heightIn(min = minimumHeight), verticalArrangement = Arrangement.SpaceBetween) {
      Row(Modifier.zIndex(1f).fillMaxWidth().statusBarsPadding().padding(horizontal = horizontalPadding).padding(top = 8.dp),
        horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically, content = toolbar)
      Box(Modifier.fillMaxWidth().padding(top = 44.dp).then(band)
        .padding(start = horizontalPadding, end = horizontalPadding, bottom = bottomPadding)) {
        Column(Modifier.widthIn(max = contentMaxWidth).fillMaxWidth(),
          verticalArrangement = Arrangement.spacedBy(gap), content = content)
      }
    }
  }
}

@Composable
internal fun CinemaTitle(item: MediaUi, width: Dp, height: Dp, episodeCode: String? = null) {
  val style = MaterialTheme.typography.headlineLarge
  val title = episodeCode?.let { "$it · ${item.title}" } ?: item.title
  val logo = item.logo.takeIf { episodeCode == null }
  // At accessibility font sizes the media name is text, not a fixed-size raster wordmark.
  if (logo == null || LocalDensity.current.fontScale > 1.3f) {
    Text(title, color = Color.White, style = style, modifier = Modifier.semantics { heading() })
  } else {
    MediaLogo(logo, title, Modifier.fillMaxWidth().semantics { heading() }, width, height)
  }
}

@Composable
internal fun CinemaIconButton(
  icon: Int, label: String, onClick: () -> Unit, enabled: Boolean = true, circle: Boolean = false,
  tint: Color? = null, modifier: Modifier = Modifier,
) {
  val frosted = !circle && MaterialTheme.colorScheme.background.luminance() > 0.5f
  val ink = tint ?: if (frosted) MaterialTheme.colorScheme.onSurface else Color.White
  var focused by remember { mutableStateOf(false) }
  val focusScale by animateFloatAsState(if (focused) 1.07f else 1f, tween(130), label = "cinemaIconScale")
  val shape = if (circle) CircleShape else MaterialTheme.shapes.medium
  FilledIconButton(
    onClick,
    modifier
      .graphicsLayer {
        scaleX = focusScale
        scaleY = focusScale
      }
      .onFocusChanged { focused = it.isFocused }
      .then(if (focused) Modifier.border(2.5.dp, Color.White, shape) else Modifier)
      .size(48.dp),
    enabled = enabled,
    shape = shape,
    colors = IconButtonDefaults.filledIconButtonColors(
      containerColor = if (focused) Color.White.copy(alpha = 0.28f) else if (circle) Color.Black.copy(alpha = 0.6f) else Color.White.copy(alpha = if (frosted) 0.71f else 0.08f),
      contentColor = ink, disabledContainerColor = Color.White.copy(alpha = if (frosted) 0.42f else 0.04f),
      disabledContentColor = ink.copy(alpha = 0.45f),
    ),
  ) { PilotIcon(icon, label) }
}

@Composable
internal fun CinemaPlayActions(
  item: MediaUi, playback: MediaUi, enabled: Boolean, play: (String, Boolean) -> Unit,
  setFavorite: (String, Boolean) -> Unit, setWatchlist: (String, Boolean) -> Unit,
  progressEdge: Boolean, compactLabel: Boolean = true,
  playTranscode: ((String, Boolean) -> Unit)? = null,
) {
  var showPlaybackMode by remember { mutableStateOf(false) }
  val targetId = item.playTargetId ?: item.id
  Row(Modifier.fillMaxWidth().padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(8.dp)) {
    val playable = item.playable && playback.playable && enabled
    val updating = item.updating || playback.updating
    val action = remember(playback, playable, updating) {
      if (playback.playable == playable && playback.updating == updating) playback
      else playback.copy(playable = playable, updating = updating)
    }
    PlayAction(
      item = action,
      modifier = Modifier.weight(1f),
      progressEdge = progressEdge,
      compactLabel = compactLabel,
      onLongClick = if (playTranscode != null) ({ showPlaybackMode = true }) else null,
    ) {
      play(targetId, playback.played)
    }
    val available = item.collectionActionsAvailable
    val collectionEnabled = enabled && available && !item.updating
    val favorite = available && item.favorite
    val watchlist = available && item.inWatchlist
    CinemaIconButton(if (favorite) R.drawable.ic_heart_filled else R.drawable.ic_heart,
      stringResource(if (favorite) R.string.unfavorite else R.string.favorite),
      { setFavorite(item.actionItemId, !favorite) }, collectionEnabled,
      tint = if (favorite) LocalPilotColors.current.favorite else null)
    CinemaIconButton(if (watchlist) R.drawable.ic_bookmark_filled else R.drawable.ic_bookmark,
      stringResource(if (watchlist) R.string.remove_watchlist else R.string.add_watchlist),
      { setWatchlist(item.actionItemId, !watchlist) }, collectionEnabled)
  }
  if (showPlaybackMode && playTranscode != null) {
    PlaybackModeDialog(
      title = item.title,
      onDirectPlay = { play(targetId, playback.played) },
      onTranscode = { playTranscode(targetId, playback.played) },
      onDismiss = { showPlaybackMode = false },
    )
  }
}

@Composable
internal fun rememberHeroQuality(item: MediaUi, profile: String?, model: AppViewModel, load: Boolean): List<String> {
  val media = item.playbackEpisode ?: item
  val target = media.playTargetId?.takeIf { media.playable && (media.itemType == "Episode" || media.itemType == "Movie") }
  var fetched by remember(profile, target) { mutableStateOf<List<String>?>(null) }
  if (load && target != null && item.quality.isEmpty() && fetched == null) {
    LaunchedEffect(profile, target) { fetched = model.loadHeroQuality(target) }
  }
  return if (item.quality.isNotEmpty()) item.quality else fetched.orEmpty()
}

@Composable
internal fun heroPlaybackCaption(item: MediaUi, includeEpisodeTitle: Boolean): String? = listOfNotNull(
  item.episodeCode, item.title.takeIf { includeEpisodeTitle && it.isNotBlank() }, remainingTime(item),
).joinToString(" · ").takeIf { it.isNotEmpty() }

@Composable
private fun CinemaTrackButton(icon: Int, label: String, value: String, modifier: Modifier, enabled: Boolean, onClick: () -> Unit) {
  val ink = if (enabled) Color.White else Color.White.copy(alpha = 0.6f)
  var focused by remember { mutableStateOf(false) }
  Surface(
    onClick = onClick, enabled = enabled,
    modifier = modifier.onFocusChanged { focused = it.isFocused }.heightIn(min = 52.dp),
    shape = MaterialTheme.shapes.medium,
    color = Color.White.copy(alpha = if (focused) 0.22f else 0.08f),
    contentColor = ink,
    border = BorderStroke(if (focused) 2.5.dp else 1.dp, Color.White.copy(alpha = if (focused) 1f else 0.14f)),
  ) {
    Row(Modifier.padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      if (LocalDensity.current.fontScale <= 1.3f) PilotIcon(icon, modifier = Modifier.size(18.dp))
      Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(label, color = PilotPlayerTokens.secondary, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(value, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
      }
      PilotIcon(R.drawable.ic_chevron_down, modifier = Modifier.size(16.dp))
    }
  }
}

@Composable
private fun detailTrackValue(tracks: DetailTracksUi?, audio: Boolean, label: String?): String {
  if (tracks != null && !tracks.busy && tracks.error == null) {
    val selected = if (audio) tracks.selectedAudio else tracks.selectedSubtitle
    val options = if (audio) tracks.audio else tracks.subtitles
    if (!audio && selected == -1) return stringResource(R.string.subtitles_off)
    options.firstOrNull { it.index == selected }?.let { track ->
      return track.label.ifBlank { stringResource(R.string.player_track_number, track.index) }
    }
    if (options.isEmpty()) return stringResource(R.string.no_tracks)
  }
  return label?.takeIf { tracks == null && it.isNotBlank() } ?: stringResource(R.string.detail_track_preferences)
}

@Composable
private fun DetailWatchStatus(detail: MediaUi, playback: MediaUi, enabled: Boolean, actions: TabletDetailActions, modifier: Modifier) {
  Column(modifier.fillMaxWidth()) {
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(12.dp)) {
      Text(stringResource(if (detail.played) R.string.watch_status_watched else R.string.watch_status_unwatched),
        Modifier.weight(1f), color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
      TextButton(onClick = { actions.watched(detail.id, !detail.played) }, enabled = enabled && !detail.updating,
        modifier = Modifier.weight(1.5f, fill = false).heightIn(min = 48.dp)) {
        Text(stringResource(if (detail.played) R.string.mark_unplayed else R.string.mark_played))
      }
    }
    if (detail.playable && playback.resumeSeconds > 0 && !playback.played) TextButton(
      onClick = { actions.play(detail.playTargetId ?: detail.id, true) }, enabled = enabled && !detail.updating && !playback.updating,
      modifier = Modifier.heightIn(min = 48.dp), contentPadding = PaddingValues(horizontal = 0.dp),
    ) { Text(stringResource(R.string.play_from_start)) }
  }
}

@Composable
private fun DetailWatchMenu(detail: MediaUi, playback: MediaUi, enabled: Boolean, model: AppViewModel) {
  var expanded by remember { mutableStateOf(false) }
  Box {
    val status = stringResource(if (detail.played) R.string.watch_status_watched else R.string.watch_status_unwatched)
    TextButton(onClick = { expanded = true }, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp),
      contentPadding = PaddingValues(horizontal = 8.dp)) {
      Text(status, style = MaterialTheme.typography.labelMedium, color = LocalPilotColors.current.metadata)
      Spacer(Modifier.width(4.dp))
      PilotIcon(R.drawable.ic_chevron_down, modifier = Modifier.size(16.dp))
    }
    if (expanded && enabled) {
      val mark = stringResource(if (detail.played) R.string.mark_unplayed else R.string.mark_played)
      val toggle: () -> Unit = { expanded = false; model.setPlayed(detail.id, !detail.played) }
      val canRestart = detail.playable && playback.resumeSeconds > 0 && !playback.played
      val restart: () -> Unit = { expanded = false; model.playItem(detail.playTargetId ?: detail.id, true) }
      PhoneBrowseSheet(status, { expanded = false }) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
          PhoneSheetChoiceRow(mark, selected = null, enabled = !detail.updating, onClick = toggle)
          if (canRestart) PhoneSheetChoiceRow(stringResource(R.string.play_from_start), selected = null,
            enabled = !detail.updating && !playback.updating, onClick = restart)
        }
      }
    }
  }
}

@Composable
private fun Synopsis(item: MediaUi, modifier: Modifier) {
  var expanded by rememberSaveable(item.id) { mutableStateOf(false) }
  var overflow by remember(item.overview) { mutableStateOf(false) }
  Column(modifier.fillMaxWidth()) {
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
      Text(stringResource(R.string.overview), Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.sectionHeading)
      if (overflow || expanded) TextButton(onClick = { expanded = !expanded }, modifier = Modifier.heightIn(min = 48.dp),
        contentPadding = PaddingValues(start = 12.dp)) {
        Text(stringResource(if (expanded) R.string.collapse else R.string.expand), color = MaterialTheme.colorScheme.secondary)
      }
    }
    Text(item.overview, color = LocalPilotColors.current.body,
      style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp, lineHeight = 22.sp),
      maxLines = if (expanded) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis,
      onTextLayout = { if (!expanded) overflow = it.hasVisualOverflow })
  }
}

@Composable
internal fun SeasonPicker(seasons: List<SeasonUi>, selectedId: String?, enabled: Boolean, select: (String) -> Unit, modifier: Modifier) {
  val selected = seasons.firstOrNull { it.id == selectedId }
  var expanded by remember { mutableStateOf(false) }
  Box(modifier) {
    FilledTonalButton(onClick = { expanded = true }, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp),
      shape = MaterialTheme.shapes.medium, contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
      colors = ButtonDefaults.filledTonalButtonColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        contentColor = MaterialTheme.colorScheme.onSurface)) {
      Text(selected?.title ?: stringResource(R.string.detail_seasons), Modifier.weight(1f, fill = false))
      Spacer(Modifier.width(8.dp))
      PilotIcon(R.drawable.ic_chevron_down)
    }
    if (expanded && enabled) PhoneChoiceSheet(stringResource(R.string.detail_seasons), { expanded = false }) {
      items(seasons, key = { it.id }) { season ->
        PhoneSheetChoiceRow(season.title, season.id == selectedId) { expanded = false; select(season.id) }
      }
    }
  }
}

@Composable
internal fun EpisodeRow(
  item: MediaUi, model: AppViewModel, current: Boolean = false, enabled: Boolean = true, onNavigate: (() -> Unit)? = null,
) {
  BoxWithConstraints {
    val enlarged = LocalDensity.current.fontScale > 1.3f
    val narrow = maxWidth < 360.dp || enlarged
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(if (narrow) 8.dp else 12.dp)) {
      var rowFocused by remember { mutableStateOf(false) }
      Row(
        Modifier
          .weight(1f)
          .clip(MaterialTheme.shapes.medium)
          .onFocusChanged { rowFocused = it.isFocused }
          .background(if (rowFocused) Color.White.copy(alpha = 0.10f) else Color.Transparent)
          .then(if (rowFocused) Modifier.border(2.dp, Color.White, MaterialTheme.shapes.medium) else Modifier)
          .clickable(enabled = enabled, role = Role.Button) {
            onNavigate?.invoke()
            model.showDetail(item.id)
          }
          .padding(4.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(if (narrow) 8.dp else 12.dp),
      ) {
        LandscapeCardImage(item, if (narrow) 88.dp else 120.dp, if (narrow) 56.dp else 76.dp)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
          val title = item.episodeCode?.let { "$it ${item.title}" } ?: item.title
          Text(title, style = MaterialTheme.typography.titleSmall, maxLines = if (enlarged) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis)
          val metadata = listOfNotNull(
            item.runtimeMinutes?.let { stringResource(R.string.runtime_minutes, it) },
            if (item.played) stringResource(R.string.watched) else remainingTime(item) ?: episodeDate(item.premiereDate),
            item.metadata.takeIf { item.episodeCode == null && item.runtimeMinutes == null && it.isNotBlank() },
          ).joinToString(" · ")
          if (metadata.isNotBlank()) Text(metadata, style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
          if (!enlarged && item.overview.isNotBlank()) Text(item.overview, maxLines = if (narrow) 1 else 2,
            overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
        }
      }
      val currentState = if (current) {
        val label = stringResource(R.string.detail_current_episode)
        Modifier.semantics { stateDescription = label }
      } else Modifier
      FilledIconButton(
        onClick = { onNavigate?.invoke(); model.playItem(item.playTargetId ?: item.id, item.played) },
        enabled = enabled && item.playable && !item.updating,
        modifier = currentState.size(48.dp), shape = MaterialTheme.shapes.medium,
        colors = IconButtonDefaults.filledIconButtonColors(
          containerColor = if (current) LocalPilotColors.current.action else MaterialTheme.colorScheme.surfaceContainerHigh,
          contentColor = if (current) Color.White else MaterialTheme.colorScheme.onSurface,
        ),
      ) { PilotIcon(R.drawable.ic_player_play, playbackLabel(item)) }
    }
  }
}

@Composable
private fun episodeDate(premiereDate: String?): String? {
  if (premiereDate == null) return null
  val locale = LocalConfiguration.current.locales[0]
  return remember(premiereDate, locale) {
    try { LocalDate.parse(premiereDate.substringBefore('T')).format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale)) }
    catch (_: DateTimeParseException) { null }
  }
}
