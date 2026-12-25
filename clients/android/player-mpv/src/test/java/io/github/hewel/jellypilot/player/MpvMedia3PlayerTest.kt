package io.github.hewel.jellypilot.player

import androidx.media3.common.C
import androidx.media3.common.MimeTypes
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.util.UnstableApi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

@UnstableApi
class MpvMedia3PlayerTest {

  private fun track(
    id: Int,
    kind: TrackKind,
    language: String? = null,
    codec: String? = null,
    isSelected: Boolean = false,
  ) = PlayerTrack(
    mpvId = id,
    kind = kind,
    title = null,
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
    val (_, oldKinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, language = "eng", codec = "ac3", isSelected = true),
        track(1, TrackKind.SUBTITLE, language = "eng", codec = "srt", isSelected = true),
      ),
    )
    val (_, currentKinds) = buildMedia3Tracks(
      listOf(
        track(1, TrackKind.AUDIO, language = "jpn", codec = "flac", isSelected = true),
        track(2, TrackKind.SUBTITLE, language = "spa", codec = "ass", isSelected = false),
      ),
    )
    val staleAudioGroup = oldKinds.keys.first { oldKinds[it] == TrackKind.AUDIO }
    val currentSubGroup = currentKinds.keys.first { currentKinds[it] == TrackKind.SUBTITLE }

    val staleAudioOnly = TrackSelectionParameters.DEFAULT.buildUpon()
      .setOverrideForType(TrackSelectionOverride(staleAudioGroup, 0))
      .build()
    assertEquals(
      emptyList<PlayerIntent.SelectTrack>(),
      resolveTrackSelectionIntents(staleAudioOnly, TrackSelectionParameters.DEFAULT, currentKinds),
    )

    val staleAudioWithCurrentSub = staleAudioOnly.buildUpon()
      .setOverrideForType(TrackSelectionOverride(currentSubGroup, 0))
      .build()
    assertEquals(
      listOf(PlayerIntent.SelectTrack(TrackKind.SUBTITLE, "2")),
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
