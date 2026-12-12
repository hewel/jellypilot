package io.github.hewel.jellypilot

import io.github.hewel.jellypilot.ui.PlaybackUi
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class PlaybackTransitionsTest {
  private val first = PlaybackUi("Series", currentItemId = "1", canNext = true, manualSkipLabel = "Credits")
  private val next = PlaybackUi("Series", currentItemId = "2")
  private val visibility = mutableListOf<Boolean>()
  private var item: PlaybackUi? = null
  private val transitions = PlaybackTransitions({ update ->
    item = update
    if (update == null) visibility += false
  }, { visibility += true })

  @Test fun episodePreparationKeepsTheSameWindowUntilTheLastEpisodeEnds() = runBlocking {
    transitions.withLock { transitions.present(first) }
    val preparing = CompletableDeferred<Unit>()
    val prepared = CompletableDeferred<Unit>()
    val replacement = launch {
      transitions.withLock {
        transitions.retire(first, replacing = true)
        preparing.complete(Unit)
        prepared.await()
        transitions.present(next)
      }
    }
    preparing.await()
    assertEquals(listOf(true), visibility)
    assertNull(item?.manualSkipLabel)
    assertFalse(requireNotNull(item).canNext)
    prepared.complete(Unit)
    replacement.join()
    assertEquals(next, item)
    assertEquals(listOf(true), visibility)
    transitions.withLock { transitions.retire(next, replacing = true) }
    assertEquals(listOf(true, false), visibility)
    assertNull(item)
  }

  @Test fun cancellingPreparationReleasesTheWindowAndTheNextVisitOpensNormally() = runBlocking {
    transitions.withLock { transitions.present(first) }
    val preparing = CompletableDeferred<Unit>()
    val replacement = launch {
      transitions.withLock {
        transitions.retire(first, replacing = true)
        preparing.complete(Unit)
        awaitCancellation()
      }
    }
    preparing.await()
    replacement.cancelAndJoin()
    assertNull(item)
    transitions.withLock { transitions.present(next) }
    transitions.withLock { transitions.retire(next, replacing = false) }
    assertEquals(listOf(true, false, true, false), visibility)
  }
}
