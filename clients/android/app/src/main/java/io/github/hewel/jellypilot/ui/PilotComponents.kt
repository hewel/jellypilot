package io.github.hewel.jellypilot.ui

import android.graphics.Bitmap
import androidx.annotation.DrawableRes
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.BitmapImage
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import coil3.request.ImageRequest
import dev.chrisbanes.haze.HazeProgressive
import dev.chrisbanes.haze.blur.HazeBlurStyle
import dev.chrisbanes.haze.blur.hazeBlur
import dev.chrisbanes.haze.hazeSource
import dev.chrisbanes.haze.rememberHazeState
import io.github.hewel.jellypilot.R
import kotlin.math.ceil

@Composable
internal fun PilotIcon(@DrawableRes icon: Int, description: String? = null, modifier: Modifier = Modifier, tint: Color = LocalContentColor.current) {
  Icon(painterResource(icon), description, modifier.size(22.dp), tint)
}

@Composable
internal fun Artwork(artwork: ArtworkUi?, title: String?, modifier: Modifier, rounded: Boolean = true, hero: Boolean = false) {
  val context = LocalContext.current
  val request = remember(context, artwork) {
    artwork?.let { ImageRequest.Builder(context).data(it).diskCacheKey(it.cacheKey).memoryCacheKey(it.cacheKey).build() }
  }
  val shape = if (rounded) Modifier.clip(MaterialTheme.shapes.medium) else Modifier
  Box(modifier.then(shape).background(MaterialTheme.colorScheme.surfaceContainerHigh), contentAlignment = Alignment.Center) {
    PilotIcon(R.drawable.ic_movie, if (request == null) title else null, tint = LocalPilotColors.current.metadata)
    if (request != null) ArtworkImage(request, title, hero)
  }
}

private val HeroBlur = HazeBlurStyle {
  blurRadius(20.dp)
  noiseFactor(0f)
  progressive(HazeProgressive.verticalGradient(easing = Easing { t -> t * (1.5f - 0.5f * t) }))
}

@Composable
internal fun BoxScope.ArtworkImage(
  request: ImageRequest,
  title: String?,
  hero: Boolean,
  onImageLoaded: ((Bitmap) -> Unit)? = null,
  onError: ((AsyncImagePainter.State.Error) -> Unit)? = null,
) {
  // Each hero samples only its own image, never the next pager page, title or controls.
  val source = if (hero && LocalBrowseBlurEnabled.current) rememberHazeState() else null
  val image = Modifier.fillMaxSize()
  AsyncImage(request, title, if (source == null) image else image.hazeSource(source),
    contentScale = ContentScale.Crop, onError = onError,
    onSuccess = if (onImageLoaded == null) null else { result ->
      (result.result.image as? BitmapImage)?.bitmap?.let(onImageLoaded)
    })
  if (source != null) {
    Spacer(Modifier.align(Alignment.BottomCenter).fillMaxWidth().fillMaxHeight(0.55f).clipToBounds()
      .hazeBlur(input = source.browseInput(), style = HeroBlur))
  }
}

@Composable
internal fun Poster(item: MediaUi, modifier: Modifier = Modifier, selected: Boolean? = null, enabled: Boolean = true, titleLines: Int = 1, open: () -> Unit) {
  val enlarged = LocalDensity.current.fontScale > 1.3f
  var focused by remember { mutableStateOf(false) }
  val focusScale by animateFloatAsState(if (focused) 1.04f else 1f, tween(130), label = "posterScale")
  Column(
    modifier
      .graphicsLayer {
        scaleX = focusScale
        scaleY = focusScale
      }
      .onFocusChanged { focused = it.isFocused }
      .clickable(enabled = enabled, onClick = open)
      .semantics(mergeDescendants = true) {
        if (selected != null) {
          role = Role.Checkbox
          toggleableState = ToggleableState(selected)
        }
      },
    verticalArrangement = Arrangement.spacedBy(6.dp),
  ) {
    val posterShape = MaterialTheme.shapes.medium
    Box(
      Modifier
        .fillMaxWidth()
        .aspectRatio(2f / 3f)
        .clip(posterShape)
        .then(if (focused) Modifier.border(2.5.dp, Color.White, posterShape) else Modifier),
    ) {
      Artwork(item.artwork, null, Modifier.matchParentSize(), rounded = false)
      if (!item.played && item.progress > 0f) LinearProgressIndicator(
        progress = { item.progress }, modifier = Modifier.fillMaxWidth().height(4.dp).align(Alignment.BottomCenter),
        color = LocalPilotColors.current.action, trackColor = PilotPlayerTokens.rail, gapSize = 0.dp, drawStopIndicator = {},
      )
      if (selected != null) {
        Box(
          Modifier.align(Alignment.TopEnd).padding(11.dp).size(22.dp)
            .background(if (selected) LocalPilotColors.current.action else PilotPlayerTokens.chip, CircleShape)
            .border(1.dp, if (selected) Color.White else PilotPlayerTokens.secondary, CircleShape),
          contentAlignment = Alignment.Center,
        ) {
          if (selected) PilotIcon(R.drawable.ic_check, modifier = Modifier.size(14.dp), tint = Color.White)
        }
      } else if (item.played) {
        PilotIcon(R.drawable.ic_circle_check, stringResource(R.string.watched),
          Modifier.align(Alignment.TopEnd).padding(8.dp).background(PilotPlayerTokens.chip, CircleShape), tint = Color.White)
      }
    }
    Text(item.title, minLines = titleLines, maxLines = if (enlarged) Int.MAX_VALUE else titleLines,
      overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
    Text(posterCaption(item), maxLines = if (enlarged) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis,
      color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
  }
}

@Composable
internal fun PosterPlaceholder(modifier: Modifier = Modifier, titleLines: Int = 1) {
  val titleHeight = with(LocalDensity.current) { MaterialTheme.typography.bodyMedium.lineHeight.toDp() }
  val metadataHeight = with(LocalDensity.current) { MaterialTheme.typography.bodySmall.lineHeight.toDp() }
  Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
    Box(Modifier.fillMaxWidth().aspectRatio(2f / 3f).clip(MaterialTheme.shapes.medium).background(MaterialTheme.colorScheme.surfaceContainerHigh))
    Spacer(Modifier.height(titleHeight * titleLines))
    Spacer(Modifier.height(metadataHeight))
  }
}

@Composable
internal fun remainingTime(item: MediaUi): String? {
  val duration = item.durationSeconds ?: return null
  if (item.played || !duration.isFinite() || !item.resumeSeconds.isFinite() || item.resumeSeconds <= 0 || item.resumeSeconds >= duration) return null
  return stringResource(R.string.remaining_minutes, ceil((duration - item.resumeSeconds) / 60.0).toInt())
}

@Composable
private fun posterCaption(item: MediaUi): String {
  val remaining = remainingTime(item)
  if (remaining != null) return item.episodeCode?.let { "$it\n$remaining" } ?: remaining
  if (item.episodeCode != null) return item.episodeCode
  val type = when (item.itemType) {
    "Movie" -> stringResource(R.string.media_movie)
    "Series" -> stringResource(R.string.media_series)
    "Episode" -> stringResource(R.string.media_episode)
    else -> return item.metadata
  }
  return if (item.metadata.isBlank()) type else stringResource(R.string.year_type, item.metadata, type)
}

@Composable
internal fun mediaCaption(item: MediaUi): String {
  val remaining = remainingTime(item) ?: return item.episodeCode ?: item.metadata
  return item.episodeCode?.let { "$it · $remaining" } ?: remaining
}

@Composable
internal fun playbackLabel(item: MediaUi, compact: Boolean = false): String {
  val code = item.episodeCode.takeUnless { compact }
  return when {
    item.played -> if (code == null) stringResource(R.string.replay) else stringResource(R.string.replay_episode, code)
    item.resumeSeconds > 0 -> when {
      compact -> stringResource(R.string.resume_compact)
      code == null -> stringResource(R.string.resume)
      else -> stringResource(R.string.resume_episode, code)
    }
    else -> if (code == null) stringResource(R.string.play) else stringResource(R.string.episode_play, code)
  }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun PlayAction(
  item: MediaUi, modifier: Modifier = Modifier, progressEdge: Boolean = false,
  compactLabel: Boolean = false, onLongClick: (() -> Unit)? = null, play: () -> Unit,
) {
  val enabled = item.playable && !item.updating
  val actionBg = LocalPilotColors.current.action
  val isLightBg = actionBg.red * 0.2126f + actionBg.green * 0.7152f + actionBg.blue * 0.0722f > 0.5f
  val ink = if (isLightBg) Color(0xFF0A0A0A) else Color.White
  var focused by remember { mutableStateOf(false) }
  val focusScale by animateFloatAsState(if (focused) 1.04f else 1f, tween(130), label = "playActionScale")
  Surface(
    modifier = modifier
      .graphicsLayer {
        scaleX = focusScale
        scaleY = focusScale
      }
      .clip(CircleShape)
      .onFocusChanged { focused = it.isFocused }
      .combinedClickable(
        enabled = enabled,
        onClick = play,
        onLongClick = onLongClick,
      )
      .heightIn(min = 48.dp),
    shape = CircleShape,
    border = if (focused) BorderStroke(3.dp, if (isLightBg) Color(0xFF90CAF9) else Color.White) else null,
    color = actionBg.copy(alpha = if (enabled) 1f else 0.45f), contentColor = ink.copy(alpha = if (enabled) 1f else 0.6f),
  ) {
    Box(contentAlignment = Alignment.Center) {
      if (item.progress > 0f && !item.played) Box(Modifier.matchParentSize()) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(item.progress).background(ink.copy(alpha = 0.14f))) {
          if (progressEdge) Box(Modifier.align(Alignment.CenterEnd).width(2.dp).fillMaxHeight().background(ink.copy(alpha = 0.55f)))
        }
      }
      Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        PilotIcon(R.drawable.ic_player_play, modifier = Modifier.size(16.dp))
        Text(playbackLabel(item, compactLabel), style = MaterialTheme.typography.labelLarge, textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.Ellipsis)
      }
    }
  }
}

@Composable
internal fun PlaybackModeDialog(
  title: String,
  onDirectPlay: () -> Unit,
  onTranscode: () -> Unit,
  onDismiss: () -> Unit,
) {
  AlertDialog(
    onDismissRequest = onDismiss,
    containerColor = Color(0xFF14151A),
    titleContentColor = Color.White,
    textContentColor = Color.White.copy(alpha = 0.8f),
    shape = RoundedCornerShape(20.dp),
    title = {
      Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("Playback Options", style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.SemiBold))
        if (title.isNotBlank()) {
          Text(
            title,
            style = MaterialTheme.typography.bodySmall,
            color = Color.White.copy(alpha = 0.65f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
          )
        }
      }
    },
    text = {
      Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        PlaybackModeOption(
          label = "Direct Play",
          subtitle = "Original quality stream without server transcoding",
          onClick = {
            onDismiss()
            onDirectPlay()
          },
        )
        PlaybackModeOption(
          label = "Transcode (1080p)",
          subtitle = "Ask server to transcode to H.264 1080p for compatibility",
          onClick = {
            onDismiss()
            onTranscode()
          },
        )
      }
    },
    confirmButton = {
      TextButton(onClick = onDismiss) {
        Text("Cancel", color = Color.White.copy(alpha = 0.8f))
      }
    },
  )
}

@Composable
private fun PlaybackModeOption(label: String, subtitle: String, onClick: () -> Unit) {
  var focused by remember { mutableStateOf(false) }
  Surface(
    onClick = onClick,
    modifier = Modifier
      .fillMaxWidth()
      .onFocusChanged { focused = it.isFocused },
    shape = RoundedCornerShape(14.dp),
    color = if (focused) Color.White.copy(alpha = 0.18f) else Color.White.copy(alpha = 0.07f),
    border = BorderStroke(if (focused) 2.dp else 1.dp, if (focused) Color.White else Color.White.copy(alpha = 0.12f)),
  ) {
    Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
      Text(label, color = Color.White, style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold))
      Text(subtitle, color = Color.White.copy(alpha = 0.65f), style = MaterialTheme.typography.bodySmall)
    }
  }
}

@Composable
internal fun EmptyState(title: String, hint: String? = null, action: String? = null, modifier: Modifier = Modifier, @DrawableRes icon: Int = R.drawable.ic_movie, onAction: () -> Unit = {}) {
  Column(modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
    PilotIcon(icon, modifier = Modifier.size(40.dp), tint = LocalPilotColors.current.metadata)
    Text(title, Modifier.fillMaxWidth(), style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
    hint?.let { Text(it, Modifier.fillMaxWidth(), color = LocalPilotColors.current.metadata,
      style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center) }
    action?.let { FilledTonalButton(onClick = onAction, modifier = Modifier.heightIn(min = 48.dp)) { Text(it) } }
  }
}

@Composable
internal fun SectionHeading(title: String, action: String? = null, onAction: () -> Unit = {}) {
  Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(title, Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.sectionHeading)
    if (action != null) TextButton(onClick = onAction, modifier = Modifier.heightIn(min = 48.dp),
      contentPadding = PaddingValues(start = 8.dp), colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.secondary),
    ) { Text(action, style = MaterialTheme.typography.labelSmall) }
  }
}

@Composable
internal fun MediaLogo(
  artwork: ArtworkUi,
  title: String,
  modifier: Modifier = Modifier,
  width: androidx.compose.ui.unit.Dp = 208.dp,
  height: androidx.compose.ui.unit.Dp = 67.dp,
  maxTitleLines: Int = Int.MAX_VALUE,
  alignment: Alignment = Alignment.CenterStart,
) {
  val context = LocalContext.current
  val request = remember(context, artwork) {
    ImageRequest.Builder(context).data(artwork).diskCacheKey(artwork.cacheKey).memoryCacheKey(artwork.cacheKey).build()
  }
  var loaded by remember(artwork) { mutableStateOf(false) }
  Box(modifier, contentAlignment = alignment) {
    if (!loaded) {
      Text(
        text = title,
        color = Color.White,
        style = MaterialTheme.typography.headlineLarge,
        textAlign = if (alignment == Alignment.Center) androidx.compose.ui.text.style.TextAlign.Center else androidx.compose.ui.text.style.TextAlign.Start,
        maxLines = maxTitleLines,
        overflow = TextOverflow.Ellipsis,
      )
    }
    AsyncImage(request, title, Modifier.widthIn(max = width).fillMaxWidth().height(height), contentScale = ContentScale.Fit, alignment = alignment, onSuccess = { loaded = true })
  }
}
