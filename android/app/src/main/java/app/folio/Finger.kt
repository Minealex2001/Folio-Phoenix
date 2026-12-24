package app.folio

import android.app.Activity
import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import androidx.annotation.RequiresApi
import app.folio.core.tr
import app.folio.core.trWith
import kotlinx.coroutines.suspendCancellableCoroutine
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlin.coroutines.resume

/** How asking for the finger ended. */
sealed interface Touched {
    class Yes(val secret: ByteArray) : Touched
    data object No : Touched
    /** Another finger was added to the phone, or the key is gone: only the password opens it now. */
    data object Gone : Touched
}

/**
 * What opens a notebook, in a file encrypted with a key of the Keystore that only works right after a finger
 * (or a face, where Android takes it for as safe), once each time. A new finger in the phone ends it.
 * https://developer.android.com/identity/sign-in/biometric-auth
 */
class Finger(private val ctx: Context) {
    private val dir = File(ctx.noBackupFilesDir, "finger")

    val can: Boolean
        get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && ctx.getSystemService(BiometricManager::class.java)?.canAuthenticate(BIOMETRIC_STRONG) == BiometricManager.BIOMETRIC_SUCCESS

    fun has(name: String) = file(name).exists()

    /** Keep [secret] under [name]; the finger is asked for. */
    suspend fun keep(screen: Activity, name: String, secret: ByteArray, notebook: String): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R || !can) return false
        return try {
            val seal = Cipher.getInstance(CIPHER).apply { init(Cipher.ENCRYPT_MODE, make(name)) }
            val c = touch(screen, seal, notebook) ?: return false.also { drop(name) }
            c.updateAAD(name.toByteArray())
            dir.mkdirs()
            file(name).writeBytes(c.iv + c.doFinal(secret))
            true
        } catch (_: Exception) {
            drop(name)
            false
        }
    }

    suspend fun open(screen: Activity, name: String, notebook: String): Touched {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return Touched.Gone
        return try {
            val all = file(name).readBytes()
            val key = store().getKey(NAME + name, null) as SecretKey? ?: return Touched.Gone.also { drop(name) }
            val open = Cipher.getInstance(CIPHER).apply { init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, all, 0, IV)) }
            val c = touch(screen, open, notebook) ?: return Touched.No
            c.updateAAD(name.toByteArray())
            Touched.Yes(c.doFinal(all, IV, all.size - IV))
        } catch (_: KeyPermanentlyInvalidatedException) {
            drop(name)
            Touched.Gone
        } catch (_: Exception) {
            Touched.No
        }
    }

    fun drop(name: String) {
        file(name).delete()
        runCatching { store().deleteEntry(NAME + name) }.getOrNull()
    }

    private fun file(name: String) = File(dir, name.filter(Char::isLetterOrDigit))

    private fun store() = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    @RequiresApi(Build.VERSION_CODES.R)
    private fun make(name: String): SecretKey = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
        init(
            KeyGenParameterSpec.Builder(NAME + name, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .setUserAuthenticationRequired(true)
                .setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
                .setInvalidatedByBiometricEnrollment(true)
                .build(),
        )
    }.generateKey()

    /** The cipher, once the finger let it work. */
    @RequiresApi(Build.VERSION_CODES.R)
    private suspend fun touch(screen: Activity, cipher: Cipher, notebook: String): Cipher? = suspendCancellableCoroutine { on ->
        val stop = CancellationSignal()
        on.invokeOnCancellation { stop.cancel() }
        fun end(c: Cipher?) { if (on.isActive) on.resume(c) }
        BiometricPrompt.Builder(screen)
            .setTitle(trWith("mobile-finger-title", "name", notebook))
            .setNegativeButton(tr("mobile-use-password"), screen.mainExecutor) { _, _ -> end(null) }
            .setAllowedAuthenticators(BIOMETRIC_STRONG)
            .setConfirmationRequired(false)
            .build()
            .authenticate(BiometricPrompt.CryptoObject(cipher), stop, screen.mainExecutor, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) = end(result.cryptoObject?.cipher)
                override fun onAuthenticationError(code: Int, why: CharSequence) = end(null)
            })
    }

    private companion object {
        const val NAME = "finger/"
        const val CIPHER = "AES/GCM/NoPadding"
        const val IV = 12
    }
}
