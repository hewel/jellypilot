package io.github.hewel.jellypilot

import android.app.Application
import android.os.Looper
import android.view.Surface
import androidx.media3.common.C
import androidx.media3.common.Player
import androidx.media3.common.TrackGroup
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

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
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

  @Test fun staleOverrideWithIdenticalMetadataDoesNotTargetNextGeneration() {
    val recorded = mutableListOf<PlayerIntent>()
    val identicalTracks = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
    )

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = identicalTracks))
      val ep1Audio2 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup
      val ep1Selection = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(ep1Audio2, 0))
        .build()
      player.trackSelectionParameters = ep1Selection
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")), recorded)
      recorded.clear()

      // Episode 2 has 100% identical track metadata, but a new generation.
      host.publish(
        host.snapshot.copy(
          generation = 2,
          mediaId = "episode-two",
          tracks = identicalTracks,
        ),
      )
      assertEquals(TrackSelectionParameters.DEFAULT, player.trackSelectionParameters)
      val ep2Audio2 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup
      assertNotEquals(ep1Audio2, ep2Audio2)
      assertNotEquals(ep1Audio2.id, ep2Audio2.id)
      assertEquals("2", ep2Audio2.getFormat(0).id)

      // Applying episode 1's override on episode 2 must be ignored.
      player.trackSelectionParameters = ep1Selection
      ShadowLooper.idleMainLooper()
      assertEquals(emptyList<PlayerIntent>(), recorded)
      assertEquals(TrackSelectionParameters.DEFAULT, player.trackSelectionParameters)

      // Selecting episode 2's own TrackGroup succeeds.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(ep2Audio2, 0))
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")), recorded)
    }
  }

  @Test fun sameGenerationTrackMetadataRefreshPreservesSubtitleOverrideOnAudioChange() {
    val recorded = mutableListOf<PlayerIntent>()
    val initialTracks = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
    )
    val refreshedTracks = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(1, TrackKind.SUBTITLE, "English CC", "eng", "subrip", true, false, false, true),
    )

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = initialTracks))
      val sub1Initial = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_TEXT && it.getTrackFormat(0).id == "1"
      }.mediaTrackGroup
      val selectSub1 = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(sub1Initial, 0))
        .build()
      player.trackSelectionParameters = selectSub1
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, "1")), recorded)
      recorded.clear()

      // Refresh subtitle 1 title ("English" -> "English CC") in the same generation.
      host.publish(host.snapshot.copy(generation = 1, tracks = refreshedTracks))
      val sub1Refreshed = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_TEXT && it.getTrackFormat(0).id == "1"
      }.mediaTrackGroup
      val audio2Refreshed = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup
      assertNotEquals(sub1Initial, sub1Refreshed)
      assertEquals(sub1Initial.id, sub1Refreshed.id)
      assertTrue(
        "active subtitle override should rebind to the refreshed TrackGroup",
        sub1Refreshed in player.trackSelectionParameters.overrides,
      )

      // Change only audio while building from the pre-refresh parameters:
      // must emit ONLY AUDIO -> 2, never SUBTITLE -> auto.
      player.trackSelectionParameters = selectSub1.buildUpon()
        .setOverrideForType(TrackSelectionOverride(audio2Refreshed, 0))
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")), recorded)
      assertTrue(sub1Refreshed in player.trackSelectionParameters.overrides)
      assertTrue(audio2Refreshed in player.trackSelectionParameters.overrides)
      recorded.clear()

      // MediaSession-prefixed controller TrackGroup ID ("2-g1-SUBTITLE-1")
      // across the metadata refresh must also resolve without emitting SUBTITLE -> auto.
      val prefixedSub1Initial = TrackGroup("2-${sub1Initial.id}", sub1Initial.getFormat(0))
      val audio1Refreshed = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "1"
      }.mediaTrackGroup
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(prefixedSub1Initial, 0))
        .setOverrideForType(TrackSelectionOverride(audio1Refreshed, 0))
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "1")), recorded)
      assertTrue(sub1Refreshed in player.trackSelectionParameters.overrides)
      assertTrue(audio1Refreshed in player.trackSelectionParameters.overrides)
    }
  }

  @Test fun unresolvedStaleOverridePreservesActiveSelectionWhileExplicitClearEmitsAuto() {
    val recorded = mutableListOf<PlayerIntent>()
    val tracks = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
    )

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = tracks))
      val ep1Audio1 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "1"
      }.mediaTrackGroup

      host.publish(host.snapshot.copy(generation = 2, mediaId = "episode-two", tracks = tracks))
      val ep2Audio2 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup
      val ep2Sub1 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_TEXT && it.getTrackFormat(0).id == "1"
      }.mediaTrackGroup

      // Select BOTH episode 2 audio 2 and episode 2 subtitle 1.
      val withAudio2AndSub1 = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(ep2Audio2, 0))
        .setOverrideForType(TrackSelectionOverride(ep2Sub1, 0))
        .build()
      player.trackSelectionParameters = withAudio2AndSub1
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(
          PlayerIntent.SelectTrack(TrackKind.AUDIO, "2"),
          PlayerIntent.SelectTrack(TrackKind.SUBTITLE, "1"),
        ),
        recorded,
      )
      recorded.clear()

      // Replaying episode 1's audio-only parameters (unprefixed or MediaSession-prefixed)
      // must ignore the entire stale payload: 0 intents, and BOTH ep2 audio & subtitle stay intact.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(ep1Audio1, 0))
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(emptyList<PlayerIntent>(), recorded)
      assertTrue(ep2Audio2 in player.trackSelectionParameters.overrides)
      assertTrue(ep2Sub1 in player.trackSelectionParameters.overrides)
      assertFalse(ep1Audio1 in player.trackSelectionParameters.overrides)

      val prefixedEp1Audio1 = TrackGroup("a-${ep1Audio1.id}", ep1Audio1.getFormat(0))
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(prefixedEp1Audio1, 0))
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(emptyList<PlayerIntent>(), recorded)
      assertTrue(ep2Audio2 in player.trackSelectionParameters.overrides)
      assertTrue(ep2Sub1 in player.trackSelectionParameters.overrides)

      // Confirm ep2 selections via host ack, then remove sub1 from tracks and resubmit: 0 intents.
      host.applyTrack(
        tracks = listOf(
          PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, false),
          PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, true),
          PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
        ),
        kind = TrackKind.AUDIO,
        mpvId = 2,
      )
      host.applyTrack(
        tracks = listOf(
          PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, false),
          PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, true),
          PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
        ),
        kind = TrackKind.SUBTITLE,
        mpvId = 1,
      )
      host.publish(
        host.snapshot.copy(
          generation = 2,
          mediaId = "episode-two",
          tracks = listOf(
            PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, false),
            PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, true),
          ),
        ),
      )
      player.trackSelectionParameters = withAudio2AndSub1
      ShadowLooper.idleMainLooper()
      assertEquals(emptyList<PlayerIntent>(), recorded)

      // Explicit clear (DEFAULT) still emits AUTO for active audio selection.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, PlayerIntent.FORMAT_ID_AUTO)), recorded)
    }
  }

  @Test fun supersededPendingTrackSelectionReconcilesSoMedia3CanRetry() {
    val recorded = mutableListOf<PlayerIntent>()
    val audio1Active = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(3, TrackKind.AUDIO, "French", "fra", "ac3", false, false, false, false),
    )
    val audio3Active = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, false),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(3, TrackKind.AUDIO, "French", "fra", "ac3", false, false, false, true),
    )

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = audio1Active))
      val audio2 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup
      val selectAudio2 = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(audio2, 0))
        .build()

      // Observed audio is 1; Media3 requests audio 2.
      player.trackSelectionParameters = selectAudio2
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")), recorded)
      recorded.clear()

      // Pre-confirmation snapshot still on baseline audio 1 keeps in-flight override intact.
      host.publish(host.snapshot.copy(generation = 1, positionSeconds = 11.0, tracks = audio1Active))
      assertTrue(audio2 in player.trackSelectionParameters.overrides)

      // External switch jumps 1 -> 3 as audio 2's host ack completes: queue drains and
      // reconciles against observed audio 3 so Media3 can retry audio 2 immediately.
      host.applyTrack(tracks = audio3Active, kind = TrackKind.AUDIO, mpvId = 2, positionSeconds = 12.0)
      assertFalse(audio2 in player.trackSelectionParameters.overrides)

      // Media3 requesting audio 2 again must emit SelectTrack(AUDIO, "2").
      player.trackSelectionParameters = selectAudio2
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")), recorded)
    }
  }

  @Test fun asyncCommandRejectedSelectTrackRevertsAutoRestoreSoRetryEmitsAuto() {
    val recorded = mutableListOf<PlayerIntent>()
    val subActive = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
    )
    val subOff = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, false),
    )

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = subActive))

      // Confirm subtitle disable via ordered host ack.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
        recorded,
      )
      recorded.clear()
      host.applyTrack(
        tracks = subOff,
        kind = TrackKind.SUBTITLE,
        mpvId = PlayerHost.TRACK_ID_NONE,
        positionSeconds = 11.0,
      )
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)

      // Re-enable subtitles (AUTO), receive a position-only snapshot with subtitles
      // still off, then receive async CommandRejected("selectTrack", COMMAND_FAILED).
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
        recorded,
      )
      assertFalse(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)
      recorded.clear()

      host.publish(host.snapshot.copy(generation = 1, positionSeconds = 12.0, tracks = subOff))
      host.emitEvent(
        PlayerEvent.CommandRejected("selectTrack", RejectionReason.COMMAND_FAILED, TrackKind.SUBTITLE),
      )
      assertTrue(
        "position-only snapshot must not clear in-flight AUTO before CommandRejected rolls it back",
        C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes,
      )

      // Retrying re-enable (DEFAULT) must emit SelectTrack(SUBTITLE, FORMAT_ID_AUTO) again.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
        recorded,
      )
    }
  }

  @Test fun rapidRoundTripTrackSelectionsStayIntactAcrossIntermediateObservationsAndAcks() {
    val recorded = mutableListOf<PlayerIntent>()
    val subOff = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, false),
      PlayerTrack(2, TrackKind.SUBTITLE, "French", "fra", "ass", false, false, false, false),
    )
    val sub2Active = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, false),
      PlayerTrack(2, TrackKind.SUBTITLE, "French", "fra", "ass", false, false, false, true),
    )

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = subOff))
      val sub2 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_TEXT && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup

      // Start from confirmed disabled: off -> req sub 2 -> req off before any host ack.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      ShadowLooper.idleMainLooper()
      host.applyTrack(tracks = subOff, kind = TrackKind.SUBTITLE, mpvId = PlayerHost.TRACK_ID_NONE)
      recorded.clear()

      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(sub2, 0))
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, "2")), recorded)
      recorded.clear()

      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
        recorded,
      )
      recorded.clear()

      // Position tick while still off must NOT prematurely drain the queue.
      host.publish(host.snapshot.copy(generation = 1, positionSeconds = 11.0, tracks = subOff))
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)

      // First command completes (observe sub 2 + Applied(2)): newer Disabled stays intact.
      host.applyTrack(tracks = sub2Active, kind = TrackKind.SUBTITLE, mpvId = 2, positionSeconds = 12.0)
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)

      // Second command completes (observe off + Applied(-1)): Disabled is now confirmed.
      host.applyTrack(
        tracks = subOff,
        kind = TrackKind.SUBTITLE,
        mpvId = PlayerHost.TRACK_ID_NONE,
        positionSeconds = 13.0,
      )
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)

      // Subsequent DEFAULT emits SelectTrack(SUBTITLE, FORMAT_ID_AUTO).
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
        recorded,
      )
    }
  }

  @Test fun overlappingTrackCommandsRollBackOnlyToPriorAppliedStateOnSecondRejection() {
    val recorded = mutableListOf<PlayerIntent>()
    val sub1Active = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
    )
    val subOff = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, false),
    )

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = sub1Active))
      val sub1 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_TEXT && it.getTrackFormat(0).id == "1"
      }.mediaTrackGroup

      // Confirm sub 1 selected.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(sub1, 0))
        .build()
      ShadowLooper.idleMainLooper()
      host.applyTrack(tracks = sub1Active, kind = TrackKind.SUBTITLE, mpvId = 1)
      recorded.clear()

      // Overlapping requests: req off, then req AUTO before off acks.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      ShadowLooper.idleMainLooper()
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(
          PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED),
          PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO),
        ),
        recorded,
      )
      recorded.clear()

      // First command (off) succeeds, then second command (AUTO) is rejected:
      // must roll back to Disabled (NOT sub 1 or DEFAULT).
      host.applyTrack(
        tracks = subOff,
        kind = TrackKind.SUBTITLE,
        mpvId = PlayerHost.TRACK_ID_NONE,
        positionSeconds = 11.0,
      )
      host.emitEvent(
        PlayerEvent.CommandRejected("selectTrack", RejectionReason.COMMAND_FAILED, TrackKind.SUBTITLE),
      )
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)
      assertFalse(sub1 in player.trackSelectionParameters.overrides)

      // Retrying DEFAULT must emit SelectTrack(SUBTITLE, FORMAT_ID_AUTO).
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
        recorded,
      )
    }
  }

  @Test fun scopedCommandRejectedSelectTrackRollsBackOnlyRejectedTrackKind() {
    val recorded = mutableListOf<PlayerIntent>()
    val audio1SubOff = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, false),
    )
    val audio2SubOff = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, false),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, false),
    )

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = audio1SubOff))
      val audio2 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup

      // Confirm subtitle disable first.
      player.trackSelectionParameters = TrackSelectionParameters.DEFAULT.buildUpon()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      ShadowLooper.idleMainLooper()
      host.applyTrack(tracks = audio1SubOff, kind = TrackKind.SUBTITLE, mpvId = PlayerHost.TRACK_ID_NONE)
      recorded.clear()

      // Issue BOTH audio 2 override AND subtitle AUTO restore concurrently.
      val audio2AndSubAuto = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(audio2, 0))
        .build()
      player.trackSelectionParameters = audio2AndSubAuto
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(
          PlayerIntent.SelectTrack(TrackKind.AUDIO, "2"),
          PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO),
        ),
        recorded,
      )
      recorded.clear()

      // Reject ONLY SUBTITLE with COMMAND_FAILED (and verify an unrelated non-idle
      // snapshot error neither crashes SimpleBasePlayer nor wipes pending AUDIO).
      host.emitEvent(
        PlayerEvent.CommandRejected("selectTrack", RejectionReason.COMMAND_FAILED, TrackKind.SUBTITLE),
      )
      host.publish(
        host.snapshot.copy(
          generation = 1,
          status = PlayerStatus.READY,
          tracks = audio1SubOff,
          error = PlayerError.CommandFailed("volume", "mpv rejected the value"),
        ),
      )
      assertNull(player.playerError)
      assertTrue(audio2 in player.trackSelectionParameters.overrides)
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)

      // Confirm audio 2 via TrackSelectionApplied(AUDIO, 2), then retry re-enabling subtitles:
      // only SUBTITLE -> AUTO emits.
      host.applyTrack(tracks = audio2SubOff, kind = TrackKind.AUDIO, mpvId = 2, positionSeconds = 11.0)
      assertTrue(audio2 in player.trackSelectionParameters.overrides)
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)

      player.trackSelectionParameters = audio2AndSubAuto
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
        recorded,
      )
    }
  }

  @Test fun confirmedExternalTrackChangeReconcilesParametersWithoutDroppingInFlightSelections() {
    val recorded = mutableListOf<PlayerIntent>()
    val audio1Active = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
    )
    val audio2Active = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, false),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
    )
    val audio2SubOff = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, false),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, true),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, false),
    )

    withPlayer(onIntent = { recorded += it; true }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = audio1Active))
      val audio2 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup
      val selectAudio2 = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(audio2, 0))
        .build()

      // (a) Media3 selects audio 2.
      player.trackSelectionParameters = selectAudio2
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")), recorded)
      recorded.clear()

      // (b) Intermediate snapshot still reports audio 1 before mpv confirmation:
      // in-flight override must NOT be discarded prematurely.
      host.publish(host.snapshot.copy(generation = 1, positionSeconds = 11.0, tracks = audio1Active))
      assertTrue(audio2 in player.trackSelectionParameters.overrides)

      // mpv confirms audio 2 via ordered TrackSelectionApplied.
      host.applyTrack(tracks = audio2Active, kind = TrackKind.AUDIO, mpvId = 2, positionSeconds = 12.0)
      assertTrue(audio2 in player.trackSelectionParameters.overrides)

      // External local UI / remote switches back to audio 1: confirmed override clears.
      host.publish(host.snapshot.copy(generation = 1, positionSeconds = 13.0, tracks = audio1Active))
      assertFalse(audio2 in player.trackSelectionParameters.overrides)

      // Media3 requests audio 2 again: MUST emit SelectTrack(AUDIO, "2").
      player.trackSelectionParameters = selectAudio2
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")), recorded)
      recorded.clear()
      host.applyTrack(tracks = audio2Active, kind = TrackKind.AUDIO, mpvId = 2, positionSeconds = 14.0)

      // (c) Media3 disables subtitles -> intermediate snapshot still shows sub 1 ->
      // mpv confirms sub off -> external snapshot re-enables sub 1 -> disabling again emits DISABLED.
      val disableSub = player.trackSelectionParameters.buildUpon()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      player.trackSelectionParameters = disableSub
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
        recorded,
      )
      recorded.clear()

      host.publish(host.snapshot.copy(generation = 1, positionSeconds = 15.0, tracks = audio2Active))
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)

      host.applyTrack(
        tracks = audio2SubOff,
        kind = TrackKind.SUBTITLE,
        mpvId = PlayerHost.TRACK_ID_NONE,
        positionSeconds = 16.0,
      )
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)

      host.publish(host.snapshot.copy(generation = 1, positionSeconds = 17.0, tracks = audio2Active))
      assertFalse(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)
      assertTrue(audio2 in player.trackSelectionParameters.overrides)

      player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
        recorded,
      )
      recorded.clear()

      // Async CommandRejected("selectTrack") rolls back the pending disable so retry works.
      host.emitEvent(
        PlayerEvent.CommandRejected("selectTrack", RejectionReason.NOT_READY, TrackKind.SUBTITLE),
      )
      assertFalse(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)
      player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
        recorded,
      )
    }
  }

  @Test fun rejectedTrackSelectionKeepsPriorStateSoIdenticalRetryEmitsIntent() {
    val recorded = mutableListOf<PlayerIntent>()
    var acceptIntent: (PlayerIntent) -> Boolean = { true }
    val tracks = listOf(
      PlayerTrack(1, TrackKind.AUDIO, "English", "eng", "aac", true, false, false, true),
      PlayerTrack(2, TrackKind.AUDIO, "Japanese", "jpn", "opus", false, false, false, false),
      PlayerTrack(1, TrackKind.SUBTITLE, "English", "eng", "subrip", true, false, false, true),
    )

    withPlayer(onIntent = { intent -> recorded += intent; acceptIntent(intent) }) { host, player ->
      host.publish(host.snapshot.copy(generation = 1, tracks = tracks))
      val audio1 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "1"
      }.mediaTrackGroup
      val audio2 = player.currentTracks.groups.first {
        it.type == C.TRACK_TYPE_AUDIO && it.getTrackFormat(0).id == "2"
      }.mediaTrackGroup

      val selectAudio1 = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(audio1, 0))
        .build()
      player.trackSelectionParameters = selectAudio1
      ShadowLooper.idleMainLooper()
      assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "1")), recorded)
      recorded.clear()

      // Reject SUBTITLE while accepting AUDIO on a combined update.
      acceptIntent = { it !is PlayerIntent.SelectTrack || it.kind != TrackKind.SUBTITLE }
      val audio2AndSubDisabled = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(audio2, 0))
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        .build()
      player.trackSelectionParameters = audio2AndSubDisabled
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(
          PlayerIntent.SelectTrack(TrackKind.AUDIO, "2"),
          PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED),
        ),
        recorded,
      )
      assertTrue(audio2 in player.trackSelectionParameters.overrides)
      assertFalse(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)
      recorded.clear()

      // Retrying the identical parameters once accepted emits ONLY the rejected subtitle change.
      acceptIntent = { true }
      player.trackSelectionParameters = audio2AndSubDisabled
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
        recorded,
      )
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)
      recorded.clear()

      // Rejecting a Disabled -> Auto restore leaves SUBTITLE disabled so retrying succeeds.
      acceptIntent = { false }
      val reenableSub = audio2AndSubDisabled.buildUpon()
        .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
        .build()
      player.trackSelectionParameters = reenableSub
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
        recorded,
      )
      assertTrue(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)
      recorded.clear()

      acceptIntent = { true }
      player.trackSelectionParameters = reenableSub
      ShadowLooper.idleMainLooper()
      assertEquals(
        listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
        recorded,
      )
      assertFalse(C.TRACK_TYPE_TEXT in player.trackSelectionParameters.disabledTrackTypes)
    }
  }

  private fun withPlayer(
    accepted: Boolean = true,
    onIntent: (PlayerIntent) -> Boolean = { accepted },
    test: (SnapshotHost, MpvMedia3Player) -> Unit,
  ) {
    val host = SnapshotHost()
    val player = MpvMedia3Player(host, Looper.getMainLooper(), object : PlayerIntentHandler {
      override fun onPlayerIntent(intent: PlayerIntent): Boolean = onIntent(intent)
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
    fun emitEvent(event: PlayerEvent) {
      listeners.toList().forEach { it.onEvent(event) }
      ShadowLooper.idleMainLooper()
    }
    fun applyTrack(
      tracks: List<PlayerTrack>,
      kind: TrackKind,
      mpvId: Int,
      positionSeconds: Double = snapshot.positionSeconds,
    ) {
      publish(snapshot.copy(tracks = tracks, positionSeconds = positionSeconds))
      emitEvent(PlayerEvent.TrackSelectionApplied(kind, mpvId))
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
