package app.folio

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.net.http.X509TrustManagerExtensions
import android.os.Build
import android.provider.Settings
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import app.folio.core.Certificates
import app.folio.core.Folio
import app.folio.core.Listener
import app.folio.core.SyncNow
import app.folio.core.Vault
import app.folio.core.setLanguage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableSharedFlow
import java.io.ByteArrayInputStream
import java.io.File
import java.security.KeyStore
import java.security.MessageDigest
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.util.Locale
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

/** What the core says on its own. */
sealed interface Said {
    data class Changed(val pages: Set<String>, val tree: Boolean) : Said
    data object Files : Said
    data class Sync(val now: SyncNow) : Said
    data object SignedOut : Said
    data class Invitations(val said: List<String>) : Said
    data object People : Said
    /** The cursor of somebody else. */
    data object Moved : Said
    /** A comment, or something in the chat. */
    data object Talked : Said
    /** Settings of the person's changed in another device, and are here already. */
    class Liked(val language: Boolean) : Said
    /** How sharing them goes. */
    data object Synced : Said
    /** Another device wants the keys, or no longer does. */
    data object Asking : Said
    class Ticked(val it: app.folio.Ticked) : Said
}

open class FolioPhone : Application() {
    val said = MutableSharedFlow<Said>(extraBufferCapacity = 256)
    /** Every call to the core, one after another and away from the interface. */
    val calls = Dispatchers.IO.limitedParallelism(1)
    /** The screens are there: the notebook that is open is theirs. */
    @Volatile var watched = false
    /** The one of the screens. */
    @Volatile var shown: () -> app.folio.core.Notebook? = { null }
    /** The assistant is over another app, perhaps with a notebook of its own. */
    @Volatile var helping = false
    val taken get() = watched || helping
    /** Somebody is looking at it. */
    @Volatile var front = false
    val meets by lazy { Meets(this) }
    val reminders by lazy { Reminders(this) }
    val widgets by lazy { Widgets(this) }
    val renew by lazy { Renew(this) }

    val likes by lazy { Likes(this) }
    val gemini by lazy { Gemini() }
    val finger by lazy { Finger(this) }
    val oye by lazy { Oye(this) }

    private val language get() = likes.language.ifEmpty { Locale.getDefault().toLanguageTag() }

    /** In the language chosen now. */
    fun speak() = setLanguage(language)

    override fun onCreate() {
        super.onCreate()
        val before = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { t, e ->
            runCatching { app.folio.core.fell(filesDir.path, app.folio.ui.system(), android.util.Log.getStackTraceString(e)) }
            before?.uncaughtException(t, e)
        }
        Meanwhile.often(this)
        Lent.clear(this)
    }

    /** Opened by whoever asks first, away from the interface's thread. */
    val folio: Folio by lazy {
        Folio(filesDir.path, language, deviceName(), Keystore(File(noBackupFilesDir, "vault")), Trust(), Ears(said, ::liked)).also {
            it.setNano(gemini)
            watchNetwork(it)
            likes.heard = { sayLikes(it) }
            sayLikes(it)
        }
    }

    private fun sayLikes(f: Folio) = f.settingsSay(likes.said())

    private fun liked(came: List<app.folio.core.Setting>) {
        val other = likes.take(came)
        if (other) speak()
        said.tryEmit(Said.Liked(other))
    }

    private fun deviceName(): String =
        Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)?.takeIf { it.isNotBlank() } ?: "${Build.MANUFACTURER} ${Build.MODEL}"

    private fun watchNetwork(folio: Folio) {
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = folio.online(true)
            override fun onLost(network: Network) = folio.online(false)
        })
    }
}

private class Ears(private val said: MutableSharedFlow<Said>, private val liked: (List<app.folio.core.Setting>) -> Unit) : Listener {
    override fun changed(pages: List<String>, tree: Boolean) { said.tryEmit(Said.Changed(pages.toSet(), tree)) }
    override fun files() { said.tryEmit(Said.Files) }
    override fun sync(state: SyncNow) { said.tryEmit(Said.Sync(state)) }
    override fun signedOut() { said.tryEmit(Said.SignedOut) }
    override fun invitations(said: List<String>) { this.said.tryEmit(Said.Invitations(said)) }
    override fun people() { said.tryEmit(Said.People) }
    override fun moved() { said.tryEmit(Said.Moved) }
    override fun said() { said.tryEmit(Said.Talked) }
    override fun settings(came: List<app.folio.core.Setting>) = liked(came)
    override fun settingsState() { said.tryEmit(Said.Synced) }
    override fun asking() { said.tryEmit(Said.Asking) }
}

/** Android's own answer about a server's certificates, those the person added included. Its name is looked at by the core. */
private class Trust : Certificates {
    private val system: X509TrustManagerExtensions by lazy {
        val f = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
        f.init(null as KeyStore?)
        X509TrustManagerExtensions(f.trustManagers.first { it is X509TrustManager } as X509TrustManager)
    }

    override fun trusted(chain: List<ByteArray>, host: String): Boolean = try {
        val read = CertificateFactory.getInstance("X.509")
        val certs = chain.map { read.generateCertificate(ByteArrayInputStream(it)) as X509Certificate }
        system.checkServerTrusted(certs.toTypedArray(), "GENERIC", host).isNotEmpty()
    } catch (_: Exception) {
        false
    }
}

/**
 * The secrets of the account, each in a file encrypted with a key that never leaves the phone's Keystore.
 * https://developer.android.com/privacy-and-security/keystore
 */
private class Keystore(private val dir: File) : Vault {
    private val lock = Any()

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(NAME, null) as SecretKey?)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(
                KeyGenParameterSpec.Builder(NAME, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build(),
            )
        }.generateKey()
    }

    private fun file(name: String) = File(dir, MessageDigest.getInstance("SHA-256").digest(name.toByteArray()).joinToString("") { "%02x".format(it) })

    override fun get(key: String): ByteArray? = synchronized(lock) {
        try {
            val all = file(key).readBytes()
            Cipher.getInstance(CIPHER).run {
                init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, all, 0, IV))
                updateAAD(key.toByteArray())
                doFinal(all, IV, all.size - IV)
            }
        } catch (_: Exception) {
            null
        }
    }

    override fun put(key: String, value: ByteArray): Boolean = synchronized(lock) {
        try {
            dir.mkdirs()
            val c = Cipher.getInstance(CIPHER).apply { init(Cipher.ENCRYPT_MODE, key()); updateAAD(key.toByteArray()) }
            val tmp = File(dir, "tmp")
            tmp.writeBytes(c.iv + c.doFinal(value))
            tmp.renameTo(file(key))
        } catch (_: Exception) {
            false
        }
    }

    override fun delete(key: String) {
        synchronized(lock) { file(key).delete() }
    }

    private companion object {
        const val NAME = "folio"
        const val CIPHER = "AES/GCM/NoPadding"
        const val IV = 12
    }
}
