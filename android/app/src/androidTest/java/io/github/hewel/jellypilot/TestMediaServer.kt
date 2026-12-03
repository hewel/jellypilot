package io.github.hewel.jellypilot

import androidx.lifecycle.ViewModelStore
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hewel.jellypilot.ffi.JellypilotSdk
import io.github.hewel.jellypilot.ffi.Provider
import io.github.hewel.jellypilot.ffi.SdkConfig
import io.github.hewel.jellypilot.ffi.SecureCredentialStore
import java.io.BufferedInputStream
import java.io.File
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URI
import java.net.URLDecoder
import java.security.MessageDigest
import java.util.Base64
import java.util.UUID
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertTrue

/** Deterministic request/response gate for loopback HTTP test fixtures. */
class ResponseGate(initialStatus: Int = 200) {
  private val started = CountDownLatch(1)
  private val releaseLatch = CountDownLatch(1)
  private val finished = CountDownLatch(1)
  private val responseStatus = AtomicInteger(initialStatus)

  fun status(): Int = responseStatus.get()
  fun awaitRequest(description: String = "request never reached fixture") =
    assertTrue(description, started.await(15, TimeUnit.SECONDS))
  fun release(statusCode: Int? = null) { statusCode?.let(responseStatus::set); releaseLatch.countDown() }
  fun awaitFinished(description: String = "fixture did not finish response") =
    assertTrue(description, finished.await(15, TimeUnit.SECONDS))
  fun releaseAndAwaitFinished(statusCode: Int? = null) { release(statusCode); awaitFinished() }
  fun hold(timeoutSeconds: Long = 30) {
    started.countDown()
    check(releaseLatch.await(timeoutSeconds, TimeUnit.SECONDS)) { "fixture response was never released" }
  }
  fun complete() = finished.countDown()
}

class HttpRequest(val method: String, val uri: URI, val headers: Map<String, String>, val body: ByteArray) {
  val path: String get() = uri.path
  val rawQuery: String get() = uri.rawQuery.orEmpty()
  val query: Map<String, String> by lazy {
    rawQuery.split('&').filter { it.isNotEmpty() }.map {
      URLDecoder.decode(it.substringBefore('='), "UTF-8").lowercase() to
        URLDecoder.decode(it.substringAfter('=', ""), "UTF-8")
    }.groupBy({ it.first }, { it.second }).mapValues { (_, values) -> values.joinToString(",") }
  }
  fun queryParam(name: String): String? = query[name.lowercase()]
  fun bodyJson(): JSONObject = JSONObject(body.toString(Charsets.UTF_8))
}

class WebSocketPeer(private val socket: Socket) {
  private val closed = CountDownLatch(1)
  fun sendText(text: String) {
    val payload = text.toByteArray(Charsets.UTF_8)
    check(payload.size < 126) { "Test WebSocket frame payload must be < 126 bytes" }
    synchronized(socket) { socket.getOutputStream().apply { write(0x81); write(payload.size); write(payload); flush() } }
  }
  internal fun markClosed() = closed.countDown()
  fun awaitClosed() = assertTrue("revoked remote socket must close", closed.await(15, TimeUnit.SECONDS))
}

class HttpExchange(val request: HttpRequest, private val socket: Socket, private val input: BufferedInputStream) {
  fun respondJson(body: String, status: Int = 200, reason: String = defaultReason(status)) =
    respondBytes(body.toByteArray(Charsets.UTF_8), "application/json", status, reason)

  fun respondJson(body: JSONObject, status: Int = 200, reason: String = defaultReason(status)) =
    respondJson(body.toString(), status, reason)

  fun respondBytes(
    bytes: ByteArray, contentType: String, status: Int = 200, reason: String = defaultReason(status),
    extraHeaders: Map<String, String> = emptyMap(), offset: Int = 0, length: Int = bytes.size - offset, includeBody: Boolean = true,
  ) {
    val head = buildString {
      append("HTTP/1.1 $status $reason\r\nContent-Type: $contentType\r\n")
      extraHeaders.forEach { (key, value) -> append("$key: $value\r\n") }
      append("Content-Length: $length\r\nConnection: close\r\n\r\n")
    }
    socket.getOutputStream().apply {
      write(head.toByteArray(Charsets.US_ASCII))
      if (includeBody && length > 0) write(bytes, offset, length)
      flush()
    }
  }

  fun respondRange(content: ByteArray, contentType: String) {
    val range = request.headers["range"]
    val start = range?.substringAfter("bytes=")?.substringBefore('-')?.toLongOrNull() ?: 0L
    check(start in 0 until content.size.toLong())
    val partial = range != null
    val extra = buildMap {
      put("Accept-Ranges", "bytes")
      if (partial) put("Content-Range", "bytes $start-${content.lastIndex}/${content.size}")
    }
    respondBytes(content, contentType, if (partial) 206 else 200, if (partial) "Partial Content" else "OK",
      extra, start.toInt(), content.size - start.toInt(), request.method != "HEAD")
  }

  fun upgradeWebSocket(onOpen: (WebSocketPeer) -> Unit) {
    val key = requireNotNull(request.headers["sec-websocket-key"])
    val digest = MessageDigest.getInstance("SHA-1").digest((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").toByteArray(Charsets.US_ASCII))
    val accept = Base64.getEncoder().encodeToString(digest)
    socket.getOutputStream().apply {
      write("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: $accept\r\n\r\n".toByteArray(Charsets.US_ASCII))
      flush()
    }
    val peer = WebSocketPeer(socket)
    onOpen(peer)
    try { while (input.read() >= 0) { /* Consume SDK frames until terminal disconnect. */ } }
    finally { peer.markClosed() }
  }

  private fun defaultReason(status: Int) = when (status) {
    200 -> "OK"; 206 -> "Partial Content"; 401 -> "Unauthorized"; 403 -> "Forbidden"; 404 -> "Not Found"; 503 -> "Service Unavailable"; else -> "Test"
  }
}

/** Shared loopback HTTP/WebSocket fixture server for instrumented boundary tests. */
class TestMediaServer(
  pathPrefix: String = "",
  private val socketTimeoutMs: Int = 15_000,
  private val ignoreConnectionErrors: Boolean = false,
  private val handler: TestMediaServer.(HttpExchange) -> Unit,
) : AutoCloseable {
  private val listener = ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"))
  private val workers = Executors.newCachedThreadPool()
  private val sockets = ConcurrentLinkedQueue<Socket>()
  private val trackedGates = ConcurrentLinkedQueue<ResponseGate>()
  val unexpectedPaths = ConcurrentLinkedQueue<String>()
  val failures = ConcurrentLinkedQueue<String>()
  val recordedRequests = ConcurrentLinkedQueue<String>()
  val baseUrl = "http://127.0.0.1:${listener.localPort}$pathPrefix"

  init {
    workers.execute {
      while (!listener.isClosed) {
        val socket = try { listener.accept() } catch (_: IOException) { break }
        sockets += socket
        workers.execute {
          try { socket.use(::serve) }
          catch (error: Exception) { if (!ignoreConnectionErrors && !listener.isClosed) failures += error.toString() }
          finally { sockets.remove(socket) }
        }
      }
    }
  }

  fun trackGate(gate: ResponseGate): ResponseGate = gate.also(trackedGates::add)

  private fun serve(socket: Socket) {
    socket.soTimeout = socketTimeoutMs
    val input = BufferedInputStream(socket.getInputStream())
    val requestLine = readLine(input).split(' ')
    if (requestLine.size < 2) return
    val uri = URI(requestLine[1])
    val headers = mutableMapOf<String, String>()
    while (true) {
      val line = readLine(input)
      if (line.isEmpty()) break
      val colon = line.indexOf(':')
      if (colon > 0) headers[line.substring(0, colon).lowercase()] = line.substring(colon + 1).trim()
    }
    val length = headers["content-length"]?.toInt() ?: 0
    val body = ByteArray(length)
    var offset = 0
    while (offset < length) { val read = input.read(body, offset, length - offset); check(read > 0); offset += read }
    val request = HttpRequest(requestLine[0], uri, headers, body)
    recordedRequests += "${request.method} ${request.uri}"
    handler(HttpExchange(request, socket, input))
  }

  private fun readLine(input: BufferedInputStream): String {
    val line = StringBuilder()
    while (true) {
      val byte = input.read()
      if (byte < 0 || byte == 10) return line.toString().trimEnd('\r')
      check(line.length < 16_384)
      line.append(byte.toChar())
    }
  }

  override fun close() {
    listener.close()
    trackedGates.forEach { it.release() }
    sockets.forEach { runCatching { it.close() } }
    workers.shutdownNow()
  }
}

internal const val FIXTURE_USER_ONE = "00000000000000000000000000000001"
internal const val FIXTURE_USER_TWO = "00000000000000000000000000000002"

internal fun authResponseJson(
  userId: String = FIXTURE_USER_ONE, userName: String = "Fixture user",
  token: String = "synthetic-token", serverId: String = "fixture-server",
): String = JSONObject().put("User", JSONObject().put("Id", userId).put("Name", userName))
  .put("AccessToken", token).put("ServerId", serverId).toString()

internal fun publicInfoJson(
  serverName: String = "Fixture", version: String = "10.10.0",
  productName: String? = null, serverId: String = "fixture-server",
): String = JSONObject().put("ServerName", serverName).apply { productName?.let { put("ProductName", it) } }
  .put("Version", version).put("Id", serverId).toString()

internal fun pageJson(items: JSONArray = JSONArray(), total: Int = items.length(), start: Int = 0): JSONObject =
  JSONObject().put("Items", items).put("TotalRecordCount", total).put("StartIndex", start)

internal fun mediaItemJson(id: String, name: String, type: String, played: Boolean = false, favorite: Boolean = false): JSONObject =
  JSONObject().put("Id", id).put("Name", name).put("Type", type)
    .put("UserData", JSONObject().put("Key", id).put("Played", played).put("IsFavorite", favorite))

internal fun inMemoryCredentialStore(): SecureCredentialStore = object : SecureCredentialStore {
  private var blob: ByteArray? = null
  @Synchronized override fun read(): ByteArray? = blob?.copyOf()
  @Synchronized override fun write(secret: ByteArray) { blob = secret.copyOf() }
  @Synchronized override fun delete() { blob = null }
}

internal suspend fun JellypilotSdk.loginAndActivate(
  baseUrl: String, username: String, password: String = "", remember: Boolean = false,
) {
  val candidate = withTimeout(30_000) { passwordLogin(Provider.JELLYFIN, baseUrl, username, password) }
  try { withTimeout(30_000) { activateCandidate(candidate, remember) } }
  finally { candidate.destroy() }
}

internal suspend fun withIsolatedSdk(
  prefix: String, deviceName: String,
  block: suspend (JellyPilotApplication, JellypilotSdk, ViewModelStore) -> Unit,
) {
  val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as JellyPilotApplication
  val directory = File(app.cacheDir, "$prefix-${UUID.randomUUID()}").apply { mkdirs() }
  val sdk = JellypilotSdk(SdkConfig(directory.path, deviceName), inMemoryCredentialStore(), null)
  val store = ViewModelStore()
  val handoff = app.beforePlaybackHandoff
  val intent = app.player.businessIntent
  val eligible = app.player.admissionEligible
  try { block(app, sdk, store) }
  finally {
    withContext(Dispatchers.Main.immediate) {
      store.clear()
      app.beforePlaybackHandoff = handoff
      app.player.businessIntent = intent
      app.player.setEligible(eligible)
    }
    try { withTimeout(15_000) { sdk.disconnect() } }
    finally { sdk.shutdown(); sdk.destroy(); directory.deleteRecursively() }
  }
}
