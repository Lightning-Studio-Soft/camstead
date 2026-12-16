package com.mycamstead.app.ring

import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * The ring sound's limits and its WAV (ADR 0119), apart from Android's
 * decoder so JVM tests cover them (src/test/…/RingPcmTest.kt).
 */
object RingPcm {
    /** Under iOS's 30 s, so a ring is the same length on both phones. */
    const val MAX_SECONDS = 29.0
    const val PREFIX = "camstead-ring-"
    const val EXTENSION = "wav"
    private val name = Regex("^camstead-ring-[0-9a-f]{8}\\.wav$")

    /** Only the app's own names: the provider never opens a path. */
    fun isOurName(file: String) = name.matches(file)

    fun maxFrames(sampleRate: Int, maxSeconds: Double = MAX_SECONDS) =
        (maxSeconds * sampleRate).toLong()

    /** A 44-byte RIFF header for 16-bit little-endian PCM. */
    fun header(sampleRate: Int, channels: Int, dataBytes: Int): ByteArray =
        ByteBuffer.allocate(44).order(ByteOrder.LITTLE_ENDIAN).apply {
            put("RIFF".toByteArray(Charsets.US_ASCII))
            putInt(36 + dataBytes)
            put("WAVE".toByteArray(Charsets.US_ASCII))
            put("fmt ".toByteArray(Charsets.US_ASCII))
            putInt(16)
            putShort(1) // PCM
            putShort(channels.toShort())
            putInt(sampleRate)
            putInt(sampleRate * channels * 2)
            putShort((channels * 2).toShort())
            putShort(16)
            put("data".toByteArray(Charsets.US_ASCII))
            putInt(dataBytes)
        }.array()

    /** The first 8 hex digits of [bytes]' SHA-256: the file's id. */
    fun id(bytes: ByteArray): String =
        java.security.MessageDigest.getInstance("SHA-256").digest(bytes)
            .take(4).joinToString("") { "%02x".format(it) }
}

/**
 * Takes decoded 16-bit PCM, in the decoder's pieces, until [maxSeconds]:
 * mono and stereo as they are, more channels as their first two.
 */
class PcmCollector(
    val sampleRate: Int,
    val inChannels: Int,
    maxSeconds: Double = RingPcm.MAX_SECONDS,
) {
    init {
        require(sampleRate > 0 && inChannels > 0)
    }

    val channels = minOf(inChannels, 2)
    private val limit = RingPcm.maxFrames(sampleRate, maxSeconds)
    private val out = ByteArrayOutputStream()
    var frames = 0L
        private set

    /** It had more than [maxSeconds]: only the first are kept. */
    var trimmed = false
        private set

    val full get() = frames >= limit

    /** Interleaved little-endian 16-bit samples; false once full. */
    fun add(pcm: ByteArray): Boolean {
        val samples = ByteBuffer.wrap(pcm).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer()
        val inFrames = samples.remaining() / inChannels
        val take = minOf(inFrames.toLong(), limit - frames).toInt()
        if (take < inFrames) trimmed = true
        val bytes = ByteBuffer.allocate(take * channels * 2).order(ByteOrder.LITTLE_ENDIAN)
        for (f in 0 until take) {
            for (c in 0 until channels) bytes.putShort(samples.get(f * inChannels + c))
        }
        out.write(bytes.array())
        frames += take
        return !full
    }

    /** Full, and the file goes on: it was trimmed. */
    fun more() {
        if (full) trimmed = true
    }

    val seconds get() = frames.toDouble() / sampleRate

    /** The whole WAV file. */
    fun wav(): ByteArray {
        val data = out.toByteArray()
        return RingPcm.header(sampleRate, channels, data.size) + data
    }
}
