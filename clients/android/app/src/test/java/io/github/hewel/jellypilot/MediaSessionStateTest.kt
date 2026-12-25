package io.github.hewel.jellypilot

import android.app.Application
import android.os.Looper
import android.view.Surface
import androidx.media3.common.C
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import io.github.hewel.jellypilot.player.*
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper

/** MediaSession observes the adapter's public Player API, including asynchronous revocation. */
@UnstableApi
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class MediaSessionStateTest {
  @Test fun acceptedPlayIsReconciledWhenAdmissionIsRevoked() = withPlayer { host, player ->
    player.play()
    assertTrue(player.playWhenReady)
    host.publish(host.snapshot.copy(admissionEligible = false))
    assertFalse(player.playWhenReady)
    host.publish(host.snapshot.copy(admissionEligible = true))
    assertFalse("restoring eligibility must not revive the revoked intent", player.playWhenReady)
  }

  @Test fun pendingPlayAndSeekDoNotCarryIntoAnotherEpisode() = withPlayer { host, player ->
    player.play()
    player.seekTo(60_000)
    assertEquals(60_000, player.currentPosition)
    host.publish(host.snapshot.copy(generation = 2, mediaId = "episode-two", positionSeconds = 3.0))
    assertFalse(player.playWhenReady)
    assertEquals(3_000, player.currentPosition)
  }

  @Test fun terminalFailureClearsUnconfirmedTransportState() = withPlayer { host, player ->
    player.play()
    player.seekTo(60_000)
    host.publish(host.snapshot.copy(status = PlayerStatus.IDLE, positionSeconds = 0.0,
      error = PlayerError.PlaybackFailed("episode-one", "fixture failure")))
    assertFalse(player.playWhenReady)
    assertEquals(Player.STATE_IDLE, player.playbackState)
    assertEquals(0, player.currentPosition)
    assertNotNull(player.playerError)
  }

  @Test fun rejectedSeekImmediatelyRetainsObservedPosition() = withPlayer(accepted = false) { _, player ->
    player.seekTo(60_000)
    assertEquals(10_000, player.currentPosition)
  }

  @Test fun unavailableSeekAndVolumeCapabilitiesAreNotAdvertisedToSystemControls() = withPlayer { host, player ->
    assertTrue(player.availableCommands.contains(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM))
    assertTrue(player.availableCommands.contains(Player.COMMAND_SET_VOLUME))
    host.publish(host.snapshot.copy(seekable = false, volumeAvailable = false))
    assertFalse(player.availableCommands.contains(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM))
    assertFalse(player.availableCommands.contains(Player.COMMAND_SEEK_BACK))
    assertFalse(player.availableCommands.contains(Player.COMMAND_SEEK_FORWARD))
    assertFalse(player.availableCommands.contains(Player.COMMAND_SET_VOLUME))
    assertFalse(player.isCurrentMediaItemSeekable)
  }

  @Test fun trackSelectionParametersResetAcrossGenerationSwitchAndIdle() {
    val recorded = mutableListOf<PlayerIntent>()
    val episodeOneTracks = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
    )
    val episodeTwoTracks = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "French", "fra", "ac3", true, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "Spanish", "spa", "ass", false, false, false, false),
    )

    withPlayer(onIntent = { recorded += it }) { host, player ->
      host.publish(host.snapshot.copy(tracks = episodeOneTracks))
      val ep1Audio2 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup

      val ep1Selection = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(ep1Audio2, 0))
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      player.trackSelectionParameters = ep1Selection
      ShadowLooper.idleMainLooper()
      assertEquals(ep1Selection, player.trackSelectionParameters)
      assertEquals(
        listOf(
          PlayerIntent.SelectTrack(TrackKind.AUDIO, "2"),
          PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED),
        ),
        recorded,
      )
      recorded.clear()

      // Moving to the next generation clears prior overrides/disables and track cache.
      host.publish(
        host.snapshot.copy(
          generation = 2,
          mediaId = "episode-two",
          tracks = episodeTwoTracks,
        ),
      )
      assertEquals(TrackSelectionParameters.DEFAULT, player.trackSelectionParameters)

      // Applying episode 1's stale TrackGroup override on episode 2 emits no intent.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(ep1Audio2, 0))
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(emptyList<PlayerIntent>(), recorded)
      assertEquals(TrackSelectionParameters.DEFAULT, player.trackSelectionParameters)

      // Selecting episode 2's subtitle emits only the subtitle selection (no leaked audio intent).
      val ep2Sub1 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_TEXT && it.getTrackFormat(0).id == "1"
      }.mediaTrackGroup
      val ep2Selection = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(ep2Sub1, 0))
        .build()
      player.trackSelectionParameters = ep2Selection
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, "1")), recorded)
      recorded.clear()

      // Transitioning to IDLE also resets track selection parameters and cached tracks.
      host.publish(host.snapshot.copy(status = PlayerStatus.IDLE, tracks = emptyList()))
      assertEquals(TrackSelectionParameters.DEFAULT, player.trackSelectionParameters)
      assertEquals(Tracks.EMPTY, player.currentTracks)

      // Reloading after IDLE starts clean without leaking the prior subtitle override.
      host.publish(host.snapshot.copy(status = PlayerStatus.READY, tracks = episodeTwoTracks))
      assertEquals(TrackSelectionParameters.DEFAULT, player.trackSelectionParameters)
      val ep2Audio1 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "1"
      }.mediaTrackGroup
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(ep2Audio1, 0))
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "1")), recorded)
    }
  }

  private fun withPlayer(
    accepted: Boolean = true,
    onIntent: (PlayerIntent) -> Unit = {},
    test: (SnapshotHost, MpvMedia3Player) -> Unit,
  ) {
    val host = SnapshotHost()
    val player = MpvMedia3Player(host, Looper.getMainLooper(), object : PlayerIntentHandler {
      override fun onPlayerIntent(intent: PlayerIntent): Boolean {
        onIntent(intent)
        return accepted
      }
    })
    ShadowLooper.idleMainLooper()
    try { test(host, player) } finally { player.release(); ShadowLooper.idleMainLooper() }
  }

  private class SnapshotHost : PlayerHost {
    private val listeners = mutableListOf<PlayerHost.Listener>()
    override var snapshot = PlayerSnapshot(status = PlayerStatus.READY, mediaId = "episode-one",
      generation = 1, positionSeconds = 10.0, durationSeconds = 120.0, seekable = true, volumeAvailable = true)
      private set
    fun publish(value: PlayerSnapshot) {
      snapshot = value
      listeners.toList().forEach { it.onSnapshot(value) }
      ShadowLooper.idleMainLooper()
    }
    override fun addListener(listener: PlayerHost.Listener) { listeners += listener; listener.onSnapshot(snapshot) }
    override fun removeListener(listener: PlayerHost.Listener) { listeners -= listener }
    override fun release() = Unit
    override fun setAdmissionEligible(eligible: Boolean) = error("business layer owns admission")
    override fun load(request: MediaLoad) = error("business layer owns playback")
    override fun play() = error("business layer owns playback")
    override fun pause() = error("business layer owns playback")
    override fun seekTo(positionSeconds: Double) = error("business layer owns playback")
    override fun stop(preserveSessionSettings: Boolean) = error("business layer owns playback")
    override fun setVolume(percent: Int) = error("business layer owns playback")
    override fun setMuted(muted: Boolean) = error("business layer owns playback")
    override fun setSpeed(speed: Double) = error("business layer owns playback")
    override fun setPictureBrightness(percent: Int) = error("business layer owns playback")
    override fun setSubtitleSize(generation: Long, percent: Int) = error("business layer owns playback")
    override fun setSubtitleTiming(context: SubtitleTimingContext, offsetTenths: Int): Boolean = false
    override fun selectTrack(kind: TrackKind, mpvId: Int) = error("business layer owns playback")
    override fun setSurfaceSize(width: Int, height: Int) = Unit
    override fun attachSurface(surface: Surface) = Unit
    override fun detachSurface() = Unit
  }
}
