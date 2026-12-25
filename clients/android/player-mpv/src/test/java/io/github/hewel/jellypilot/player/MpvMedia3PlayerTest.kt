package io.github.hewel.jellypilot.player

import androidx.media3.common.C
import androidx.media3.common.MimeTypes
import androidx.media3.common.TrackGroup
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.util.UnstableApi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

@UnstableApi
class MpvMedia3PlayerTest {

  private fun track(
    id: Int,
    kind: TrackKind,
    title: String? = null,
    language: String? = null,
    codec: String? = null,
    isSelected: Boolean = false,
  ) = PlayerTrack(
    mpvId = id,
    kind = kind,
    title = title,
    language = language,
    codec = codec,
    isDefault = false,
    isForced = false,
    isExternal = false,
    isSelected = isSelected,
  )

  @Test
  fun buildMedia3Tracks_splitsHeterogeneousTracksIntoSeparateGroups() {
    val tracks = listOf(
      track(1, TrackKind.AUDIO, language = "eng", codec = "truehd", isSelected = true),
      track(2, TrackKind.AUDIO, language = "jpn", codec = "aac", isSelected = false),
      track(1, TrackKind.SUBTITLE, language = "eng", codec = "subrip", isSelected = true),
      track(2, TrackKind.SUBTITLE, language = "fre", codec = "ass", isSelected = false),
    )

    val (built, kinds) = buildMedia3Tracks(tracks)

    assertEquals(4, built.groups.size)
    assertEquals(4, kinds.size)
    assertTrue(built.groups[0].isTrackSelected(0))
    assertEquals("1", built.groups[0].getTrackFormat(0).id)
    assertEquals("2", built.groups[1].getTrackFormat(0).id)
  }

  @Test
  fun resolveTrackSelectionIntents_switchingTrackGroupsDoesNotEmitSpuriousAuto() {
    val (_, kinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, language = "eng", codec = "aac", isSelected = true),
        track(2, TrackKind.AUDIO, language = "jpn", codec = "opus", isSelected = false),
      ),
    )
    val groups = kinds.keys.toList()
    val groupA = groups[0]
    val groupB = groups[1]

    val selectA = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(groupA, 0))
      .build()
    val selectB = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(groupB, 0))
      .build()

    val first = resolveTrackSelectionIntents(selectA, TrackSelectionParameters.DEFAULT, kinds)
    assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "1")), first)

    val second = resolveTrackSelectionIntents(selectB, selectA, kinds)
    assertEquals(listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")), second)
  }

  @Test
  fun resolveTrackSelectionIntents_clearingOverrideReturnsToAutoAndDisablingSuppressesAuto() {
    val (_, kinds) = buildMedia3Tracks(
      listOf(track(1, TrackKind.SUBTITLE, language = "eng", codec = "subrip", isSelected = true)),
    )
    val group = kinds.keys.single()
    val selected = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(group, 0))
      .build()

    val cleared = resolveTrackSelectionIntents(TrackSelectionParameters.DEFAULT, selected, kinds)
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
      cleared,
    )

    val disabled = TrackSelectionParameters.DEFAULT.buildUpon()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
      .build()
    val disabledIntents = resolveTrackSelectionIntents(disabled, selected, kinds)
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
      disabledIntents,
    )
  }

  @Test
  fun resolveTrackSelectionIntents_disablingAndReenablingRestoresAuto() {
    val (_, kinds) = buildMedia3Tracks(
      listOf(track(1, TrackKind.SUBTITLE, language = "eng", codec = "subrip", isSelected = true)),
    )
    val disabled = TrackSelectionParameters.DEFAULT.buildUpon()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
      .build()
    val reenabled = disabled.buildUpon()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
      .build()

    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
      resolveTrackSelectionIntents(disabled, TrackSelectionParameters.DEFAULT, kinds),
    )
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
      resolveTrackSelectionIntents(reenabled, disabled, kinds),
    )

    val group = kinds.keys.single()
    val emptyOverride = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(group, emptyList()))
      .build()
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
      resolveTrackSelectionIntents(emptyOverride, TrackSelectionParameters.DEFAULT, kinds),
    )
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
      resolveTrackSelectionIntents(TrackSelectionParameters.DEFAULT, emptyOverride, kinds),
    )
  }

  @Test
  fun resolveTrackSelectionIntents_disabledToSpecificOverrideSelectsTrack() {
    val (_, kinds) = buildMedia3Tracks(
      listOf(track(3, TrackKind.SUBTITLE, language = "eng", codec = "ass", isSelected = false)),
    )
    val group = kinds.keys.single()
    val disabled = TrackSelectionParameters.DEFAULT.buildUpon()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
      .build()
    val selected = disabled.buildUpon()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
      .setOverrideForType(TrackSelectionOverride(group, 0))
      .build()

    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, "3")),
      resolveTrackSelectionIntents(selected, disabled, kinds),
    )
  }

  @Test
  fun resolveTrackSelectionIntents_disabledTrackTypeTakesPrecedenceOverOverride() {
    val (_, kinds) = buildMedia3Tracks(
      listOf(track(1, TrackKind.SUBTITLE, language = "eng", codec = "subrip", isSelected = true)),
    )
    val group = kinds.keys.single()
    val selected = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(group, 0))
      .build()
    val overrideAndDisabled = selected.buildUpon()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
      .build()

    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
      resolveTrackSelectionIntents(overrideAndDisabled, TrackSelectionParameters.DEFAULT, kinds),
    )
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
      resolveTrackSelectionIntents(overrideAndDisabled, selected, kinds),
    )
    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(overrideAndDisabled, overrideAndDisabled, kinds),
    )
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, "1")),
      resolveTrackSelectionIntents(selected, overrideAndDisabled, kinds),
    )
  }

  @Test
  fun resolveTrackSelectionIntents_multipleOverridesForSameKindEmitSingleIntent() {
    val (_, kinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, language = "eng", codec = "aac", isSelected = true),
        track(2, TrackKind.AUDIO, language = "jpn", codec = "opus", isSelected = false),
      ),
    )
    val (groupA, groupB) = kinds.keys.toList()
    val bothSelected = TrackSelectionParameters.DEFAULT.buildUpon()
      .addOverride(TrackSelectionOverride(groupA, 0))
      .addOverride(TrackSelectionOverride(groupB, 0))
      .build()

    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "1")),
      resolveTrackSelectionIntents(bothSelected, TrackSelectionParameters.DEFAULT, kinds),
    )

    val emptyAndSelected = TrackSelectionParameters.DEFAULT.buildUpon()
      .addOverride(TrackSelectionOverride(groupA, emptyList()))
      .addOverride(TrackSelectionOverride(groupB, 0))
      .build()
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")),
      resolveTrackSelectionIntents(emptyAndSelected, TrackSelectionParameters.DEFAULT, kinds),
    )
  }

  @Test
  fun resolveTrackSelectionIntents_unchangedOverrideOnAnotherKindIsNotReEmitted() {
    val (_, kinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, language = "eng", codec = "aac", isSelected = true),
        track(2, TrackKind.AUDIO, language = "jpn", codec = "opus", isSelected = false),
        track(1, TrackKind.SUBTITLE, language = "eng", codec = "subrip", isSelected = true),
        track(2, TrackKind.SUBTITLE, language = "fre", codec = "ass", isSelected = false),
      ),
    )
    val groups = kinds.keys.toList()
    val audio1 = groups[0]
    val audio2 = groups[1]
    val sub1 = groups[2]
    val sub2 = groups[3]

    val withAudio1 = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(audio1, 0))
      .build()
    val withAudio1AndSubDisabled = withAudio1.buildUpon()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
      .build()
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_DISABLED)),
      resolveTrackSelectionIntents(withAudio1AndSubDisabled, withAudio1, kinds),
    )

    val withAudio1AndSub2 = withAudio1AndSubDisabled.buildUpon()
      .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
      .setOverrideForType(TrackSelectionOverride(sub2, 0))
      .build()
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, "2")),
      resolveTrackSelectionIntents(withAudio1AndSub2, withAudio1AndSubDisabled, kinds),
    )

    val withAudio2AndSub2 = withAudio1AndSub2.buildUpon()
      .setOverrideForType(TrackSelectionOverride(audio2, 0))
      .build()
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")),
      resolveTrackSelectionIntents(withAudio2AndSub2, withAudio1AndSub2, kinds),
    )

    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(withAudio2AndSub2, withAudio2AndSub2, kinds),
    )

    val withAudio2AndSub1 = withAudio2AndSub2.buildUpon()
      .setOverrideForType(TrackSelectionOverride(sub1, 0))
      .build()
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, "1")),
      resolveTrackSelectionIntents(withAudio2AndSub1, withAudio2AndSub2, kinds),
    )
  }

  @Test
  fun resolveTrackSelectionIntents_staleTrackGroupOverrideIsIgnored() {
    val identicalTracks = listOf(
      track(1, TrackKind.AUDIO, title = "English", language = "eng", codec = "ac3", isSelected = true),
      track(1, TrackKind.SUBTITLE, title = "English", language = "eng", codec = "srt", isSelected = true),
    )
    val (_, oldKinds) = buildMedia3Tracks(identicalTracks, generation = 1L)
    val (_, currentKinds) = buildMedia3Tracks(identicalTracks, generation = 2L)
    val staleAudioGroup = oldKinds.keys.first { oldKinds[it] == TrackKind.AUDIO }
    val currentAudioGroup = currentKinds.keys.first { currentKinds[it] == TrackKind.AUDIO }
    val currentSubGroup = currentKinds.keys.first { currentKinds[it] == TrackKind.SUBTITLE }

    assertNotEquals(staleAudioGroup, currentAudioGroup)
    assertNotEquals(staleAudioGroup.id, currentAudioGroup.id)
    assertEquals("1", currentAudioGroup.getFormat(0).id)

    val staleAudioOnly = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(staleAudioGroup, 0))
      .build()
    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(staleAudioOnly, TrackSelectionParameters.DEFAULT, currentKinds),
    )

    // Any payload carrying a foreign-generation override is rejected as a whole
    // so an older episode's parameters cannot clear unrelated live selections.
    val staleAudioWithCurrentSub = staleAudioOnly.buildUpon()
      .setOverrideForType(TrackSelectionOverride(currentSubGroup, 0))
      .build()
    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(
        staleAudioWithCurrentSub,
        TrackSelectionParameters.DEFAULT,
        currentKinds,
      ),
    )

    // Clearing a previously active override whose TrackGroup is no longer in
    // groupKinds still restores AUTO for that TrackKind.
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, PlayerIntent.FORMAT_ID_AUTO)),
      resolveTrackSelectionIntents(TrackSelectionParameters.DEFAULT, staleAudioOnly, currentKinds),
    )
  }

  @Test
  fun resolveTrackSelectionIntents_sameGenerationMetadataRefreshPreservesOverrideWithoutSpuriousAuto() {
    val (_, initialKinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, title = "English", language = "eng", codec = "aac", isSelected = true),
        track(2, TrackKind.AUDIO, title = "Japanese", language = "jpn", codec = "opus", isSelected = false),
        track(1, TrackKind.SUBTITLE, title = "English", language = "eng", codec = "subrip", isSelected = true),
      ),
      generation = 1L,
    )
    val (_, refreshedKinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, title = "English", language = "eng", codec = "aac", isSelected = true),
        track(2, TrackKind.AUDIO, title = "Japanese", language = "jpn", codec = "opus", isSelected = false),
        track(1, TrackKind.SUBTITLE, title = "English CC", language = "eng", codec = "subrip", isSelected = true),
      ),
      generation = 1L,
    )
    val sub1Initial = initialKinds.keys.first { initialKinds[it] == TrackKind.SUBTITLE }
    val sub1Refreshed = refreshedKinds.keys.first { refreshedKinds[it] == TrackKind.SUBTITLE }
    val audio2Refreshed = refreshedKinds.keys.first {
      refreshedKinds[it] == TrackKind.AUDIO && it.getFormat(0).id == "2"
    }

    assertNotEquals(sub1Initial, sub1Refreshed)
    assertEquals(sub1Initial.id, sub1Refreshed.id)

    val selectSub1 = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(sub1Initial, 0))
      .build()
    val reboundSelectSub1 = reconcileSelectionParameters(
      parameters = selectSub1,
      groupKinds = refreshedKinds,
      dropUnknownGroups = false,
    )
    assertTrue(sub1Refreshed in reboundSelectSub1.overrides)

    // Switching only audio while carrying the pre-refresh subtitle TrackGroup
    // must emit ONLY AUDIO -> 2 and never SUBTITLE -> auto.
    val audio2WithPreRefreshSub1 = selectSub1.buildUpon()
      .setOverrideForType(TrackSelectionOverride(audio2Refreshed, 0))
      .build()
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")),
      resolveTrackSelectionIntents(audio2WithPreRefreshSub1, reboundSelectSub1, refreshedKinds),
    )
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")),
      resolveTrackSelectionIntents(audio2WithPreRefreshSub1, selectSub1, refreshedKinds),
    )
  }

  @Test
  fun resolveTrackSelectionIntents_mediaSessionPrefixedGroupIdResolvesAcrossMetadataRefresh() {
    val (_, initialKinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, title = "English", language = "eng", codec = "aac", isSelected = true),
        track(2, TrackKind.AUDIO, title = "Japanese", language = "jpn", codec = "opus", isSelected = false),
        track(1, TrackKind.SUBTITLE, title = "English", language = "eng", codec = "subrip", isSelected = true),
      ),
      generation = 1L,
    )
    val (_, refreshedKinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, title = "English", language = "eng", codec = "aac", isSelected = true),
        track(2, TrackKind.AUDIO, title = "Japanese", language = "jpn", codec = "opus", isSelected = false),
        track(1, TrackKind.SUBTITLE, title = "English CC", language = "eng", codec = "subrip", isSelected = true),
      ),
      generation = 1L,
    )
    val (_, nextGenKinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.SUBTITLE, title = "English CC", language = "eng", codec = "subrip", isSelected = true),
      ),
      generation = 2L,
    )
    val sub1Initial = initialKinds.keys.first { initialKinds[it] == TrackKind.SUBTITLE }
    val sub1Refreshed = refreshedKinds.keys.first { refreshedKinds[it] == TrackKind.SUBTITLE }
    val audio2Refreshed = refreshedKinds.keys.first {
      refreshedKinds[it] == TrackKind.AUDIO && it.getFormat(0).id == "2"
    }

    // Media3 MediaSessionStub prefixes controller-facing TrackGroup IDs with
    // base-36 intToStringMaxRadix(n) + "-" (e.g. "2-g1-SUBTITLE-1", "a-g1-SUBTITLE-1").
    for (prefix in listOf("2", "a", "1z", "g9")) {
      val prefixedSub1Initial = TrackGroup("$prefix-${sub1Initial.id}", sub1Initial.getFormat(0))
      val selectSub1Refreshed = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(sub1Refreshed, 0))
        .build()
      val audio2WithPrefixedSub1 = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(prefixedSub1Initial, 0))
        .setOverrideForType(TrackSelectionOverride(audio2Refreshed, 0))
        .build()

      assertEquals(
        "prefix=$prefix",
        listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")),
        resolveTrackSelectionIntents(audio2WithPrefixedSub1, selectSub1Refreshed, refreshedKinds),
      )

      val reconciled = reconcileSelectionParameters(
        parameters = audio2WithPrefixedSub1,
        groupKinds = refreshedKinds,
        dropUnknownGroups = true,
      )
      assertTrue("prefix=$prefix", sub1Refreshed in reconciled.overrides)
      assertTrue("prefix=$prefix", audio2Refreshed in reconciled.overrides)
      assertEquals("prefix=$prefix", 2, reconciled.overrides.size)

      // Prefixed generation-1 ID must never match generation-2 tracks.
      val prefixedGen1Only = TrackSelectionParameters.DEFAULT.buildUpon()
        .setOverrideForType(TrackSelectionOverride(prefixedSub1Initial, 0))
        .build()
      assertEquals(
        "prefix=$prefix",
        emptyList<PlayerIntent.SelectTrack>(),
        resolveTrackSelectionIntents(prefixedGen1Only, TrackSelectionParameters.DEFAULT, nextGenKinds),
      )
    }

    val prefixedGen11 = TrackGroup("2-g11-SUBTITLE-1", sub1Initial.getFormat(0))
    val prefixedGen11Only = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(prefixedGen11, 0))
      .build()
    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(prefixedGen11Only, TrackSelectionParameters.DEFAULT, refreshedKinds),
    )
  }

  @Test
  fun resolveTrackSelectionIntents_unresolvedOverrideDoesNotClearLiveSelection() {
    val (_, ep1Kinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, title = "English", language = "eng", codec = "aac", isSelected = true),
        track(2, TrackKind.AUDIO, title = "Japanese", language = "jpn", codec = "opus", isSelected = false),
      ),
      generation = 1L,
    )
    val (_, ep2Kinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, title = "English", language = "eng", codec = "aac", isSelected = true),
        track(2, TrackKind.AUDIO, title = "Japanese", language = "jpn", codec = "opus", isSelected = false),
        track(1, TrackKind.SUBTITLE, title = "English", language = "eng", codec = "subrip", isSelected = true),
      ),
      generation = 2L,
    )
    val ep1Audio1 = ep1Kinds.keys.first { it.getFormat(0).id == "1" }
    val ep2Audio2 = ep2Kinds.keys.first { ep2Kinds[it] == TrackKind.AUDIO && it.getFormat(0).id == "2" }
    val ep2Sub1 = ep2Kinds.keys.first { ep2Kinds[it] == TrackKind.SUBTITLE }

    val ep2Audio2Selected = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(ep2Audio2, 0))
      .build()
    val ep2AudioAndSubSelected = ep2Audio2Selected.buildUpon()
      .setOverrideForType(TrackSelectionOverride(ep2Sub1, 0))
      .build()
    val staleEp1Audio1 = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(ep1Audio1, 0))
      .build()
    val prefixedStaleEp1Audio1 = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(
        TrackSelectionOverride(TrackGroup("a-${ep1Audio1.id}", ep1Audio1.getFormat(0)), 0),
      )
      .build()

    // (a) With ep2 audio 2 AND subtitle 1 active, replaying ep1's audio-only override
    // (unprefixed or MediaSession-prefixed) must emit 0 intents and never clear ep2 subtitle.
    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(staleEp1Audio1, ep2Audio2Selected, ep2Kinds),
    )
    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(staleEp1Audio1, ep2AudioAndSubSelected, ep2Kinds),
    )
    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(prefixedStaleEp1Audio1, ep2AudioAndSubSelected, ep2Kinds),
    )

    // (b) When a same-generation subtitle disappears from tracks, resubmitting its override
    // must NOT emit SUBTITLE -> auto, while a concurrent same-gen audio switch still works.
    val ep2WithoutSubs = ep2Kinds.filterValues { it != TrackKind.SUBTITLE }
    val ep2Sub1Selected = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(ep2Sub1, 0))
      .build()
    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(ep2Sub1Selected, ep2Sub1Selected, ep2WithoutSubs),
    )
    val ep2Audio2WithVanishedSub1 = ep2Sub1Selected.buildUpon()
      .setOverrideForType(TrackSelectionOverride(ep2Audio2, 0))
      .build()
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, "2")),
      resolveTrackSelectionIntents(ep2Audio2WithVanishedSub1, ep2Sub1Selected, ep2WithoutSubs),
    )

    // (c) Explicit clear (DEFAULT) still emits FORMAT_ID_AUTO.
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.AUDIO, PlayerIntent.FORMAT_ID_AUTO)),
      resolveTrackSelectionIntents(TrackSelectionParameters.DEFAULT, ep2Audio2Selected, ep2Kinds),
    )
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, PlayerIntent.FORMAT_ID_AUTO)),
      resolveTrackSelectionIntents(TrackSelectionParameters.DEFAULT, ep2Sub1Selected, ep2WithoutSubs),
    )
  }

  @Test
  fun buildMedia3Tracks_mapsAllCodecAliasesToExpectedMimeTypes() {
    val videoCases = listOf(
      "h264" to MimeTypes.VIDEO_H264,
      "avc" to MimeTypes.VIDEO_H264,
      "avc1" to MimeTypes.VIDEO_H264,
      "hevc" to MimeTypes.VIDEO_H265,
      "h265" to MimeTypes.VIDEO_H265,
      "hvc1" to MimeTypes.VIDEO_H265,
      "hev1" to MimeTypes.VIDEO_H265,
      "av1" to MimeTypes.VIDEO_AV1,
      "av01" to MimeTypes.VIDEO_AV1,
      "vp9" to MimeTypes.VIDEO_VP9,
      "vp8" to MimeTypes.VIDEO_VP8,
      "mpeg2video" to MimeTypes.VIDEO_MPEG2,
      "mpeg2" to MimeTypes.VIDEO_MPEG2,
      "unknown_video" to MimeTypes.VIDEO_UNKNOWN,
      null to MimeTypes.VIDEO_UNKNOWN,
    )
    val audioCases = listOf(
      "aac" to MimeTypes.AUDIO_AAC,
      "ac3" to MimeTypes.AUDIO_AC3,
      "eac3" to MimeTypes.AUDIO_E_AC3,
      "ec-3" to MimeTypes.AUDIO_E_AC3,
      "truehd" to MimeTypes.AUDIO_TRUEHD,
      "dts" to MimeTypes.AUDIO_DTS,
      "flac" to MimeTypes.AUDIO_FLAC,
      "opus" to MimeTypes.AUDIO_OPUS,
      "mp3" to MimeTypes.AUDIO_MPEG,
      "mp3float" to MimeTypes.AUDIO_MPEG,
      "vorbis" to MimeTypes.AUDIO_VORBIS,
      "unknown_audio" to MimeTypes.AUDIO_UNKNOWN,
      null to MimeTypes.AUDIO_UNKNOWN,
    )
    val subtitleCases = listOf(
      "ass" to MimeTypes.TEXT_SSA,
      "ssa" to MimeTypes.TEXT_SSA,
      "srt" to MimeTypes.APPLICATION_SUBRIP,
      "subrip" to MimeTypes.APPLICATION_SUBRIP,
      "webvtt" to MimeTypes.TEXT_VTT,
      "vtt" to MimeTypes.TEXT_VTT,
      "pgs" to MimeTypes.APPLICATION_PGS,
      "hdmv_pgs_subtitle" to MimeTypes.APPLICATION_PGS,
      "dvd_subtitle" to MimeTypes.APPLICATION_VOBSUB,
      "vobsub" to MimeTypes.APPLICATION_VOBSUB,
      "unknown_sub" to MimeTypes.TEXT_UNKNOWN,
      null to MimeTypes.TEXT_UNKNOWN,
    )

    fun verify(kind: TrackKind, expectedTrackType: Int, cases: List<Pair<String?, String>>) {
      val tracks = cases.mapIndexed { index, (codec, _) ->
        track(index + 1, kind, codec = codec)
      }
      val (built, _) = buildMedia3Tracks(tracks)
      assertEquals(cases.size, built.groups.size)
      cases.forEachIndexed { index, (codec, expectedMime) ->
        val group = built.groups[index]
        assertEquals(
          "codec=$codec mime",
          expectedMime,
          group.getTrackFormat(0).sampleMimeType,
        )
        assertEquals(
          "codec=$codec trackType",
          expectedTrackType,
          group.type,
        )
      }
    }

    verify(TrackKind.VIDEO, C.TRACK_TYPE_VIDEO, videoCases)
    verify(TrackKind.AUDIO, C.TRACK_TYPE_AUDIO, audioCases)
    verify(TrackKind.SUBTITLE, C.TRACK_TYPE_TEXT, subtitleCases)
  }
}
