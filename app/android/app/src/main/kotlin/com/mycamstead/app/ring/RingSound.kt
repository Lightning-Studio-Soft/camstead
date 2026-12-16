package com.mycamstead.app.ring

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.database.Cursor
import android.database.MatrixCursor
import android.media.AudioFormat
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.OpenableColumns
import java.io.File

/** Nothing the phone can decode as sound. */
class UnsupportedSound : Exception()

/** A picked file made into the ring's sound (ADR 0119). */
data class PreparedSound(
    val file: File,
    val uri: Uri,
    val id: String,
    val seconds: Double,
    val trimmed: Boolean,
)

/**
 * Decodes a picked file's first [RingPcm.MAX_SECONDS] to a 16-bit WAV in
 * the app's files (`ring_sounds/camstead-ring-<id>.wav`), served to the
 * notification system by [RingSoundProvider]: the Doorbell channel made
 * for it plays it (lib/core/push/ring_sound.dart).
 */
object RingSound {
    fun dir(context: Context) = File(context.filesDir, "ring_sounds").apply { mkdirs() }

    fun authority(context: Context) = "${context.packageName}.ringsound"

    fun uri(context: Context, name: String): Uri =
        Uri.parse("content://${authority(context)}/$name")

    fun prepare(context: Context, source: File): PreparedSound {
        val pcm = decode(source)
        val wav = pcm.wav()
        val id = RingPcm.id(wav)
        val name = "${RingPcm.PREFIX}$id.${RingPcm.EXTENSION}"
        val dir = dir(context)
        val tmp = File(dir, "$name.part")
        tmp.writeBytes(wav)
        val file = File(dir, name)
        if (!tmp.renameTo(file)) {
            tmp.delete()
            throw UnsupportedSound()
        }
        val uri = uri(context, name)
        // The notification system grants itself the channel's sound when a
        // ring shows (we may grant it); SystemUI's player reads it.
        context.grantUriPermission(
            "com.android.systemui", uri, Intent.FLAG_GRANT_READ_URI_PERMISSION,
        )
        return PreparedSound(file, uri, id, pcm.seconds, pcm.trimmed)
    }

    /** MediaExtractor and MediaCodec: whatever the phone can play. */
    private fun decode(source: File): PcmCollector {
        val extractor = MediaExtractor()
        try {
            try {
                extractor.setDataSource(source.path)
            } catch (e: Exception) {
                throw UnsupportedSound()
            }
            val track = (0 until extractor.trackCount).firstOrNull {
                extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME)
                    ?.startsWith("audio/") == true
            } ?: throw UnsupportedSound()
            extractor.selectTrack(track)
            val format = extractor.getTrackFormat(track)
            val mime = format.getString(MediaFormat.KEY_MIME)!!
            val codec = try {
                MediaCodec.createDecoderByType(mime).apply {
                    configure(format, null, null, 0)
                    start()
                }
            } catch (e: Exception) {
                throw UnsupportedSound()
            }
            try {
                return run(extractor, codec, format)
            } catch (e: UnsupportedSound) {
                throw e
            } catch (e: Exception) {
                throw UnsupportedSound()
            } finally {
                runCatching { codec.stop() }
                codec.release()
            }
        } finally {
            extractor.release()
        }
    }

    private fun run(extractor: MediaExtractor, codec: MediaCodec, format: MediaFormat): PcmCollector {
        var rate = format.getInteger(MediaFormat.KEY_SAMPLE_RATE)
        var channels = format.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
        var pcm: PcmCollector? = null
        val info = MediaCodec.BufferInfo()
        var inputDone = false
        val giveUp = SystemClock.elapsedRealtime() + 20_000
        while (SystemClock.elapsedRealtime() < giveUp) {
            if (!inputDone) {
                val i = codec.dequeueInputBuffer(10_000)
                if (i >= 0) {
                    val n = extractor.readSampleData(codec.getInputBuffer(i)!!, 0)
                    if (n < 0) {
                        codec.queueInputBuffer(i, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                        inputDone = true
                    } else {
                        codec.queueInputBuffer(i, 0, n, extractor.sampleTime, 0)
                        extractor.advance()
                    }
                }
            }
            val o = codec.dequeueOutputBuffer(info, 10_000)
            if (o == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                val out = codec.outputFormat
                rate = out.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                channels = out.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                if (out.containsKey(MediaFormat.KEY_PCM_ENCODING) &&
                    out.getInteger(MediaFormat.KEY_PCM_ENCODING) != AudioFormat.ENCODING_PCM_16BIT
                ) {
                    throw UnsupportedSound()
                }
            } else if (o >= 0) {
                val collector = pcm ?: PcmCollector(rate, channels).also { pcm = it }
                if (collector.full) {
                    if (info.size > 0) collector.more()
                } else if (info.size > 0) {
                    val buffer = codec.getOutputBuffer(o)!!
                    buffer.position(info.offset)
                    val bytes = ByteArray(info.size)
                    buffer.get(bytes)
                    collector.add(bytes)
                }
                codec.releaseOutputBuffer(o, false)
                val end = info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0
                if (end) break
                if (collector.full && !inputDone && extractor.sampleTime >= 0) {
                    collector.more()
                    break
                }
            }
        }
        val done = pcm
        if (done == null || done.frames == 0L) throw UnsupportedSound()
        return done
    }
}

/**
 * The ring's sound for the notification system: only the app's own WAVs,
 * read only. Not exported; the system reads through the grant.
 */
class RingSoundProvider : ContentProvider() {
    override fun onCreate() = true

    private fun fileOf(uri: Uri): File? {
        val name = uri.lastPathSegment ?: return null
        if (uri.pathSegments.size != 1 || !RingPcm.isOurName(name)) return null
        val ctx = context ?: return null
        return File(RingSound.dir(ctx), name).takeIf { it.isFile }
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw SecurityException("read only")
        val file = fileOf(uri) ?: throw java.io.FileNotFoundException(uri.toString())
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun getType(uri: Uri) = if (fileOf(uri) != null) "audio/wav" else null

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?,
    ): Cursor? {
        val file = fileOf(uri) ?: return null
        return MatrixCursor(arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)).apply {
            addRow(arrayOf<Any>(file.name, file.length()))
        }
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?) = 0

    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<out String>?,
    ) = 0
}
