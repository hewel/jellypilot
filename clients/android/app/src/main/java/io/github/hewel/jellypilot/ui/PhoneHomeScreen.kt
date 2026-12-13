@file:OptIn(
  androidx.compose.foundation.ExperimentalFoundationApi::class,
  androidx.compose.foundation.layout.ExperimentalLayoutApi::class,
)

package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.request.ImageRequest
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R
import kotlin.math.ceil

@Composable
internal fun HomeScreen(state: AppUiState, model: AppViewModel, scroll: LazyListState, tablet: Boolean = false) {
  if (tablet) {
    TabletHomeScreen(state, model, scroll)
    return
  }
  val preview = LocalBackPreview.current
  val enabled = !preview && !state.signOutCleanupPending
  val dockInset = LocalBottomNavInset.current
  val featured = state.featured
  val pager = rememberPagerState(pageCount = { featured.size })
  val background = MaterialTheme.colorScheme.background
  val dark = background.luminance() <= 0.5f
  val palettes = if (dark) emptyList() else featured.map { item ->
    key(item.playTargetId ?: item.id) { rememberHeroPalette(item) }
  }
  val atmosphere = if (palettes.isEmpty()) null else {
    palettes.getOrNull(pager.currentPage)?.animatedColors(state.preferences.reducedMotion)
  }
  val featuredTarget by remember(pager, featured) {
    derivedStateOf { featured.getOrNull(pager.settledPage)?.let { it.playTargetId ?: it.id } }
  }
  var openShelfId by rememberSaveable(state.activeProfileKey) { mutableStateOf<String?>(null) }
  LazyColumn(state = scroll, modifier = Modifier.fillMaxSize(),
    contentPadding = PaddingValues(bottom = if (dockInset > 0.dp) dockInset + 12.dp else 24.dp)) {
    if (featured.isNotEmpty()) item(key = "featured") {
      Box {
        HorizontalPager(pager, key = { featured[it].playTargetId ?: featured[it].id },
          verticalAlignment = if (dark) Alignment.CenterVertically else Alignment.Bottom) { page ->
          val item = featured[page]
          val playback = item.playbackEpisode ?: item
          val quality = rememberHeroQuality(item, state.activeProfileKey, model, load = !preview && pager.settledPage == page)
          CinemaHero(item, 440.dp, 20.dp, 9.dp, palettes.getOrNull(page), atmosphere, bandHeight = 284.dp,
            openDetail = if (enabled) ({ model.showDetail(item.actionItemId) }) else null,
            toolbar = { Spacer(Modifier.height(48.dp)) }) {
            CinemaTitle(item, 208.dp, 67.dp)
            if (quality.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp),
              itemVerticalAlignment = Alignment.CenterVertically) {
              quality.forEach { spec ->
                if (spec == "4K") Surface(shape = MaterialTheme.shapes.extraSmall, color = Color.Transparent, contentColor = Color.White,
                  border = BorderStroke(1.dp, Color.White.copy(alpha = 0.55f))) {
                  Text(spec, Modifier.padding(horizontal = 6.dp, vertical = 2.dp), style = MaterialTheme.typography.labelSmall)
                } else Text(spec, color = PilotPlayerTokens.secondary, style = MaterialTheme.typography.labelSmall)
              }
            }
            val caption = heroPlaybackCaption(playback, includeEpisodeTitle = item.playbackEpisode != null && playback.title != item.title)
              ?: item.metadata.takeIf { it.isNotBlank() }
            caption?.let { Text(it, color = Color.White, style = MaterialTheme.typography.bodyMedium) }
            CinemaPlayActions(item, playback, model, enabled, progressEdge = true)
            if (featured.size > 1) Row(Modifier.padding(top = 2.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
              val dot = if (dark) Color.White else MaterialTheme.colorScheme.onSurface
              repeat(featured.size) { index ->
                val selected = index == pager.currentPage
                Box(Modifier.size(width = if (selected) 16.dp else 6.dp, height = 6.dp)
                  .clip(CircleShape).background(dot.copy(alpha = if (selected) 1f else if (dark) 0.35f else 0.55f)))
              }
            }
          }
        }
        CinemaIconButton(R.drawable.ic_search, stringResource(R.string.search), { model.navigate(Destination.Search) },
          enabled, circle = true, modifier = Modifier.align(Alignment.TopEnd).statusBarsPadding()
            .padding(end = 16.dp, top = 8.dp))
      }
    } else item(key = "homeSearch") {
      Row(Modifier.fillMaxWidth().statusBarsPadding().padding(horizontal = 16.dp).padding(top = 8.dp),
        horizontalArrangement = Arrangement.End) {
        IconButton(onClick = { model.navigate(Destination.Search) }, enabled = enabled) {
          PilotIcon(R.drawable.ic_search, stringResource(R.string.search))
        }
      }
    }
    // Assign the wash when building the list, independent of lazy composition order.
    var first = true
    fun section(key: String, content: @Composable ColumnScope.() -> Unit) {
      val wash = first && atmosphere != null
      first = false
      item(key = key) {
        val modifier = if (!wash) Modifier.padding(top = 12.dp) else Modifier.fillMaxWidth().heroWash(atmosphere) {
          Brush.verticalGradient(
            0f to it.mist, 0.15f to lerp(it.mist, background, 0.28f), 0.37f to lerp(it.mist, background, 0.56f),
            0.73f to lerp(it.mist, background, 0.86f), 1f to background,
          )
        }.padding(top = 6.dp)
        Column(modifier, content = content)
      }
    }
    state.recovery?.let { recovery -> section("recovery") { RecoveryCard(recovery, model, enabled) } }
    if (featured.isEmpty() && state.homeRows.none { it.items.isNotEmpty() }) section("homeEmpty") {
      if (state.busy) Box(Modifier.fillMaxWidth().height(216.dp), contentAlignment = Alignment.Center) {
        CircularProgressIndicator()
      } else EmptyState(stringResource(R.string.no_results), action = if (enabled) stringResource(R.string.refresh) else null, onAction = model::refresh)
    }
    state.homeRows.forEach { row ->
      if (row.items.isNotEmpty()) section("row-${row.id}") {
        SectionHeading(row.title, if (enabled) stringResource(R.string.view_all) else null) {
          if (row.libraryId != null) model.openHomeLibrary(row.libraryId) else openShelfId = row.id
        }
        BoxWithConstraints {
          val cards = if (row.id == "continue") {
            val visibleCards = ceil((maxWidth - 16.dp) / (LandscapeCardWidth + 12.dp)).toInt()
            remember(row.items, featuredTarget, visibleCards) { continuationCards(row.items, featuredTarget, visibleCards) }
          } else row.items
          LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            items(cards, key = { it.id }) { media ->
              if (row.landscape) ContinueCard(media, model, enabled)
              else Poster(media, Modifier.width(112.dp), enabled = enabled) { model.showDetail(media.id) }
            }
          }
        }
      }
    }
    if (state.libraries.isNotEmpty()) section("libraries") {
      SectionHeading(stringResource(R.string.library))
      LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        items(state.libraries, key = { it.id }) { library ->
          FilledTonalButton(onClick = { model.openHomeLibrary(library.id) }, enabled = enabled,
            modifier = Modifier.heightIn(min = 48.dp), shape = MaterialTheme.shapes.medium) {
            PilotIcon(R.drawable.ic_folder)
            Spacer(Modifier.width(8.dp))
            Text(library.title)
          }
        }
      }
    }
  }
  if (enabled) state.homeRows.firstOrNull { it.id == openShelfId && it.landscape }?.let { row ->
    HomeShelfSheet(row, model) { openShelfId = null }
  }
}

private val LandscapeCardWidth = 170.dp

/** Prefer distinct cards in the first viewport, but keep every continuation in server order otherwise. */
internal fun continuationCards(items: List<MediaUi>, featuredTarget: String?, visibleCards: Int): List<MediaUi> {
  if (featuredTarget == null || items.size < 3) return items
  val duplicate = items.indexOfFirst { (it.playTargetId ?: it.id) == featuredTarget }
  val movedIndex = minOf(visibleCards, items.lastIndex)
  if (duplicate < 0 || duplicate >= movedIndex) return items
  return items.toMutableList().apply { add(movedIndex, removeAt(duplicate)) }
}

@Composable
private fun RecoveryCard(recovery: RecoveryUi, model: AppViewModel, enabled: Boolean) {
  Surface(Modifier.fillMaxWidth().padding(horizontal = 16.dp), shape = MaterialTheme.shapes.medium,
    color = MaterialTheme.colorScheme.surfaceContainer) {
    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
      Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
          Text(stringResource(R.string.restore_playback), style = MaterialTheme.typography.titleMedium)
          Text(stringResource(R.string.restore_hint, recovery.title, playbackClock(recovery.positionSeconds)),
            color = LocalPilotColors.current.insetMetadata, style = MaterialTheme.typography.bodyMedium)
        }
        IconButton(onClick = model::clearLocalRecovery, enabled = enabled) {
          PilotIcon(R.drawable.ic_x, stringResource(R.string.discard_recovery))
        }
      }
      Text(stringResource(R.string.restore_explanation), style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.insetMetadata)
      FilledTonalButton(onClick = model::restoreLocalPlayback, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp)) {
        Text(stringResource(R.string.restore_playback))
      }
    }
  }
}

@Composable
private fun ContinueCard(item: MediaUi, model: AppViewModel, enabled: Boolean) {
  val enlarged = LocalDensity.current.fontScale > 1.3f
  Column(Modifier.width(LandscapeCardWidth).clip(MaterialTheme.shapes.medium).clickable(enabled = enabled, role = Role.Button) { model.showDetail(item.id) },
    verticalArrangement = Arrangement.spacedBy(5.dp)) {
    Box {
      LandscapeCardImage(item, LandscapeCardWidth, 96.dp)
      CinemaIconButton(R.drawable.ic_player_play, playbackLabel(item),
        { model.playItem(item.playTargetId ?: item.id, item.played) },
        enabled && item.playable && !item.updating, circle = true, modifier = Modifier.align(Alignment.Center))
    }
    Text(item.seriesTitle ?: item.title, maxLines = if (enlarged) Int.MAX_VALUE else 1,
      overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
    val episode = item.episodeCode
    val remaining = remainingTime(item)
    val caption = listOfNotNull(
      episode,
      item.title.takeIf { item.seriesTitle != null && remaining == null },
      remaining ?: item.runtimeMinutes?.let { stringResource(R.string.runtime_minutes, it) }
        ?: item.metadata.takeIf { episode == null && it.isNotBlank() },
    ).joinToString(" · ")
    if (caption.isNotEmpty()) Text(caption, maxLines = if (enlarged) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis,
      color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
  }
}

@Composable
private fun HomeShelfSheet(row: HomeRowUi, model: AppViewModel, close: () -> Unit) {
  PhoneBrowseSheet(row.title, close) {
    LazyColumn(Modifier.fillMaxWidth()) {
      items(row.items, key = { it.id }) { item -> EpisodeRow(item, model, onNavigate = close) }
    }
  }
}

@Composable
internal fun LandscapeCardImage(item: MediaUi, width: Dp, height: Dp) {
  val shape = MaterialTheme.shapes.medium
  val outline = if (MaterialTheme.colorScheme.background.luminance() > 0.5f) Color.Black else Color.White
  Box(Modifier.size(width, height).clip(shape).border(1.dp, outline.copy(alpha = 0.1f), shape)) {
    LandscapeArtwork(item, Modifier.matchParentSize())
    if (!item.played && item.progress > 0f) LinearProgressIndicator(progress = { item.progress },
      modifier = Modifier.fillMaxWidth().height(3.dp).align(Alignment.BottomCenter),
      trackColor = Color.White.copy(alpha = 0.24f), gapSize = 0.dp, drawStopIndicator = {})
  }
}

/** An absent or failed server image advances only to another known image for this item. */
@Composable
internal fun LandscapeArtwork(item: MediaUi, modifier: Modifier, onCinema: Boolean = false, palette: HeroPalette? = null) {
  val candidates = remember(item.landscapeArtwork, item.backdrop, item.artwork) {
    item.landscapeArtwork.ifEmpty { listOfNotNull(item.backdrop, item.artwork).distinct() }
  }
  var index by remember(candidates) { mutableIntStateOf(0) }
  val candidate = candidates.getOrNull(index)
  val context = LocalContext.current
  val cacheKey = remember(candidate) { candidate?.cacheKey }
  val request = remember(context, candidate) {
    candidate?.let { ImageRequest.Builder(context).data(it).diskCacheKey(cacheKey).memoryCacheKey(cacheKey).build() }
  }
  val canvas = if (onCinema) PilotPlayerTokens.back.copy(alpha = 1f) else MaterialTheme.colorScheme.surfaceContainerHigh
  Box(modifier.background(canvas), contentAlignment = Alignment.Center) {
    PilotIcon(R.drawable.ic_movie, tint = if (onCinema) PilotPlayerTokens.secondary else LocalPilotColors.current.metadata)
    if (request != null && cacheKey != null) key(palette) {
      val loaded = palette?.imageCallback(cacheKey)
      ArtworkImage(request, null, hero = onCinema, onImageLoaded = loaded) {
        if (candidates.getOrNull(index) == candidate) index++
      }
    }
  }
}
