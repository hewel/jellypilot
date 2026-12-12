package io.github.hewel.jellypilot

import android.content.ContextWrapper
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hewel.jellypilot.bridge.KeystoreCredentialStore
import io.github.hewel.jellypilot.ffi.JellypilotSdk
import io.github.hewel.jellypilot.ffi.PlaybackSelection
import io.github.hewel.jellypilot.ffi.SdkConfig
import io.github.hewel.jellypilot.ui.PlaybackUi
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.abs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

/** Real HTTP -> Rust/UniFFI -> coordinator -> libmpv -> server report/resume boundary. */
@RunWith(AndroidJUnit4::class)
class MediaServerPlaybackTest {
  @Test fun originalPlaybackReportsConfirmedTracksAndResumesFromServerPosition() = runBlocking {
    val instrumentation = InstrumentationRegistry.getInstrumentation()
    val context = instrumentation.targetContext
    val directory = File(context.cacheDir, "server-playback-${UUID.randomUUID()}").apply { mkdirs() }
    val credentials = File(directory, "credentials").apply { mkdirs() }
    val storage = File(directory, "sdk").apply { mkdirs() }
    val credentialContext = object : ContextWrapper(context) { override fun getNoBackupFilesDir(): File = credentials }
    val media = TestMedia.stage(instrumentation.context, TestMedia.SAMPLE_ASSET, directory)
    val sdk = JellypilotSdk(SdkConfig(storage.path, "JellyPilot fixture"), KeystoreCredentialStore(credentialContext), null)
    val player = NativePlayback(context)
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val playback = MutableStateFlow<PlaybackUi?>(null)
    val windowEvents = ConcurrentLinkedQueue<Boolean>()
    val errors = ConcurrentLinkedQueue<String>()
    val coordinator = withContext(Dispatchers.Main) {
      MediaPlaybackCoordinator(sdk, player, scope, {
        playback.value = it
        if (it == null) windowEvents.add(false)
      }, errors::add, { windowEvents.add(true) }).also {
        // Admission is enabled before authentication; this fixture does not open a remote target.
        it.setEligible(true)
      }
    }
    val scenario = ActivityScenario.launch(PlaybackFixtureActivity::class.java)
    try {
      val surfaceReady = CountDownLatch(1)
      scenario.onActivity { activity ->
        activity.setContentView(SurfaceView(activity).apply {
          holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) { player.attach(holder.surface); surfaceReady.countDown() }
            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit
            override fun surfaceDestroyed(holder: SurfaceHolder) { player.detach() }
          })
        })
      }
      assertTrue("foreground native surface must be available", surfaceReady.await(15, TimeUnit.SECONDS))
      withTimeout(25_000) { player.ready.first { it } }
      PlaybackFixture(media).use { server ->
        sdk.setPreferOriginalAudio(false)
        sdk.loginAndActivate(server.baseUrl, "fixture-user", "fixture-password", remember = true)
        assertEquals(1, sdk.savedProfiles().profiles.size)
        val token = sdk.newOperationToken()
        try {
          val home = withTimeout(30_000) { sdk.videoHome(token) }
          assertEquals(PlaybackFixture.ITEM, home.continueWatching.single().id)
          val detail = withTimeout(30_000) { sdk.itemDetail(token, PlaybackFixture.ITEM) }
          assertTrue(detail.canPlay)
          assertEquals(PlaybackFixture.ITEM, detail.id)

          withContext(Dispatchers.Main) { coordinator.play(PlaybackFixture.ITEM, true, PlaybackSelection(PlaybackFixture.SOURCE, 2, -1)) }
          val first = withTimeout(30_000) { player.snapshot.first { it.isPlaying && it.positionSeconds > 0.2 } }
          val started = server.awaitReport("/Sessions/Playing")
          assertReportIdentity(started, "fixture-session-1")
          assertEquals(2, started.getInt("AudioStreamIndex"))
          assertEquals(-1, started.getInt("SubtitleStreamIndex"))
          assertFalse(started.getBoolean("IsPaused"))

          withContext(Dispatchers.Main) { coordinator.pausePlayback() }
          withTimeout(10_000) { player.snapshot.first { it.generation == first.generation && it.paused && !it.playWhenReady } }
          withContext(Dispatchers.Main) { coordinator.seek(7.0) }
          withTimeout(10_000) { player.snapshot.first { it.generation == first.generation && abs(it.positionSeconds - 7.0) < 0.4 && it.paused } }
          // An explicit paused observation exercises immediate reporting, independent of SDK cadence.
          withContext(Dispatchers.Main) { coordinator.pausePlayback() }
          val progress = server.awaitReport("/Sessions/Playing/Progress") { it.optBoolean("IsPaused") && it.optLong("PositionTicks") >= 65_000_000 }
          assertReportIdentity(progress, "fixture-session-1")
          assertEquals(2, progress.getInt("AudioStreamIndex"))
          assertEquals(-1, progress.getInt("SubtitleStreamIndex"))
          val recovery = requireNotNull(sdk.localPlaybackRecovery(token))
          assertEquals(PlaybackFixture.ITEM, recovery.itemId)
          assertEquals(7.0, recovery.positionSeconds, 0.4)

          withContext(Dispatchers.Main) { coordinator.stop() }
          val stopped = server.awaitReport("/Sessions/Playing/Stopped")
          assertReportIdentity(stopped, "fixture-session-1")
          assertTrue(stopped.getLong("PositionTicks") >= 65_000_000)
          withTimeout(10_000) { playback.first { it == null } }
          assertNull("explicit stop clears process recovery", sdk.localPlaybackRecovery(token))

          val resumable = sdk.itemDetail(token, PlaybackFixture.ITEM)
          assertTrue("server stop report must become server Resume", resumable.canResume)
          val savedPosition = stopped.getLong("PositionTicks") / 10_000_000.0
          assertEquals(savedPosition, requireNotNull(resumable.resumePositionSeconds), 0.01)
          withContext(Dispatchers.Main) { coordinator.play(PlaybackFixture.ITEM) }
          withTimeout(30_000) {
            player.snapshot.first { it.generation != first.generation && it.isPlaying && it.positionSeconds >= savedPosition - 0.4 }
          }
          val resumedStart = server.awaitReport("/Sessions/Playing", 2)
          assertReportIdentity(resumedStart, "fixture-session-2")
          assertTrue(resumedStart.getLong("PositionTicks") >= stopped.getLong("PositionTicks") - 4_000_000)
          assertEquals("remembered provider audio is applied before resumed playback", 2, resumedStart.getInt("AudioStreamIndex"))
          assertEquals(-1, resumedStart.getInt("SubtitleStreamIndex"))
          val preparations = server.preparations()
          assertEquals(2, preparations.size)
          // Jellyfin's original stream starts through native seek; only Emby sends server start ticks.
          assertTrue(preparations.all { it.isNull("StartTimeTicks") })
          assertTrue(preparations.all { !it.getBoolean("EnableTranscoding") })
          assertTrue("the original selected source must reach native HTTP", server.originalSourceRequests.get() >= 2)

          // Choosing media while the player stays open follows the same stop/load path as next episode.
          withContext(Dispatchers.Main) { coordinator.pausePlayback() }
          withTimeout(10_000) { player.snapshot.first { it.paused && !it.playWhenReady } }
          player.pictureBrightness(40)
          player.speed(1.5)
          val adjusted = withTimeout(10_000) { player.snapshot.first { it.pictureBrightnessPercent == 40 && it.speed == 1.5 } }
          assertTrue("manual picture settings keep playback paused", adjusted.paused)
          withContext(Dispatchers.Main) { coordinator.play(PlaybackFixture.ITEM, true) }
          val replaced = withTimeout(30_000) { player.snapshot.first { it.generation != adjusted.generation && it.isPlaying } }
          assertEquals("same-player replacement retains picture brightness", 40, replaced.pictureBrightnessPercent)
          assertEquals("same-player replacement retains playback speed", 1.5, replaced.speed, 0.0)
          assertEquals("replacement must neither dismiss nor reopen the player", listOf(true, false, true), windowEvents.toList())
          server.awaitReport("/Sessions/Playing", 3)

          withContext(Dispatchers.Main) { coordinator.stop() }
          server.awaitReport("/Sessions/Playing/Stopped", 3)
          withTimeout(10_000) { playback.first { it == null } }
          withTimeout(10_000) { player.snapshot.first { it.pictureBrightnessPercent == 100 && it.speed == 1.0 } }
          assertTrue("coordinator must not report an error", errors.isEmpty())
          assertTrue("the fixture must cover every requested endpoint", server.unexpectedPaths.isEmpty())
        } finally { token.cancel(); token.destroy() }
      }
    } finally {
      withTimeout(30_000) { coordinator.beforeHandoff() }
      withContext(Dispatchers.Main) { coordinator.close(); scope.cancel() }
      withTimeout(25_000) { player.stopAndWait() }
      scenario.close()
      player.close()
      withTimeout(25_000) { player.stopAndWait() }
      withTimeout(30_000) { sdk.disconnect() }
      sdk.shutdown()
      sdk.destroy()
      directory.deleteRecursively()
    }
  }

  private fun assertReportIdentity(body: JSONObject, session: String) {
    assertEquals(PlaybackFixture.ITEM, body.getString("ItemId"))
    assertEquals(PlaybackFixture.SOURCE, body.getString("MediaSourceId"))
    assertEquals(session, body.getString("PlaySessionId"))
  }
}

/** Deliberately records synthetic payloads only; request headers and authenticated URLs are discarded. */
private class PlaybackFixture(private val media: File) : AutoCloseable {
  private class Report(val path: String, val body: JSONObject)
  private val monitor = Object()
  private val reports = mutableListOf<Report>()
  private val playbackInfo = mutableListOf<JSONObject>()
  private val resumeTicks = AtomicLong()
  private val sessions = AtomicInteger()
  val originalSourceRequests = AtomicInteger()

  private val server = TestMediaServer(ignoreConnectionErrors = true) { exchange ->
    when (val path = exchange.request.path) {
      "/Users/AuthenticateByName" -> exchange.respondJson(authResponseJson())
      "/System/Info/Public" -> exchange.respondJson(publicInfoJson())
      "/UserItems/Resume" -> exchange.respondJson(pageJson(JSONArray().put(item()), 1))
      "/Shows/NextUp" -> exchange.respondJson(pageJson())
      "/Items/$ITEM" -> exchange.respondJson(item())
      "/Items/$ITEM/PlaybackInfo" -> {
        val body = exchange.request.bodyJson()
        synchronized(monitor) { playbackInfo += body }
        exchange.respondJson(JSONObject().put("PlaySessionId", "fixture-session-${sessions.incrementAndGet()}")
          .put("MediaSources", JSONArray().put(source())))
      }
      "/Videos/$ITEM/stream.mkv" -> {
        val query = exchange.request.rawQuery.split('&')
        if ("Static=true" in query && "MediaSourceId=$SOURCE" in query) originalSourceRequests.incrementAndGet()
        exchange.respondRange(media.readBytes(), "video/x-matroska")
      }
      "/Sessions/Playing", "/Sessions/Playing/Progress", "/Sessions/Playing/Stopped" -> {
        val body = exchange.request.bodyJson()
        if (body.has("PositionTicks")) resumeTicks.set(body.getLong("PositionTicks"))
        synchronized(monitor) { reports += Report(path, body); monitor.notifyAll() }
        exchange.respondJson("{}")
      }
      else -> { unexpectedPaths += path; exchange.respondJson("{}", 404, "Not Found") }
    }
  }

  val baseUrl: String get() = server.baseUrl
  val unexpectedPaths get() = server.unexpectedPaths
  fun preparations(): List<JSONObject> = synchronized(monitor) { playbackInfo.toList() }

  fun awaitReport(path: String, ordinal: Int = 1, predicate: (JSONObject) -> Boolean = { true }): JSONObject {
    val deadline = System.nanoTime() + 30_000_000_000L
    synchronized(monitor) {
      while (true) {
        reports.filter { it.path == path && predicate(it.body) }.getOrNull(ordinal - 1)?.let { return it.body }
        val remaining = deadline - System.nanoTime()
        check(remaining > 0) { "Timed out waiting for synthetic playback report $path" }
        monitor.wait((remaining / 1_000_000).coerceAtLeast(1))
      }
    }
  }

  private fun streams() = JSONArray()
    .put(JSONObject().put("Type", "Video").put("Index", 0).put("Codec", "h264"))
    .put(JSONObject().put("Type", "Audio").put("Index", 1).put("Language", "eng").put("Codec", "aac").put("IsDefault", true))
    .put(JSONObject().put("Type", "Audio").put("Index", 2).put("Language", "jpn").put("Codec", "aac"))
    .put(JSONObject().put("Type", "Subtitle").put("Index", 3).put("Language", "eng").put("Codec", "srt").put("IsExternal", false))

  private fun source() = JSONObject().put("Id", SOURCE).put("Protocol", "Http").put("Container", "mkv")
    .put("SupportsDirectPlay", true).put("SupportsDirectStream", true).put("RunTimeTicks", 200_000_000)
    .put("DefaultAudioStreamIndex", 1).put("MediaStreams", streams())

  private fun item() = JSONObject().put("Id", ITEM).put("Name", "Fixture movie").put("Type", "Movie")
    .put("RunTimeTicks", 200_000_000).put("OriginalLanguage", "en").put("MediaSources", JSONArray().put(source()))
    .put("MediaStreams", streams()).put("UserData", JSONObject().put("Key", "fixture-item")
      .put("PlaybackPositionTicks", resumeTicks.get()).put("Played", false).put("IsFavorite", false))

  override fun close() = server.close()

  companion object {
    const val ITEM = "00000000000000000000000000000010"
    const val SOURCE = "fixture-source"
  }
}
