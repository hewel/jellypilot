package io.github.hewel.jellypilot.player

import android.os.Handler
import android.os.Looper
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.DeviceInfo
import androidx.media3.common.Format
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.SimpleBasePlayer
import androidx.media3.common.util.Size
import androidx.media3.common.TrackGroup
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import com.google.common.collect.ImmutableList
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture

/**
 * Media3 [Player] facade over a [PlayerHost].
 *
 * Exposes the host's observed facts (transport state, position, tracks, errors)
 * as a Media3 [SimpleBasePlayer.State] so a `MediaSession` and system media
 * controls see real player state. Every control command is translated into a
 * [PlayerIntent] and delivered to [intentHandler] — the business layer decides
 * what reaches the host, so system controls share the same admission and
 * control path as local and remote commands. The adapter never owns a queue,
 * reporting cadence, or playback policy.
 *
 * Video output plumbing (surface attach/detach) is mechanical and applied to
 * the host directly; [SurfaceView] and [SurfaceHolder] outputs are supported,
 * [android.view.TextureView] is rejected.
 *
 * All [Player] methods must be called on [looper]'s thread, per Media3.
 */
@UnstableApi
class MpvMedia3Player(
  private val host: PlayerHost,
  looper: Looper,
  private val intentHandler: PlayerIntentHandler,
) : SimpleBasePlayer(looper), PlayerHost.Listener {

  private val applicationHandler = Handler(looper)

  @Volatile
  private var snapshot: PlayerSnapshot = host.snapshot

  // Optimistic desired state until the host snapshot catches up.
  private var pendingPlayWhenReady: Boolean? = null
  private var pendingSeekPositionMs: Long? = null
  private val pendingTrackSelections = mutableMapOf<TrackKind, PendingTrackSelection>()
  private var released = false

  // TrackGroup -> TrackKind for resolving selection overrides.
  private var groupKinds: Map<TrackGroup, TrackKind> = emptyMap()
  private var lastTrackSource: List<PlayerTrack> = emptyList()
  private var lastTrackGeneration: Long = -1L
  private var cachedTracks: Tracks = Tracks.EMPTY
  private var lastSelectionParameters = TrackSelectionParameters.DEFAULT

  private var boundHolder: SurfaceHolder? = null
  private val holderCallback = object : SurfaceHolder.Callback {
    override fun surfaceCreated(holder: SurfaceHolder) {
      host.attachSurface(holder.surface)
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
      host.setSurfaceSize(width, height)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
      host.detachSurface()
    }
  }

  init {
    host.addListener(this)
  }

  // ------------------------------------------------------------------
  // PlayerHost.Listener (host executor thread -> post to app looper)
  // ------------------------------------------------------------------

  override fun onSnapshot(snapshot: PlayerSnapshot) {
    applicationHandler.post {
      val mediaChanged =
        this.snapshot.generation != snapshot.generation || snapshot.status == PlayerStatus.IDLE
      if (mediaChanged) {
        lastSelectionParameters = TrackSelectionParameters.DEFAULT
        groupKinds = emptyMap()
        lastTrackSource = emptyList()
        lastTrackGeneration = -1L
        cachedTracks = Tracks.EMPTY
        pendingTrackSelections.clear()
      }
      // Accepted intents may still be revoked by the business owner before
      // reaching mpv. Optimism belongs only to this eligible live generation.
      if (mediaChanged || !snapshot.admissionEligible ||
        snapshot.status == PlayerStatus.ENDED || snapshot.error != null) {
        pendingPlayWhenReady = null
        pendingSeekPositionMs = null
        pendingTrackSelections.clear()
      }
      this.snapshot = snapshot
      if (pendingPlayWhenReady == snapshot.playWhenReady) {
        pendingPlayWhenReady = null
      }
      pendingSeekPositionMs?.let { pending ->
        val observedMs = (snapshot.positionSeconds * 1000).toLong()
        if (kotlin.math.abs(observedMs - pending) <= SEEK_TOLERANCE_MS) {
          pendingSeekPositionMs = null
        }
      }
      if (!mediaChanged && snapshot.status != PlayerStatus.IDLE) {
        reconcileConfirmedTrackSelections(snapshot.tracks)
      }
      invalidateState()
    }
  }
  override fun onEvent(event: PlayerEvent) {
    when (event) {
      is PlayerEvent.CommandRejected -> applicationHandler.post {
        // A refused command must not leave optimistic state stuck.
        when (event.command) {
          "play", "pause" -> pendingPlayWhenReady = null
          "seek" -> pendingSeekPositionMs = null
          "selectTrack" -> {
            val targetKind = event.trackKind
            if (targetKind != null) {
              val pending = pendingTrackSelections.remove(targetKind)
              if (pending != null) {
                lastSelectionParameters = restoreKindsFromPrevious(
                  candidate = lastSelectionParameters,
                  previous = pending.priorParameters,
                  kinds = setOf(targetKind),
                  groupKinds = groupKinds,
                )
              }
              if (snapshot.status != PlayerStatus.IDLE) {
                reconcileConfirmedTrackSelections(snapshot.tracks, setOf(targetKind))
              }
            } else {
              if (pendingTrackSelections.isNotEmpty()) {
                var restored = lastSelectionParameters
                for ((kind, pending) in pendingTrackSelections) {
                  restored = restoreKindsFromPrevious(
                    candidate = restored,
                    previous = pending.priorParameters,
                    kinds = setOf(kind),
                    groupKinds = groupKinds,
                  )
                }
                lastSelectionParameters = restored
                pendingTrackSelections.clear()
              }
              if (snapshot.status != PlayerStatus.IDLE) {
                reconcileConfirmedTrackSelections(snapshot.tracks)
              }
            }
          }
        }
        invalidateState()
      }
      else -> Unit
    }
  }

  // ------------------------------------------------------------------
  // SimpleBasePlayer
  // ------------------------------------------------------------------

  override fun getState(): State {
    val s = snapshot
    val loaded = s.status != PlayerStatus.IDLE
    val playWhenReady = pendingPlayWhenReady ?: s.playWhenReady

    val commands = Player.Commands.Builder()
      .add(Player.COMMAND_PLAY_PAUSE)
      .add(Player.COMMAND_PREPARE)
      .add(Player.COMMAND_STOP)
      .addIf(Player.COMMAND_SET_VOLUME, s.volumeAvailable)
      .add(Player.COMMAND_GET_VOLUME)
      .add(Player.COMMAND_SET_SPEED_AND_PITCH)
      .add(Player.COMMAND_SET_VIDEO_SURFACE)
      .add(Player.COMMAND_GET_TRACKS)
      .add(Player.COMMAND_GET_CURRENT_MEDIA_ITEM)
      .add(Player.COMMAND_GET_METADATA)
      .add(Player.COMMAND_GET_AUDIO_ATTRIBUTES)
      .add(Player.COMMAND_RELEASE)
      .addIf(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM, loaded && s.seekable)
      .addIf(Player.COMMAND_SEEK_BACK, loaded && s.seekable)
      .addIf(Player.COMMAND_SEEK_FORWARD, loaded && s.seekable)
      .addIf(Player.COMMAND_SEEK_TO_DEFAULT_POSITION, loaded && s.seekable)
      .addIf(Player.COMMAND_SET_TRACK_SELECTION_PARAMETERS, loaded)
      .build()

    val playbackState = when (s.status) {
      PlayerStatus.IDLE -> Player.STATE_IDLE
      PlayerStatus.LOADING, PlayerStatus.BUFFERING -> Player.STATE_BUFFERING
      PlayerStatus.READY -> Player.STATE_READY
      PlayerStatus.ENDED -> Player.STATE_ENDED
    }

    val positionMs = pendingSeekPositionMs ?: (s.positionSeconds * 1000).toLong()
    val positionSupplier = if (s.isPlaying) {
      PositionSupplier.getExtrapolating(positionMs, s.speed.toFloat())
    } else {
      PositionSupplier.getConstant(positionMs)
    }
    val bufferedEndMs = s.bufferedPositionSeconds?.let { (it * 1000).toLong() }
    val bufferedSupplier = bufferedEndMs?.let { PositionSupplier.getConstant(it) }
      ?: PositionSupplier.getConstant(if (loaded) positionMs else C.TIME_UNSET)

    val tracks = buildTracks(s.tracks, s.generation)
    val durationUs = s.durationSeconds?.let { (it * 1_000_000).toLong() } ?: C.TIME_UNSET

    val builder = State.Builder()
      .setAvailableCommands(commands)
      .setPlayWhenReady(playWhenReady, Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST)
      .setPlaybackState(playbackState)
      .setPlaybackSuppressionReason(Player.PLAYBACK_SUPPRESSION_REASON_NONE)
      .setIsLoading(s.status == PlayerStatus.LOADING || s.status == PlayerStatus.BUFFERING)
      .setPlaybackParameters(PlaybackParameters(s.speed.toFloat()))
      .setAudioAttributes(AudioAttributes.DEFAULT)
      .setVideoSize(
        if (s.videoWidth > 0 && s.videoHeight > 0) {
          VideoSize(s.videoWidth, s.videoHeight)
        } else {
          VideoSize.UNKNOWN
        },
      )
      .setSurfaceSize(Size.UNKNOWN)
      .setContentPositionMs(positionSupplier)
      .setContentBufferedPositionMs(bufferedSupplier)
      .setTotalBufferedDurationMs(totalBufferedDuration(positionSupplier, bufferedEndMs))
      .setPlaylistMetadata(MediaMetadata.EMPTY)
      .setDeviceInfo(DeviceInfo.UNKNOWN)
      .setTrackSelectionParameters(lastSelectionParameters)

    s.error?.let { error ->
      builder.setPlayerError(
        PlaybackException(error.message, null, PlaybackException.ERROR_CODE_UNSPECIFIED),
      )
    }

    if (loaded) {
      val mediaItem = MediaItem.Builder()
        .setMediaId(s.mediaId ?: "mpv-media")
        .build()
      val itemData = MediaItemData.Builder(MEDIA_ITEM_UID)
        .setMediaItem(mediaItem)
        .setTracks(tracks)
        .setDurationUs(durationUs)
        .setIsSeekable(s.seekable)
        .setIsDynamic(false)
        .build()
      builder.setPlaylist(ImmutableList.of(itemData))
      builder.setCurrentMediaItemIndex(0)
    }

    return builder.build()
  }

  override fun handleSetPlayWhenReady(playWhenReady: Boolean): ListenableFuture<*> {
    val accepted =
      intentHandler.onPlayerIntent(if (playWhenReady) PlayerIntent.Play else PlayerIntent.Pause)
    // Optimistic desired state only while the business layer accepted the
    // intent; a refusal reconciles immediately to the actual host state.
    pendingPlayWhenReady = if (accepted) playWhenReady else null
    return Futures.immediateVoidFuture()
  }

  override fun handlePrepare(): ListenableFuture<*> = Futures.immediateVoidFuture()
  override fun handleStop(): ListenableFuture<*> {
    val accepted = intentHandler.onPlayerIntent(PlayerIntent.Stop)
    pendingPlayWhenReady = if (accepted) false else null
    if (accepted) pendingSeekPositionMs = null
    return Futures.immediateVoidFuture()
  }

  override fun handleRelease(): ListenableFuture<*> {
    if (!released) {
      released = true
      intentHandler.onPlayerIntent(PlayerIntent.Released)
      host.removeListener(this)
      unbindHolder()
      host.release()
    }
    return Futures.immediateVoidFuture()
  }

  override fun handleSeek(
    mediaItemIndex: Int,
    positionMs: Long,
    seekCommand: Int,
  ): ListenableFuture<*> {
    val accepted = intentHandler.onPlayerIntent(PlayerIntent.SeekTo(positionMs))
    pendingSeekPositionMs = if (accepted) positionMs else null
    return Futures.immediateVoidFuture()
  }

  override fun handleSetVolume(volume: Float, volumeOperationType: Int): ListenableFuture<*> {
    intentHandler.onPlayerIntent(PlayerIntent.SetVolume(volume))
    return Futures.immediateVoidFuture()
  }

  override fun handleSetPlaybackParameters(
    playbackParameters: PlaybackParameters,
  ): ListenableFuture<*> {
    intentHandler.onPlayerIntent(PlayerIntent.SetSpeed(playbackParameters.speed))
    return Futures.immediateVoidFuture()
  }

  override fun handleSetTrackSelectionParameters(
    parameters: TrackSelectionParameters,
  ): ListenableFuture<*> {
    val previousParameters = lastSelectionParameters
    val update = resolveTrackSelectionUpdate(
      parameters = parameters,
      previousParameters = previousParameters,
      groupKinds = groupKinds,
      currentGeneration = snapshot.generation,
    )
    if (update.stalePayload) {
      return Futures.immediateVoidFuture()
    }
    val rejectedKinds = mutableSetOf<TrackKind>()
    for (intent in update.intents) {
      if (intentHandler.onPlayerIntent(intent)) {
        val effective = intent.toEffectiveTrackSelection()
        val existingPending = pendingTrackSelections[intent.kind]
        val currentObservedId = observedSelectedTrackId(snapshot.tracks, intent.kind)
        val shouldTrackPending =
          effective == EffectiveTrackSelection.Auto ||
            existingPending != null ||
            !effective.isSatisfiedBy(currentObservedId)
        if (shouldTrackPending) {
          val allowedIntermediates = buildSet {
            add(currentObservedId)
            if (existingPending != null) {
              addAll(existingPending.allowedIntermediateObservedIds)
              when (val previousTarget = existingPending.target) {
                is EffectiveTrackSelection.Selected -> add(previousTarget.formatId)
                EffectiveTrackSelection.Disabled -> add(null)
                EffectiveTrackSelection.Auto -> Unit
              }
            }
          }
          val priorParameters = if (existingPending != null &&
            existingPending.target != EffectiveTrackSelection.Auto) {
            existingPending.priorParameters
          } else {
            previousParameters
          }
          pendingTrackSelections[intent.kind] = PendingTrackSelection(
            target = effective,
            allowedIntermediateObservedIds = allowedIntermediates,
            priorParameters = priorParameters,
          )
        } else {
          pendingTrackSelections.remove(intent.kind)
        }
      } else {
        rejectedKinds += intent.kind
      }
    }
    val candidate = reconcileSelectionParameters(
      parameters = parameters,
      groupKinds = groupKinds,
      dropUnknownGroups = true,
    )
    lastSelectionParameters = restoreKindsFromPrevious(
      candidate = candidate,
      previous = previousParameters,
      kinds = rejectedKinds + update.unresolvedKinds,
      groupKinds = groupKinds,
    )
    return Futures.immediateVoidFuture()
  }

  override fun handleSetVideoOutput(videoOutput: Any): ListenableFuture<*> {
    when (videoOutput) {
      is Surface -> host.attachSurface(videoOutput)
      is SurfaceHolder -> bindHolder(videoOutput)
      is SurfaceView -> bindHolder(videoOutput.holder)
      else -> return Futures.immediateFailedFuture<Any>(
        IllegalArgumentException("Unsupported video output: ${videoOutput.javaClass.name}"),
      )
    }
    return Futures.immediateVoidFuture()
  }

  override fun handleClearVideoOutput(videoOutput: Any?): ListenableFuture<*> {
    unbindHolder()
    host.detachSurface()
    return Futures.immediateVoidFuture()
  }

  // ------------------------------------------------------------------
  // Internals
  // ------------------------------------------------------------------

  private fun bindHolder(holder: SurfaceHolder) {
    unbindHolder()
    boundHolder = holder
    holder.addCallback(holderCallback)
    holder.surface?.takeIf { it.isValid }?.let { host.attachSurface(it) }
  }

  private fun unbindHolder() {
    boundHolder?.removeCallback(holderCallback)
    boundHolder = null
  }

  private fun buildTracks(tracks: List<PlayerTrack>, generation: Long): Tracks {
    if (tracks == lastTrackSource && generation == lastTrackGeneration) return cachedTracks
    lastTrackSource = tracks
    lastTrackGeneration = generation
    val (built, kinds) = buildMedia3Tracks(tracks, generation)
    groupKinds = kinds
    cachedTracks = built
    // Rebind active overrides in the same generation when track metadata
    // refreshes (e.g. title updates) so TrackGroup equality churn never drops them.
    lastSelectionParameters = reconcileSelectionParameters(
      parameters = lastSelectionParameters,
      groupKinds = kinds,
      dropUnknownGroups = false,
    )
    return built
  }

  private fun reconcileConfirmedTrackSelections(
    tracks: List<PlayerTrack>,
    kinds: Iterable<TrackKind> = TrackKind.entries,
  ) {
    if (tracks.isEmpty()) return
    val currentSelections = effectiveTrackSelections(
      parameters = lastSelectionParameters,
      groupKinds = groupKinds,
      allowUnknownGroups = true,
    ).selections
    val contradictedKinds = mutableSetOf<TrackKind>()
    for (kind in kinds) {
      val observed = observedSelectedTrackId(tracks, kind)
      val pending = pendingTrackSelections[kind]
      if (pending != null) {
        if (pending.isSatisfiedBy(observed)) {
          pendingTrackSelections.remove(kind)
          continue
        }
        if (observed in pending.allowedIntermediateObservedIds) {
          // Pre-confirmation snapshot still reports the baseline or an expected
          // intermediate state from rapid sequential Media3 selections: keep waiting.
          continue
        }
        // Observed track moved outside all expected baseline/intermediate states
        // without matching target (e.g. external switch 1 -> 3 before 2 confirmed):
        // drop pending and reconcile.
        pendingTrackSelections.remove(kind)
      }
      val current = currentSelections[kind] ?: EffectiveTrackSelection.Auto
      val contradicted = when (current) {
        is EffectiveTrackSelection.Selected -> observed != current.formatId
        EffectiveTrackSelection.Disabled -> observed != null
        EffectiveTrackSelection.Auto -> false
      }
      if (contradicted) {
        contradictedKinds += kind
      }
    }
    if (contradictedKinds.isNotEmpty()) {
      lastSelectionParameters = clearKindsFromParameters(
        parameters = lastSelectionParameters,
        kinds = contradictedKinds,
        groupKinds = groupKinds,
      )
    }
  }

  private companion object {
    const val MEDIA_ITEM_UID = "mpv-media-item"
    const val SEEK_TOLERANCE_MS = 1500L
  }
}

private sealed interface EffectiveTrackSelection {
  data object Auto : EffectiveTrackSelection
  data object Disabled : EffectiveTrackSelection
  data class Selected(val formatId: String) : EffectiveTrackSelection
}

private data class PendingTrackSelection(
  val target: EffectiveTrackSelection,
  val allowedIntermediateObservedIds: Set<String?>,
  val priorParameters: TrackSelectionParameters,
)

private data class EffectiveSelectionResult(
  val selections: Map<TrackKind, EffectiveTrackSelection>,
  val unresolvedKinds: Set<TrackKind>,
)

private data class TrackSelectionUpdate(
  val intents: List<PlayerIntent.SelectTrack>,
  val unresolvedKinds: Set<TrackKind>,
  val stalePayload: Boolean = false,
)

private fun PlayerIntent.SelectTrack.toEffectiveTrackSelection(): EffectiveTrackSelection =
  when (formatId) {
    PlayerIntent.FORMAT_ID_AUTO -> EffectiveTrackSelection.Auto
    PlayerIntent.FORMAT_ID_DISABLED -> EffectiveTrackSelection.Disabled
    else -> EffectiveTrackSelection.Selected(formatId)
  }

private fun observedSelectedTrackId(tracks: List<PlayerTrack>, kind: TrackKind): String? =
  tracks.firstOrNull { it.kind == kind && it.isSelected }?.mpvId?.toString()

private fun EffectiveTrackSelection.isSatisfiedBy(observedId: String?): Boolean = when (this) {
  is EffectiveTrackSelection.Selected -> observedId == formatId
  EffectiveTrackSelection.Disabled -> observedId == null
  EffectiveTrackSelection.Auto -> false
}

private fun PendingTrackSelection.isSatisfiedBy(observedId: String?): Boolean = when (target) {
  is EffectiveTrackSelection.Selected -> observedId == target.formatId
  EffectiveTrackSelection.Disabled -> observedId == null
  EffectiveTrackSelection.Auto -> observedId !in allowedIntermediateObservedIds
}

@UnstableApi
internal fun buildMedia3Tracks(
  tracks: List<PlayerTrack>,
  generation: Long = 0L,
): Pair<Tracks, Map<TrackGroup, TrackKind>> {
  if (tracks.isEmpty()) return Tracks.EMPTY to emptyMap()
  val groups = mutableListOf<Tracks.Group>()
  val kinds = mutableMapOf<TrackGroup, TrackKind>()
  // Media3 forbids combining tracks with different languages, role flags, or
  // MIME types in one TrackGroup; give each distinct track its own TrackGroup.
  // Include generation in the TrackGroup id so identical track metadata on
  // consecutive episodes never produces equal TrackGroups across media changes.
  for (track in tracks) {
    val group = TrackGroup("g$generation-${track.kind.name}-${track.mpvId}", track.toMedia3Format())
    groups += Tracks.Group(
      group,
      /* adaptiveSupported= */ false,
      handledMedia3Support(1),
      booleanArrayOf(track.isSelected),
    )
    kinds[group] = track.kind
  }
  return Tracks(groups) to kinds
}

@UnstableApi
internal fun resolveTrackSelectionIntents(
  parameters: TrackSelectionParameters,
  previousParameters: TrackSelectionParameters,
  groupKinds: Map<TrackGroup, TrackKind>,
  currentGeneration: Long? = inferGeneration(groupKinds),
): List<PlayerIntent.SelectTrack> =
  resolveTrackSelectionUpdate(parameters, previousParameters, groupKinds, currentGeneration).intents

@UnstableApi
private fun resolveTrackSelectionUpdate(
  parameters: TrackSelectionParameters,
  previousParameters: TrackSelectionParameters,
  groupKinds: Map<TrackGroup, TrackKind>,
  currentGeneration: Long?,
): TrackSelectionUpdate {
  // If ANY override in the incoming payload carries a foreign generation prefix
  // (e.g. an older episode's TrackSelectionParameters replayed after transition),
  // ignore the entire stale payload so it cannot clear unrelated live selections.
  if (currentGeneration != null && hasForeignGenerationOverride(parameters, currentGeneration)) {
    return TrackSelectionUpdate(
      intents = emptyList(),
      unresolvedKinds = emptySet(),
      stalePayload = true,
    )
  }
  val previousResult = effectiveTrackSelections(
    parameters = previousParameters,
    groupKinds = groupKinds,
    allowUnknownGroups = true,
  )
  val nextResult = effectiveTrackSelections(
    parameters = parameters,
    groupKinds = groupKinds,
    allowUnknownGroups = false,
  )
  val intents = mutableListOf<PlayerIntent.SelectTrack>()
  for (kind in TrackKind.entries) {
    // An unresolved incoming override in the current generation (e.g. a track
    // that vanished from track-list) is not an explicit clear; keep prior state.
    if (kind in nextResult.unresolvedKinds) continue
    val previous = previousResult.selections[kind] ?: EffectiveTrackSelection.Auto
    val next = nextResult.selections[kind] ?: EffectiveTrackSelection.Auto
    if (next == previous) continue
    val formatId = when (next) {
      EffectiveTrackSelection.Auto -> PlayerIntent.FORMAT_ID_AUTO
      EffectiveTrackSelection.Disabled -> PlayerIntent.FORMAT_ID_DISABLED
      is EffectiveTrackSelection.Selected -> next.formatId
    }
    intents += PlayerIntent.SelectTrack(kind, formatId)
  }
  return TrackSelectionUpdate(intents = intents, unresolvedKinds = nextResult.unresolvedKinds)
}

@UnstableApi
private fun inferGeneration(groupKinds: Map<TrackGroup, TrackKind>): Long? =
  groupKinds.keys.firstNotNullOfOrNull { parseGenerationAndLiveId(it.id)?.first }

@UnstableApi
private fun hasForeignGenerationOverride(
  parameters: TrackSelectionParameters,
  currentGeneration: Long,
): Boolean {
  for (group in parameters.overrides.keys) {
    val generation = parseGenerationAndLiveId(group.id)?.first ?: continue
    if (generation != currentGeneration) return true
  }
  return false
}

private fun parseGenerationAndLiveId(groupId: String): Pair<Long, String>? {
  // Check MediaSessionStub's "<base36>-<liveGroupId>" form first so a base-36
  // counter that happens to start with 'g' (e.g. "g1-g2-AUDIO-1") parses gen 2.
  val firstDash = groupId.indexOf('-')
  if (firstDash > 0 && isBase36Token(groupId, 0, firstDash)) {
    val suffix = groupId.substring(firstDash + 1)
    parseDirectLiveGroupGeneration(suffix)?.let { generation -> return generation to suffix }
  }
  parseDirectLiveGroupGeneration(groupId)?.let { generation -> return generation to groupId }
  return null
}

private fun parseDirectLiveGroupGeneration(id: String): Long? {
  if (!id.startsWith('g')) return null
  val firstDash = id.indexOf('-')
  if (firstDash <= 1) return null
  val generation = id.substring(1, firstDash).toLongOrNull() ?: return null
  val secondDash = id.indexOf('-', firstDash + 1)
  if (secondDash <= firstDash + 1) return null
  val kindName = id.substring(firstDash + 1, secondDash)
  if (kindName != "VIDEO" && kindName != "AUDIO" && kindName != "SUBTITLE") return null
  val mpvId = id.substring(secondDash + 1)
  if (mpvId.isEmpty() || !mpvId.all { it in '0'..'9' }) return null
  return generation
}

private fun isBase36Token(text: String, start: Int, end: Int): Boolean {
  if (end <= start) return false
  for (i in start until end) {
    val c = text[i]
    if (c !in '0'..'9' && c !in 'a'..'z') return false
  }
  return true
}

@UnstableApi
private fun resolveLiveGroup(
  incomingGroup: TrackGroup,
  groupKinds: Map<TrackGroup, TrackKind>,
  groupsById: Map<String, TrackGroup>,
): TrackGroup? {
  if (incomingGroup in groupKinds) return incomingGroup
  groupsById[incomingGroup.id]?.let { return it }
  // Media3 MediaSessionStub prefixes controller-facing TrackGroup IDs with
  // Util.intToStringMaxRadix(n) + "-" + liveGroupId (base-36 digits [0-9a-z],
  // e.g. "2-g1-SUBTITLE-1" or "a-g1-SUBTITLE-1"). Match that prefix strictly
  // against current generation IDs so cross-generation IDs can never collide.
  parseGenerationAndLiveId(incomingGroup.id)?.let { (_, liveId) ->
    return groupsById[liveId]
  }
  val dash = incomingGroup.id.indexOf('-')
  if (dash > 0 && isBase36Token(incomingGroup.id, 0, dash)) {
    return groupsById[incomingGroup.id.substring(dash + 1)]
  }
  return null
}

@UnstableApi
private fun effectiveTrackSelections(
  parameters: TrackSelectionParameters,
  groupKinds: Map<TrackGroup, TrackKind>,
  allowUnknownGroups: Boolean,
): EffectiveSelectionResult {
  val selections = mutableMapOf<TrackKind, EffectiveTrackSelection>()
  // Per Media3's TrackSelectionParameters contract, disabledTrackTypes takes
  // precedence over any TrackSelectionOverride targeting the same track kind.
  val disabledKinds = buildSet {
    for (disabledType in parameters.disabledTrackTypes) {
      media3TrackKind(disabledType)?.let(::add)
    }
  }
  for (kind in disabledKinds) {
    selections[kind] = EffectiveTrackSelection.Disabled
  }

  fun applyOverride(
    group: TrackGroup,
    kind: TrackKind,
    selectionOverride: TrackSelectionOverride,
  ) {
    if (kind in disabledKinds) return
    if (selectionOverride.trackIndices.isEmpty()) {
      selections.putIfAbsent(kind, EffectiveTrackSelection.Disabled)
      return
    }
    val trackIndex = selectionOverride.trackIndices[0]
    if (trackIndex !in 0 until group.length) return
    val formatId = group.getFormat(trackIndex).id ?: return
    if (selections[kind] !is EffectiveTrackSelection.Selected) {
      selections[kind] = EffectiveTrackSelection.Selected(formatId)
    }
  }

  val groupsById = HashMap<String, TrackGroup>(groupKinds.size)
  for (group in groupKinds.keys) {
    groupsById[group.id] = group
  }

  val resolvedOverridesByLiveGroup = HashMap<TrackGroup, MutableList<TrackSelectionOverride>>()
  val unresolvedOverrides = mutableListOf<Pair<TrackGroup, TrackSelectionOverride>>()
  for ((incomingGroup, selectionOverride) in parameters.overrides) {
    val liveGroup = resolveLiveGroup(incomingGroup, groupKinds, groupsById)
    if (liveGroup != null) {
      if (incomingGroup == liveGroup) {
        resolvedOverridesByLiveGroup[liveGroup] = mutableListOf(selectionOverride)
      } else if (liveGroup !in parameters.overrides) {
        resolvedOverridesByLiveGroup.getOrPut(liveGroup) { mutableListOf() } += selectionOverride
      }
    } else {
      unresolvedOverrides += incomingGroup to selectionOverride
    }
  }

  // Visit current groups in track order so multiple overrides for the same
  // TrackKind resolve deterministically instead of depending on HashMap order.
  for ((liveGroup, kind) in groupKinds) {
    val matching = resolvedOverridesByLiveGroup[liveGroup] ?: continue
    for (selectionOverride in matching) {
      applyOverride(liveGroup, kind, selectionOverride)
    }
  }

  val unresolvedKinds = mutableSetOf<TrackKind>()
  for ((group, selectionOverride) in unresolvedOverrides) {
    val kind = media3TrackKind(group.type) ?: continue
    if (allowUnknownGroups) {
      applyOverride(group, kind, selectionOverride)
    } else if (kind !in selections) {
      unresolvedKinds += kind
    }
  }

  return EffectiveSelectionResult(selections = selections, unresolvedKinds = unresolvedKinds)
}

@UnstableApi
internal fun reconcileSelectionParameters(
  parameters: TrackSelectionParameters,
  groupKinds: Map<TrackGroup, TrackKind>,
  dropUnknownGroups: Boolean,
): TrackSelectionParameters {
  if (parameters.overrides.isEmpty()) return parameters
  val groupsById = HashMap<String, TrackGroup>(groupKinds.size)
  for (group in groupKinds.keys) {
    groupsById[group.id] = group
  }
  var changed = false
  val builder = parameters.buildUpon()
  val reboundIndicesByGroup = LinkedHashMap<TrackGroup, List<Int>>()
  for ((incomingGroup, selectionOverride) in parameters.overrides) {
    if (incomingGroup in groupKinds) continue
    val refreshedGroup = resolveLiveGroup(incomingGroup, groupKinds, groupsById)
    if (refreshedGroup != null) {
      changed = true
      builder.clearOverride(incomingGroup)
      if (refreshedGroup !in parameters.overrides) {
        val validIndices = selectionOverride.trackIndices.filter { it in 0 until refreshedGroup.length }
        val existing = reboundIndicesByGroup[refreshedGroup]
        if (existing == null || (existing.isEmpty() && validIndices.isNotEmpty())) {
          reboundIndicesByGroup[refreshedGroup] = validIndices
        }
      }
    } else if (dropUnknownGroups) {
      changed = true
      builder.clearOverride(incomingGroup)
    }
  }
  for ((refreshedGroup, validIndices) in reboundIndicesByGroup) {
    builder.addOverride(TrackSelectionOverride(refreshedGroup, validIndices))
  }
  return if (changed) builder.build() else parameters
}

@UnstableApi
private fun restoreKindsFromPrevious(
  candidate: TrackSelectionParameters,
  previous: TrackSelectionParameters,
  kinds: Set<TrackKind>,
  groupKinds: Map<TrackGroup, TrackKind>,
): TrackSelectionParameters {
  if (kinds.isEmpty()) return candidate
  val reconciledPrevious = reconcileSelectionParameters(
    parameters = previous,
    groupKinds = groupKinds,
    dropUnknownGroups = false,
  )
  val builder = candidate.buildUpon()
  for (kind in kinds) {
    val trackType = kind.toMedia3TrackType()
    builder.clearOverridesOfType(trackType)
    builder.setTrackTypeDisabled(trackType, trackType in reconciledPrevious.disabledTrackTypes)
  }
  for (group in candidate.overrides.keys) {
    val overrideKind = groupKinds[group] ?: media3TrackKind(group.type)
    if (overrideKind in kinds) {
      builder.clearOverride(group)
    }
  }
  for ((group, selectionOverride) in reconciledPrevious.overrides) {
    val overrideKind = groupKinds[group] ?: media3TrackKind(group.type)
    if (overrideKind in kinds) {
      builder.addOverride(selectionOverride)
    }
  }
  return builder.build()
}

@UnstableApi
private fun clearKindsFromParameters(
  parameters: TrackSelectionParameters,
  kinds: Set<TrackKind>,
  groupKinds: Map<TrackGroup, TrackKind>,
): TrackSelectionParameters {
  if (kinds.isEmpty()) return parameters
  val builder = parameters.buildUpon()
  for (kind in kinds) {
    val trackType = kind.toMedia3TrackType()
    builder.clearOverridesOfType(trackType)
    builder.setTrackTypeDisabled(trackType, false)
  }
  for (group in parameters.overrides.keys) {
    val overrideKind = groupKinds[group] ?: media3TrackKind(group.type)
    if (overrideKind in kinds) {
      builder.clearOverride(group)
    }
  }
  return builder.build()
}

// Preserve Media3's IntDef across Kotlin's dynamically constructed array boundary.
@C.FormatSupport
private fun handledMedia3Support(count: Int): IntArray = IntArray(count) { C.FORMAT_HANDLED }

private fun media3TrackKind(trackType: Int): TrackKind? = when (trackType) {
  C.TRACK_TYPE_VIDEO -> TrackKind.VIDEO
  C.TRACK_TYPE_AUDIO -> TrackKind.AUDIO
  C.TRACK_TYPE_TEXT -> TrackKind.SUBTITLE
  else -> null
}

private fun TrackKind.toMedia3TrackType(): @C.TrackType Int = when (this) {
  TrackKind.VIDEO -> C.TRACK_TYPE_VIDEO
  TrackKind.AUDIO -> C.TRACK_TYPE_AUDIO
  TrackKind.SUBTITLE -> C.TRACK_TYPE_TEXT
}

private fun PlayerTrack.toMedia3Format(): Format = Format.Builder()
  .setId(mpvId.toString())
  .setLabel(title ?: language ?: "${kind.name.lowercase()} $mpvId")
  .setLanguage(language)
  .setSelectionFlags(
    (if (isDefault) C.SELECTION_FLAG_DEFAULT else 0) or
      (if (isForced) C.SELECTION_FLAG_FORCED else 0),
  )
  .setSampleMimeType(media3SampleMimeType(kind, codec))
  .build()

private fun media3SampleMimeType(kind: TrackKind, codec: String?): String = when (kind) {
  TrackKind.VIDEO -> when (codec) {
    "h264", "avc", "avc1" -> MimeTypes.VIDEO_H264
    "hevc", "h265", "hvc1", "hev1" -> MimeTypes.VIDEO_H265
    "av1", "av01" -> MimeTypes.VIDEO_AV1
    "vp9" -> MimeTypes.VIDEO_VP9
    "vp8" -> MimeTypes.VIDEO_VP8
    "mpeg2video", "mpeg2" -> MimeTypes.VIDEO_MPEG2
    else -> MimeTypes.VIDEO_UNKNOWN
  }
  TrackKind.AUDIO -> when (codec) {
    "aac" -> MimeTypes.AUDIO_AAC
    "ac3" -> MimeTypes.AUDIO_AC3
    "eac3", "ec-3" -> MimeTypes.AUDIO_E_AC3
    "truehd" -> MimeTypes.AUDIO_TRUEHD
    "dts" -> MimeTypes.AUDIO_DTS
    "flac" -> MimeTypes.AUDIO_FLAC
    "opus" -> MimeTypes.AUDIO_OPUS
    "mp3", "mp3float" -> MimeTypes.AUDIO_MPEG
    "vorbis" -> MimeTypes.AUDIO_VORBIS
    else -> MimeTypes.AUDIO_UNKNOWN
  }
  TrackKind.SUBTITLE -> when (codec) {
    "ass", "ssa" -> MimeTypes.TEXT_SSA
    "srt", "subrip" -> MimeTypes.APPLICATION_SUBRIP
    "webvtt", "vtt" -> MimeTypes.TEXT_VTT
    "pgs", "hdmv_pgs_subtitle" -> MimeTypes.APPLICATION_PGS
    "dvd_subtitle", "vobsub" -> MimeTypes.APPLICATION_VOBSUB
    else -> MimeTypes.TEXT_UNKNOWN
  }
}

/**
 * Total buffered duration is the buffered range ahead of the current
 * position — never the absolute buffered end position, and never negative or
 * unset. Unknown buffering reports zero.
 */
@UnstableApi
internal fun totalBufferedDuration(
  position: SimpleBasePlayer.PositionSupplier,
  bufferedEndMs: Long?,
): SimpleBasePlayer.PositionSupplier =
  bufferedEndMs?.let { end ->
    SimpleBasePlayer.PositionSupplier { (end - position.get()).coerceAtLeast(0L) }
  } ?: SimpleBasePlayer.PositionSupplier.ZERO
