package com.mycamstead.app.hub

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Log
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.security.InvalidKeyException
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The phone hub's key (ADR 0044): 32 bytes the app makes once
 * (`lib/core/hub/phone_hub_key.dart`) and the hub inside the app seals its
 * camera passwords and other secrets with. It's kept wrapped by an AES-256
 * key that the Android Keystore holds and never lets out, in the app's
 * no-backup folder (`no_backup/phone-hub.key`: version, IV, AES-GCM of the
 * key). [HubService] reads it at boot, with no Dart running.
 *
 * Never logged, never in the service's saved config.
 */
object HubKey {
    private const val TAG = "camstead-hub"
    private const val ALIAS = "camstead_phone_hub"
    private const val FILE = "phone-hub.key"
    private const val VERSION: Byte = 1
    private const val KEY_LEN = 32
    private const val IV_LEN = 12
    private const val TAG_BITS = 128
    private val AAD = "camstead-phone-hub-key-v1".toByteArray()

    /** The key, or null when there's none: never kept, or gone for good. */
    @Synchronized
    fun read(context: Context): ByteArray? {
        val file = file(context)
        if (!file.exists()) return null
        val bytes = file.readBytes()
        return try {
            if (bytes.size != 1 + IV_LEN + KEY_LEN + TAG_BITS / 8 || bytes[0] != VERSION) {
                throw Gone("a file this version can't read")
            }
            val wrapping = wrappingKey(create = false) ?: throw Gone("the Keystore has no key for it")
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, wrapping, GCMParameterSpec(TAG_BITS, bytes, 1, IV_LEN))
            cipher.updateAAD(AAD)
            cipher.doFinal(bytes, 1 + IV_LEN, bytes.size - 1 - IV_LEN)
        } catch (e: Exception) {
            if (!gone(e)) throw e
            // It can never be read again (the Keystore lost its key, say):
            // the hub asks for the cameras' passwords once the app makes a
            // new one.
            Log.w(TAG, "the phone hub's key can't be unwrapped any more: ${e.javaClass.simpleName}")
            file.delete()
            null
        }
    }

    /** Keeps [key] unless one is kept already; answers the one kept. */
    @Synchronized
    fun keep(context: Context, key: ByteArray): ByteArray {
        read(context)?.let { return it }
        require(key.size == KEY_LEN) { "the phone hub's key is $KEY_LEN bytes" }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, checkNotNull(wrappingKey(create = true)))
        cipher.updateAAD(AAD)
        val sealed = cipher.doFinal(key)
        val iv = cipher.iv
        check(iv.size == IV_LEN) { "the Keystore gave a ${iv.size}-byte IV" }
        val file = file(context)
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, "$FILE.tmp")
        FileOutputStream(tmp).use {
            it.write(byteArrayOf(VERSION) + iv + sealed)
            it.fd.sync()
        }
        if (!tmp.renameTo(file)) throw IOException("the phone hub's key couldn't be kept")
        return key
    }

    private fun file(context: Context) = File(context.noBackupFilesDir, FILE)

    private class Gone(message: String) : Exception(message)

    private fun gone(e: Exception) = e is Gone || e is AEADBadTagException ||
        e is KeyPermanentlyInvalidatedException || e is UnrecoverableKeyException ||
        e is InvalidKeyException

    private fun wrappingKey(create: Boolean): SecretKey? {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val existing = try {
            store.getKey(ALIAS, null) as? SecretKey
        } catch (e: UnrecoverableKeyException) {
            if (!create) throw e
            store.deleteEntry(ALIAS)
            null
        }
        if (existing != null || !create) return existing
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }
}
