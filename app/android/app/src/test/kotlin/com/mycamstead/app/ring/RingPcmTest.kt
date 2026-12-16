package com.mycamstead.app.ring

import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The ring sound's limits and WAV (ADR 0119). */
class RingPcmTest {
    private fun pcm(frames: Int, channels: Int, value: (Int, Int) -> Int = { f, c -> f * 10 + c }) =
        ByteBuffer.allocate(frames * channels * 2).order(ByteOrder.LITTLE_ENDIAN).apply {
            for (f in 0 until frames) for (c in 0 until channels) putShort(value(f, c).toShort())
        }.array()

    private fun le32(b: ByteArray, at: Int) =
        ByteBuffer.wrap(b, at, 4).order(ByteOrder.LITTLE_ENDIAN).int

    private fun le16(b: ByteArray, at: Int) =
        ByteBuffer.wrap(b, at, 2).order(ByteOrder.LITTLE_ENDIAN).short.toInt()

    @Test
    fun `a sound under the limit is kept whole`() {
        val c = PcmCollector(8000, 1)
        assertTrue(c.add(pcm(8000 * 3, 1)))
        assertEquals(3.0, c.seconds, 0.0)
        assertFalse(c.trimmed)
        assertFalse(c.full)
    }

    @Test
    fun `a longer sound keeps its first 29 seconds and says it was trimmed`() {
        val c = PcmCollector(8000, 2)
        // 40 s in 1 s pieces, as a decoder hands them.
        var pieces = 0
        while (pieces < 40 && c.add(pcm(8000, 2))) pieces++
        assertTrue(c.full)
        assertEquals(29.0, c.seconds, 0.0)
        assertEquals(RingPcm.maxFrames(8000), c.frames)
        // Exactly full after a piece, and the file goes on: trimmed too.
        assertFalse(c.trimmed)
        c.more()
        assertTrue(c.trimmed)
    }

    @Test
    fun `a piece across the limit is cut inside`() {
        val c = PcmCollector(1000, 1, maxSeconds = 1.0)
        assertFalse(c.add(pcm(1500, 1)))
        assertEquals(1000L, c.frames)
        assertTrue(c.trimmed)
        assertEquals(44 + 1000 * 2, c.wav().size)
    }

    @Test
    fun `more channels become their first two`() {
        val c = PcmCollector(1000, 6)
        c.add(pcm(2, 6))
        assertEquals(2, c.channels)
        val wav = c.wav()
        assertEquals(2, le16(wav, 22))
        val samples = (0 until 4).map { le16(wav, 44 + it * 2) }
        assertEquals(listOf(0, 1, 10, 11), samples)
    }

    @Test
    fun `the header is 16-bit PCM RIFF`() {
        val h = RingPcm.header(44100, 2, 1000)
        assertArrayEquals("RIFF".toByteArray(), h.copyOfRange(0, 4))
        assertEquals(1036, le32(h, 4))
        assertArrayEquals("WAVEfmt ".toByteArray(), h.copyOfRange(8, 16))
        assertEquals(1, le16(h, 20))
        assertEquals(44100, le32(h, 24))
        assertEquals(44100 * 4, le32(h, 28))
        assertEquals(4, le16(h, 32))
        assertEquals(16, le16(h, 34))
        assertArrayEquals("data".toByteArray(), h.copyOfRange(36, 40))
        assertEquals(1000, le32(h, 40))
    }

    @Test
    fun `the id is the content's and names only our files`() {
        val a = RingPcm.id(byteArrayOf(1, 2, 3))
        assertEquals(8, a.length)
        assertEquals(a, RingPcm.id(byteArrayOf(1, 2, 3)))
        assertFalse(a == RingPcm.id(byteArrayOf(1, 2, 4)))
        assertTrue(RingPcm.isOurName("camstead-ring-$a.wav"))
        for (bad in listOf(
            "../camstead-ring-$a.wav", "camstead-ring-$a.wav/x", "camstead-ring-ABCDEF01.wav",
            "camstead-ring-$a.mp3", "camstead-ring-1234567.wav", "ring.wav", "",
        )) {
            assertFalse(bad, RingPcm.isOurName(bad))
        }
    }
}
