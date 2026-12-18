@file:OptIn(
  androidx.compose.foundation.ExperimentalFoundationApi::class,
  androidx.compose.foundation.layout.ExperimentalLayoutApi::class,
)

package io.github.hewel.jellypilot.ui

import android.graphics.RenderEffect as AndroidRenderEffect
import android.graphics.RuntimeShader
import android.os.Build
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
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
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun TvHomeScreen(
  state: AppUiState,
  model: AppViewModel,
  scroll: LazyListState,
  sidebarFocus: FocusRequester,
  heroPlayFocus: FocusRequester,
  firstShelfFocus: FocusRequester,
  onOpenSidebar: () -> Unit,
  onHeroReady: () -> Unit = {},
) {
  val enabled = !state.signOutCleanupPending
  val coroutineScope = rememberCoroutineScope()
  val rows = state.homeRows.ifEmpty {
    if (state.items.isEmpty()) emptyList() else listOf(HomeRowUi("latest", stringResource(R.string.latest_media), state.items))
  }
  val featured = state.featured.ifEmpty {
    rows.firstOrNull { it.items.isNotEmpty() }?.items?.take(5) ?: state.items.take(5)
  }
  var heroIndex by rememberSaveable(state.activeProfileKey) { mutableIntStateOf(0) }
  if (featured.isNotEmpty() && heroIndex >= featured.size) heroIndex = 0
  val morphProgress = remember { Animatable(1f) }
  var morphSeed by remember { mutableFloatStateOf(0f) }
  var initialHeroFocused by rememberSaveable(state.activeProfileKey) { mutableStateOf(false) }
  LaunchedEffect(featured.isNotEmpty(), state.detail == null) {
    if (featured.isNotEmpty() && state.detail == null && (!initialHeroFocused || scroll.firstVisibleItemIndex == 0)) {
      initialHeroFocused = true
      onHeroReady()
      scroll.scrollToItem(0, 0)
      withFrameNanos { }
      runCatching { heroPlayFocus.requestFocus() }
    }
  }

  LaunchedEffect(heroIndex) {
    if (featured.size > 1 && !state.preferences.reducedMotion) {
      morphSeed += 1.37f
      morphProgress.snapTo(0f)
      morphProgress.animateTo(1f, tween(durationMillis = 1050, easing = FastOutSlowInEasing))
    } else {
      morphProgress.snapTo(1f)
    }
  }
  LaunchedEffect(featured.size, state.preferences.reducedMotion) {
    if (featured.size > 1 && !state.preferences.reducedMotion) {
      while (true) {
        delay(7_000L)
        heroIndex = (heroIndex + 1) % featured.size
      }
    }
  }

  val activeFeatured = featured.getOrNull(heroIndex)
  val featuredTarget = activeFeatured?.let { it.playTargetId ?: it.id }

  BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black)) {
    // Fill ~86% of the TV screen with the hero so the first shelf peeks cleanly at the bottom
    // instead of sitting in the middle of the viewport.
    val heroHeight = (maxHeight * 0.86f).coerceIn(440.dp, 640.dp)
    val startGutter = 78.dp
    val endGutter = 48.dp

    LazyColumn(
      state = scroll,
      modifier = Modifier.fillMaxSize(),
      contentPadding = PaddingValues(bottom = 48.dp),
    ) {
      // Always reserve index 0 for tvHero while loading or when featured is present so
      // LazyColumn never anchors on a lower item (like recovery/Continue watching) and
      // pushes the hero off the top of the screen when featured items arrive.
      if (activeFeatured != null || state.busy) {
        item(key = "tvHero") {
          if (activeFeatured == null) {
            Box(Modifier.fillMaxWidth().height(heroHeight).background(Color.Black), contentAlignment = Alignment.Center) {
              CircularProgressIndicator(color = Color.White.copy(alpha = 0.7f))
            }
          } else Box(
            modifier = Modifier
              .fillMaxWidth()
              .height(heroHeight)
              .onPreviewKeyEvent { event ->
                if (event.type == KeyEventType.KeyDown && featured.size > 1) {
                  when (event.key) {
                    Key.MediaNext -> {
                      heroIndex = (heroIndex + 1) % featured.size
                      true
                    }
                    Key.MediaPrevious -> {
                      heroIndex = (heroIndex - 1 + featured.size) % featured.size
                      true
                    }
                    else -> false
                  }
                } else false
              },
          ) {
            val heroShader = remember {
              if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                runCatching { RuntimeShader(TV_HERO_MORPH_AGSL) }.getOrNull()
              } else null
            }
            AnimatedContent(
              targetState = activeFeatured,
              transitionSpec = {
                fadeIn(tween(1050, easing = FastOutSlowInEasing)) togetherWith
                  fadeOut(tween(1050, easing = FastOutSlowInEasing))
              },
              contentKey = { it.id },
              modifier = Modifier
                .fillMaxSize()
                .graphicsLayer {
                  val p = morphProgress.value
                  if (heroShader != null && p < 0.999f && size.width > 1f && size.height > 1f) {
                    heroShader.setFloatUniform("u_res", size.width, size.height)
                    heroShader.setFloatUniform("u_progress", p)
                    heroShader.setFloatUniform("u_time", morphSeed + p * 1.4f)
                    renderEffect = AndroidRenderEffect.createRuntimeShaderEffect(heroShader, "u_content")
                      .asComposeRenderEffect()
                  } else {
                    renderEffect = null
                  }
                },
              label = "tvHeroMorph",
            ) { slide ->
              val artwork = slide.backdrop ?: slide.artwork
              val context = LocalContext.current
              if (artwork != null) {
                val request = remember(context, artwork) {
                  ImageRequest.Builder(context)
                    .data(artwork)
                    .diskCacheKey(artwork.cacheKey)
                    .memoryCacheKey(artwork.cacheKey)
                    .build()
                }
                AsyncImage(
                  model = request,
                  contentDescription = slide.title,
                  contentScale = ContentScale.Crop,
                  modifier = Modifier.fillMaxSize(),
                )
              } else {
                Box(Modifier.fillMaxSize().background(Color(0xFF0A0A0C)))
              }
            }

            // Desktop-style cinema left vignette + seamless bottom fade to pure OLED black.
            Box(
              Modifier
                .fillMaxSize()
                .background(
                  Brush.horizontalGradient(
                    0f to Color.Black.copy(alpha = 0.88f),
                    0.38f to Color.Black.copy(alpha = 0.56f),
                    0.68f to Color.Black.copy(alpha = 0.14f),
                    1f to Color.Transparent,
                  ),
                ),
            )
            Box(
              Modifier
                .fillMaxWidth()
                .height(heroHeight * 0.55f)
                .align(Alignment.BottomCenter)
                .background(
                  Brush.verticalGradient(
                    0f to Color.Transparent,
                    0.55f to Color.Black.copy(alpha = 0.68f),
                    1f to Color.Black,
                  ),
                ),
            )

            // Left-aligned cinema hero column.
            Column(
              modifier = Modifier
                .align(Alignment.BottomStart)
                .widthIn(max = 600.dp)
                .padding(start = startGutter, end = 24.dp, bottom = 30.dp),
              verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
              val item = activeFeatured
              val playback = item.playbackEpisode ?: item
              val playId = item.playTargetId ?: playback.id
              val progress = playback.progress

              if (item.logo != null) {
                MediaLogo(item.logo, cleanMediaName(item.title), width = 340.dp, height = 96.dp, maxTitleLines = 2)
              } else {
                Text(
                  text = cleanMediaName(item.title),
                  style = MaterialTheme.typography.displaySmall.copy(fontWeight = FontWeight.Bold),
                  color = Color.White,
                  maxLines = 2,
                  overflow = TextOverflow.Ellipsis,
                )
              }

              // Compact Desktop metadata & quality badges row.
              Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
              ) {
                item.quality.take(2).forEach { badge ->
                  Surface(
                    shape = RoundedCornerShape(6.dp),
                    color = Color.White.copy(alpha = 0.14f),
                    border = BorderStroke(1.dp, Color.White.copy(alpha = 0.18f)),
                  ) {
                    Text(
                      text = badge,
                      color = Color.White,
                      style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.SemiBold),
                      modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp),
                    )
                  }
                }
                val meta = item.metadata.takeIf { it.isNotBlank() }
                  ?: listOfNotNull(item.premiereDate?.take(4), item.runtimeMinutes?.let { "${it}m" }, item.rating).joinToString(" · ")
                if (meta.isNotBlank()) {
                  Text(
                    text = meta,
                    color = Color.White.copy(alpha = 0.80f),
                    style = MaterialTheme.typography.bodyMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                  )
                }
              }

              if (item.overview.isNotBlank()) {
                Text(
                  text = item.overview,
                  color = Color.White.copy(alpha = 0.78f),
                  style = MaterialTheme.typography.bodyMedium,
                  maxLines = 2,
                  overflow = TextOverflow.Ellipsis,
                )
              }

              // Compact hero action row — snapping scroll to (0, 0) whenever focused so the
              // entire hero stays 100% framed in the viewport.
              Row(
                modifier = Modifier
                  .focusGroup()
                  .onFocusChanged { focusState ->
                    if (focusState.hasFocus) {
                      coroutineScope.launch {
                        scroll.animateScrollToItem(0, 0)
                      }
                    }
                  },
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
              ) {
                val playLabel = when {
                  progress > 0f && playback.episodeCode != null -> stringResource(R.string.resume_episode, playback.episodeCode)
                  progress > 0f -> stringResource(R.string.resume)
                  playback.played -> stringResource(R.string.replay)
                  else -> stringResource(R.string.play)
                }
                var showPlaybackMode by remember(playId) { mutableStateOf(false) }
                TvPrimaryPillButton(
                  icon = R.drawable.ic_player_play_filled,
                  label = playLabel,
                  progress = progress,
                  enabled = enabled,
                  modifier = Modifier
                    .focusRequester(heroPlayFocus)
                    .focusProperties {
                      left = sidebarFocus
                      down = firstShelfFocus
                    }
                    .onPreviewKeyEvent { event ->
                      if (event.type == KeyEventType.KeyDown && event.key == Key.DirectionLeft) {
                        onOpenSidebar()
                        true
                      } else false
                    },
                  onLongClick = if (item.playable) ({ showPlaybackMode = true }) else null,
                  onClick = { if (item.playable) model.playItem(playId, transcode = false) else model.showDetail(item.id) },
                )
                if (showPlaybackMode) {
                  PlaybackModeDialog(
                    title = item.title,
                    onDirectPlay = { model.playItem(playId, transcode = false) },
                    onTranscode = { model.playItem(playId, transcode = true) },
                    onDismiss = { showPlaybackMode = false },
                  )
                }
                TvGlassPillButton(
                  icon = R.drawable.ic_info_circle,
                  label = stringResource(R.string.tv_details),
                  enabled = enabled,
                  modifier = Modifier.focusProperties { down = firstShelfFocus },
                  onClick = { model.showDetail(item.id) },
                )
                TvGlassIconButton(
                  icon = R.drawable.ic_heart,
                  description = stringResource(R.string.favorite),
                  active = item.favorite,
                  enabled = enabled && !item.updating,
                  modifier = Modifier.focusProperties { down = firstShelfFocus },
                  onClick = { model.setFavorite(item.actionItemId, !item.favorite) },
                )
                TvGlassIconButton(
                  icon = R.drawable.ic_bookmark,
                  description = stringResource(R.string.watchlist),
                  active = item.inWatchlist,
                  enabled = enabled && !item.updating && item.collectionActionsAvailable,
                  modifier = Modifier.focusProperties { down = firstShelfFocus },
                  onClick = { model.setWatchlist(item.actionItemId, !item.inWatchlist) },
                )
                if (featured.size > 1) {
                  Spacer(Modifier.width(4.dp))
                  TvGlassIconButton(
                    icon = R.drawable.ic_chevron_left,
                    description = "Previous",
                    active = false,
                    enabled = true,
                    size = 38.dp,
                    modifier = Modifier.focusProperties { down = firstShelfFocus },
                    onClick = { heroIndex = (heroIndex - 1 + featured.size) % featured.size },
                  )
                  TvGlassIconButton(
                    icon = R.drawable.ic_chevron_right,
                    description = "Next",
                    active = false,
                    enabled = true,
                    size = 38.dp,
                    modifier = Modifier.focusProperties { down = firstShelfFocus },
                    onClick = { heroIndex = (heroIndex + 1) % featured.size },
                  )
                }
              }

              if (featured.size > 1) {
                Row(
                  modifier = Modifier.padding(top = 4.dp),
                  horizontalArrangement = Arrangement.spacedBy(6.dp),
                  verticalAlignment = Alignment.CenterVertically,
                ) {
                  repeat(featured.size) { index ->
                    val selected = index == heroIndex
                    val dotWidth by animateDpAsState(if (selected) 24.dp else 7.dp, tween(220), label = "tvDot")
                    Box(
                      Modifier
                        .size(width = dotWidth, height = 6.dp)
                        .clip(CircleShape)
                        .background(Color.White.copy(alpha = if (selected) 1f else 0.32f))
                        .clickable { heroIndex = index },
                    )
                  }
                }
              }
            }
          }
        }
      }

      state.recovery?.let { recovery ->
        item(key = "recovery") {
          Box(Modifier.padding(top = if (activeFeatured == null) 32.dp else 12.dp)) {
            RecoveryCard(recovery, model, enabled, startGutter)
          }
        }
      }

      if (featured.isEmpty() && rows.none { it.items.isNotEmpty() }) {
        item(key = "tvEmpty") {
          Box(Modifier.fillMaxWidth().height(260.dp), contentAlignment = Alignment.Center) {
            if (state.busy) CircularProgressIndicator(color = Color.White)
            else Text(stringResource(R.string.home), color = Color.White.copy(alpha = 0.7f))
          }
        }
      }

      var firstShelfBound = false
      rows.forEach { row ->
        val cards = if (row.id == "continue") {
          continuationCards(row.items, featuredTarget, 5)
        } else row.items
        if (cards.isNotEmpty()) {
          val isFirstShelf = !firstShelfBound
          firstShelfBound = true
          item(key = "tv-row-${row.id}") {
            Column(Modifier.padding(top = if (isFirstShelf) 12.dp else 22.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
              Row(
                modifier = Modifier.fillMaxWidth().padding(start = startGutter, end = endGutter),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
              ) {
                Text(
                  text = row.title,
                  style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.SemiBold),
                  color = Color.White,
                )
                if (enabled && row.libraryId != null) {
                  TvGlassPillButton(
                    icon = R.drawable.ic_chevron_right,
                    label = stringResource(R.string.view_all),
                    enabled = true,
                    onClick = { model.openHomeLibrary(row.libraryId) },
                  )
                }
              }
              LazyRow(
                modifier = Modifier
                  .focusGroup()
                  .focusRestorer()
                  .then(
                    if (isFirstShelf) {
                      Modifier
                        .focusRequester(firstShelfFocus)
                        .focusProperties {
                          if (activeFeatured != null) up = heroPlayFocus
                        }
                    } else Modifier,
                  ),
                contentPadding = PaddingValues(start = startGutter, end = endGutter, top = 6.dp, bottom = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
              ) {
                items(cards, key = { it.id }) { media ->
                  if (row.landscape) {
                    ContinueCard(media, model, enabled, width = 264.dp)
                  } else {
                    Poster(media, Modifier.width(152.dp), enabled = enabled) { model.showDetail(media.id) }
                  }
                }
              }
            }
          }
        }
      }
    }
  }
}

@Composable
private fun TvPrimaryPillButton(
  icon: Int,
  label: String,
  progress: Float,
  enabled: Boolean,
  modifier: Modifier = Modifier,
  onLongClick: (() -> Unit)? = null,
  onClick: () -> Unit,
) {
  var focused by remember { mutableStateOf(false) }
  val scale by animateFloatAsState(if (focused) 1.06f else 1f, tween(140), label = "tvPlayScale")
  Box(
    modifier = modifier
      .graphicsLayer {
        scaleX = scale
        scaleY = scale
      }
      .height(46.dp)
      .widthIn(min = 148.dp)
      .clip(CircleShape)
      .background(Color.White)
      .then(if (focused) Modifier.border(3.dp, Color(0xFF90CAF9), CircleShape) else Modifier)
      .onFocusChanged { focused = it.isFocused }
      .combinedClickable(enabled = enabled, onClick = onClick, onLongClick = onLongClick),
    contentAlignment = Alignment.Center,
  ) {
    if (progress > 0f) {
      Box(
        Modifier
          .align(Alignment.CenterStart)
          .fillMaxHeight()
          .fillMaxWidth(progress.coerceIn(0f, 1f))
          .background(Color.Black.copy(alpha = 0.14f)),
      )
    }
    Row(
      modifier = Modifier.padding(horizontal = 24.dp),
      verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
      PilotIcon(icon, label, Modifier.size(18.dp), Color(0xFF0A0A0A))
      Text(
        text = label,
        color = Color(0xFF0A0A0A),
        style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.Bold),
        maxLines = 1,
      )
    }
  }
}

@Composable
private fun TvGlassPillButton(
  icon: Int,
  label: String,
  enabled: Boolean,
  modifier: Modifier = Modifier,
  onClick: () -> Unit,
) {
  var focused by remember { mutableStateOf(false) }
  val bg by animateColorAsState(
    if (focused) Color.White else Color.White.copy(alpha = 0.14f),
    tween(140),
    label = "tvGlassBg",
  )
  val fg by animateColorAsState(
    if (focused) Color(0xFF0A0A0A) else Color.White,
    tween(140),
    label = "tvGlassFg",
  )
  val scale by animateFloatAsState(if (focused) 1.05f else 1f, tween(140), label = "tvGlassScale")
  Row(
    modifier = modifier
      .graphicsLayer {
        scaleX = scale
        scaleY = scale
      }
      .height(46.dp)
      .clip(CircleShape)
      .background(bg)
      .border(1.dp, Color.White.copy(alpha = if (focused) 1f else 0.20f), CircleShape)
      .onFocusChanged { focused = it.isFocused }
      .clickable(enabled = enabled, onClick = onClick)
      .padding(horizontal = 20.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(8.dp),
  ) {
    PilotIcon(icon, label, Modifier.size(18.dp), fg)
    Text(
      text = label,
      color = fg,
      style = MaterialTheme.typography.labelLarge.copy(fontWeight = FontWeight.SemiBold),
      maxLines = 1,
    )
  }
}

@Composable
private fun TvGlassIconButton(
  icon: Int,
  description: String,
  active: Boolean,
  enabled: Boolean,
  size: Dp = 46.dp,
  modifier: Modifier = Modifier,
  onClick: () -> Unit,
) {
  var focused by remember { mutableStateOf(false) }
  val bg by animateColorAsState(
    when {
      focused -> Color.White
      active -> Color.White.copy(alpha = 0.24f)
      else -> Color.White.copy(alpha = 0.14f)
    },
    tween(140),
    label = "tvIconBg",
  )
  val fg by animateColorAsState(
    if (focused) Color(0xFF0A0A0A) else Color.White,
    tween(140),
    label = "tvIconFg",
  )
  val scale by animateFloatAsState(if (focused) 1.08f else 1f, tween(140), label = "tvIconScale")
  Box(
    modifier = modifier
      .graphicsLayer {
        scaleX = scale
        scaleY = scale
      }
      .size(size)
      .clip(CircleShape)
      .background(bg)
      .border(1.dp, Color.White.copy(alpha = if (focused) 1f else 0.20f), CircleShape)
      .onFocusChanged { focused = it.isFocused }
      .clickable(enabled = enabled, onClick = onClick),
    contentAlignment = Alignment.Center,
  ) {
    PilotIcon(icon, description, Modifier.size(20.dp), fg)
  }
}

private const val TV_HERO_MORPH_AGSL = """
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
  float2 uv = fragCoord / max(u_res, float2(1.0, 1.0));
  float t = clamp(u_progress, 0.0, 1.0);
  float swell = sin(t * 3.14159265);
  float2 p = uv * 2.4 + float2(u_time * 0.14, -u_time * 0.10);
  float nx = fbm(p) - 0.5;
  float ny = fbm(p + float2(5.2, 1.3)) - 0.5;
  float2 warp = float2(nx, ny) * 0.055 * swell;
  float2 baseCoord = clamp((uv + warp) * u_res, float2(0.0), u_res - float2(1.0));
  float2 chroma = float2(0.008 * swell, 0.0) * u_res;
  half r = u_content.eval(clamp(baseCoord + chroma, float2(0.0), u_res - float2(1.0))).r;
  half g = u_content.eval(baseCoord).g;
  half b = u_content.eval(clamp(baseCoord - chroma, float2(0.0), u_res - float2(1.0))).b;
  half a = u_content.eval(baseCoord).a;
  return half4(r, g, b, a);
}
"""
