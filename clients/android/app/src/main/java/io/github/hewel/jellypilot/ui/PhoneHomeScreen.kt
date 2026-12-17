@file:OptIn(
  androidx.compose.foundation.ExperimentalFoundationApi::class,
  androidx.compose.foundation.layout.ExperimentalLayoutApi::class,
)

package io.github.hewel.jellypilot.ui

import android.graphics.RenderEffect as AndroidRenderEffect
import android.graphics.RuntimeShader
import android.os.Build
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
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
import kotlinx.coroutines.delay

@Composable
internal fun HomeScreen(state: AppUiState, model: AppViewModel, scroll: LazyListState) {
  BoxWithConstraints(Modifier.fillMaxSize()) {
    HomeContent(state, model, scroll, maxWidth)
  }
}

@Composable
private fun HomeContent(state: AppUiState, model: AppViewModel, scroll: LazyListState, maxWidth: Dp) {
  val wide = maxWidth >= 600.dp
  val gutter = if (wide) 24.dp else 16.dp
  val spacing = if (wide) 16.dp else 12.dp
  val heroMinHeight = if (wide) 460.dp else 440.dp
  val layout = if (wide) TabletShelfLayout.forWidth(maxWidth.value, LocalDensity.current.fontScale) else null
  val shelfWidth = maxWidth - gutter * 2
  fun cardWidth(columns: Int) = (shelfWidth - spacing * (columns - 1)) / columns
  val landscapeWidth = layout?.let { cardWidth(it.episodeColumns) } ?: LandscapeCardWidth
  val posterWidth = layout?.let { cardWidth(it.posterColumns) } ?: 112.dp
  val visibleCards = layout?.episodeColumns ?: ceil((maxWidth - gutter) / (landscapeWidth + spacing)).toInt()
  val preview = LocalBackPreview.current
  val enabled = !preview && !state.signOutCleanupPending
  val dockInset = LocalBottomNavInset.current
  val featured = state.featured.ifEmpty { if (state.homeRows.isEmpty()) state.items.take(5) else emptyList() }
  val rows = state.homeRows.ifEmpty {
    if (state.items.isEmpty()) emptyList() else listOf(HomeRowUi("latest", stringResource(R.string.latest_media), state.items))
  }
  var heroIndex by rememberSaveable(state.activeProfileKey) { mutableIntStateOf(0) }
  if (featured.isNotEmpty() && heroIndex >= featured.size) heroIndex = 0
  val morphProgress = remember { Animatable(1f) }
  var morphTime by remember { mutableFloatStateOf(0f) }
  // Run the desktop-style 1.05s liquid fBm warp whenever the hero slide changes.
  LaunchedEffect(heroIndex, featured.size, state.preferences.reducedMotion) {
    if (state.preferences.reducedMotion || featured.size <= 1) {
      morphProgress.snapTo(1f)
      return@LaunchedEffect
    }
    morphTime += 1.37f
    morphProgress.snapTo(0f)
    morphProgress.animateTo(1f, animationSpec = tween(1050, easing = FastOutSlowInEasing))
  }
  // Smooth 7-second auto-advance carousel across all libraries.
  LaunchedEffect(featured.size, state.preferences.reducedMotion, preview) {
    if (featured.size <= 1 || state.preferences.reducedMotion || preview) return@LaunchedEffect
    while (true) {
      delay(7_000L)
      heroIndex = (heroIndex + 1) % featured.size
    }
  }
  val background = MaterialTheme.colorScheme.background
  val dark = background.luminance() <= 0.5f
  val palettes = if (dark) emptyList() else featured.map { item ->
    key(item.playTargetId ?: item.id) { rememberHeroPalette(item) }
  }
  val atmosphere = if (palettes.isEmpty()) null else {
    palettes.getOrNull(heroIndex)?.animatedColors(state.preferences.reducedMotion)
  }
  val featuredTarget = featured.getOrNull(heroIndex)?.let { it.playTargetId ?: it.id }
  var openShelfId by rememberSaveable(state.activeProfileKey) { mutableStateOf<String?>(null) }
  LazyColumn(state = scroll, modifier = Modifier.fillMaxSize(),
    contentPadding = PaddingValues(bottom = if (dockInset > 0.dp) dockInset + 12.dp else 24.dp)) {
    if (featured.isNotEmpty()) item(key = "featured") {
      val morphShader = remember {
        if (Build.VERSION.SDK_INT >= 33) RuntimeShader(HERO_LIQUID_MORPH_AGSL) else null
      }
      var dragAccum by remember { mutableFloatStateOf(0f) }
      Box(
        Modifier
          .fillMaxWidth()
          .pointerInput(featured.size) {
            if (featured.size <= 1) return@pointerInput
            detectHorizontalDragGestures(
              onDragStart = { dragAccum = 0f },
              onHorizontalDrag = { _, dragAmount -> dragAccum += dragAmount },
              onDragEnd = {
                if (dragAccum < -64f) heroIndex = (heroIndex + 1) % featured.size
                else if (dragAccum > 64f) heroIndex = (heroIndex + featured.size - 1) % featured.size
                dragAccum = 0f
              },
            )
          }
          .onPreviewKeyEvent { event ->
            if (event.type == KeyEventType.KeyDown && featured.size > 1) {
              when (event.key) {
                Key.DirectionRight -> { heroIndex = (heroIndex + 1) % featured.size; true }
                Key.DirectionLeft -> { heroIndex = (heroIndex + featured.size - 1) % featured.size; true }
                else -> false
              }
            } else false
          },
      ) {
        val p = morphProgress.value
        val morphModifier = if (Build.VERSION.SDK_INT >= 33 && morphShader != null && p in 0.005f..0.995f) {
          Modifier.graphicsLayer {
            morphShader.setFloatUniform("u_res", size.width.coerceAtLeast(1f), size.height.coerceAtLeast(1f))
            morphShader.setFloatUniform("u_progress", p)
            morphShader.setFloatUniform("u_time", morphTime + p * 1.2f)
            renderEffect = AndroidRenderEffect.createRuntimeShaderEffect(morphShader, "u_content").asComposeRenderEffect()
          }
        } else {
          Modifier
        }
        AnimatedContent(
          targetState = heroIndex.coerceIn(0, featured.lastIndex),
          modifier = morphModifier,
          transitionSpec = {
            fadeIn(tween(1050, easing = FastOutSlowInEasing)) togetherWith
              fadeOut(tween(1050, easing = FastOutSlowInEasing))
          },
          label = "heroLiquidMorph",
        ) { page ->
          val item = featured[page]
          val playback = item.playbackEpisode ?: item
          val quality = rememberHeroQuality(item, state.activeProfileKey, model, load = !preview && heroIndex == page)
          CinemaHero(item, heroMinHeight, 20.dp, 9.dp, palettes.getOrNull(page), atmosphere, bandHeight = 284.dp,
            horizontalPadding = gutter, contentMaxWidth = if (wide) 560.dp else Dp.Unspecified,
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
            CinemaPlayActions(
              item = item,
              playback = playback,
              enabled = enabled,
              play = { id, fromBeginning -> model.playItem(id, fromBeginning, transcode = false) },
              setFavorite = model::setFavorite,
              setWatchlist = model::setWatchlist,
              progressEdge = true,
              playTranscode = { id, fromBeginning -> model.playItem(id, fromBeginning, transcode = true) },
            )
            if (featured.size > 1) Row(Modifier.padding(top = 2.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
              val dot = if (dark) Color.White else MaterialTheme.colorScheme.onSurface
              repeat(featured.size) { index ->
                val selected = index == heroIndex
                val dotWidth by animateDpAsState(if (selected) 20.dp else 6.dp, tween(240), label = "dotWidth")
                Box(Modifier.size(width = dotWidth, height = 6.dp)
                  .clip(CircleShape)
                  .background(dot.copy(alpha = if (selected) 1f else if (dark) 0.35f else 0.55f))
                  .clickable { heroIndex = index })
              }
            }
          }
        }
        CinemaIconButton(R.drawable.ic_search, stringResource(R.string.search), { model.navigate(Destination.Search) },
          enabled, circle = true, modifier = Modifier.align(Alignment.TopEnd).statusBarsPadding()
            .padding(end = gutter, top = 8.dp))
      }
    } else item(key = "homeSearch") {
      Row(Modifier.fillMaxWidth().statusBarsPadding().padding(horizontal = gutter).padding(top = 8.dp),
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
    state.recovery?.let { recovery -> section("recovery") { RecoveryCard(recovery, model, enabled, gutter) } }
    if (featured.isEmpty() && rows.none { it.items.isNotEmpty() }) section("homeEmpty") {
      if (state.busy) Box(Modifier.fillMaxWidth().height(216.dp), contentAlignment = Alignment.Center) {
        CircularProgressIndicator()
      } else EmptyState(stringResource(R.string.no_results), action = if (enabled) stringResource(R.string.refresh) else null, onAction = model::refresh)
    }
    rows.forEach { row ->
      if (row.items.isNotEmpty()) section("row-${row.id}") {
        Box(Modifier.padding(horizontal = gutter - 16.dp)) {
          val viewAll = enabled && (row.libraryId != null || row.landscape)
          SectionHeading(row.title, if (viewAll) stringResource(R.string.view_all) else null) {
            if (row.libraryId != null) model.openHomeLibrary(row.libraryId) else openShelfId = row.id
          }
        }
        val cards = if (row.id == "continue") {
          remember(row.items, featuredTarget, visibleCards) { continuationCards(row.items, featuredTarget, visibleCards) }
        } else row.items
        LazyRow(contentPadding = PaddingValues(horizontal = gutter), horizontalArrangement = Arrangement.spacedBy(spacing)) {
          items(cards, key = { it.id }) { media ->
            if (row.landscape) ContinueCard(media, model, enabled, landscapeWidth)
            else Poster(media, Modifier.width(posterWidth), enabled = enabled) { model.showDetail(media.id) }
          }
        }
      }
    }
    if (state.libraries.isNotEmpty()) section("libraries") {
      Box(Modifier.padding(horizontal = gutter - 16.dp)) { SectionHeading(stringResource(R.string.library)) }
      val button: @Composable (LibraryUi) -> Unit = { library ->
        FilledTonalButton(onClick = { model.openHomeLibrary(library.id) }, enabled = enabled,
          modifier = Modifier.heightIn(min = 48.dp), shape = MaterialTheme.shapes.medium) {
          PilotIcon(R.drawable.ic_folder)
          Spacer(Modifier.width(8.dp))
          Text(library.title)
        }
      }
      if (wide) FlowRow(Modifier.padding(horizontal = gutter), horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp)) {
        state.libraries.forEach { button(it) }
      } else LazyRow(contentPadding = PaddingValues(horizontal = gutter), horizontalArrangement = Arrangement.spacedBy(spacing)) {
        items(state.libraries, key = { it.id }) { button(it) }
      }
    }
  }
  if (enabled) rows.firstOrNull { it.id == openShelfId && it.landscape }?.let { row ->
    HomeShelfSheet(row, model) { openShelfId = null }
  }
}

// AGSL port of the desktop 4-octave fBm liquid melt warp + chromatic aberration.
private const val HERO_LIQUID_MORPH_AGSL = """
uniform shader u_content;
uniform float2 u_res;
uniform float u_progress;
uniform float u_time;

float hash21(float2 p) {
  float3 p3 = fract(float3(p.x, p.y, p.x) * 0.1031);
  p3 += dot(p3, float3(p3.y, p3.z, p3.x) + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}

float noise(float2 p) {
  float2 i = floor(p);
  float2 f = fract(p);
  float2 u = f * f * (3.0 - 2.0 * f);
  return mix(
    mix(hash21(i), hash21(i + float2(1.0, 0.0)), u.x),
    mix(hash21(i + float2(0.0, 1.0)), hash21(i + float2(1.0, 1.0)), u.x),
    u.y
  );
}

float fbm(float2 p) {
  float v = 0.0;
  float a = 0.5;
  for (int i = 0; i < 4; i++) {
    v += a * noise(p);
    p *= 2.0;
    a *= 0.5;
  }
  return v;
}

half4 main(float2 fragCoord) {
  float2 uv = fragCoord / max(u_res, float2(1.0));
  float env = sin(clamp(u_progress, 0.0, 1.0) * 3.14159265);
  float nn = fbm(uv * 3.2 + float2(u_time * 0.08));
  float warp = fbm(uv * 5.4 - float2(u_time * 0.06));
  float2 offset = (float2(nn, warp) - 0.5) * env * 0.045 * u_res;
  float ca = env * 0.004 * u_res.x;
  float2 base = clamp(fragCoord + offset, float2(0.0), u_res);
  half r = u_content.eval(clamp(base + float2(ca, 0.0), float2(0.0), u_res)).r;
  half4 g = u_content.eval(base);
  half b = u_content.eval(clamp(base - float2(ca, 0.0), float2(0.0), u_res)).b;
  return half4(r, g.g, b, g.a);
}
"""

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
internal fun RecoveryCard(recovery: RecoveryUi, model: AppViewModel, enabled: Boolean, gutter: Dp) {
  Surface(Modifier.fillMaxWidth().padding(horizontal = gutter), shape = MaterialTheme.shapes.medium,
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
internal fun ContinueCard(item: MediaUi, model: AppViewModel, enabled: Boolean, width: Dp = LandscapeCardWidth) {
  val enlarged = LocalDensity.current.fontScale > 1.3f
  var focused by remember { mutableStateOf(false) }
  val focusScale by animateFloatAsState(if (focused) 1.04f else 1f, tween(130), label = "continueScale")
  Column(
    Modifier
      .graphicsLayer {
        scaleX = focusScale
        scaleY = focusScale
      }
      .width(width)
      .clip(MaterialTheme.shapes.medium)
      .onFocusChanged { focused = it.isFocused }
      .then(if (focused) Modifier.border(2.5.dp, Color.White, MaterialTheme.shapes.medium).padding(2.dp) else Modifier)
      .clickable(enabled = enabled, role = Role.Button) { model.showDetail(item.id) },
    verticalArrangement = Arrangement.spacedBy(5.dp),
  ) {
    Box {
      LandscapeCardImage(item, width, if (width == LandscapeCardWidth) 96.dp else width * 9 / 16)
      Box(
        modifier = Modifier
          .align(Alignment.Center)
          .size(44.dp)
          .clip(CircleShape)
          .background(Color.Black.copy(alpha = 0.62f))
          .border(1.dp, Color.White.copy(alpha = 0.25f), CircleShape),
        contentAlignment = Alignment.Center,
      ) {
        PilotIcon(R.drawable.ic_player_play, null, Modifier.size(20.dp), Color.White)
      }
    }
    Text(item.seriesTitle ?: item.title, maxLines = if (enlarged) Int.MAX_VALUE else 1,
      overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
    val episode = item.episodeCode
    val remaining = remainingTime(item)
    val cleanTitle = cleanMediaName(item.title)
    val caption = listOfNotNull(
      episode,
      cleanTitle.takeIf { item.seriesTitle != null && remaining == null },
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
