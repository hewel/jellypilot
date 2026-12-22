package io.github.hewel.jellypilot.player

import androidx.media3.common.C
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
}
