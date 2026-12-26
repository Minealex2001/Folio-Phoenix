package app.folio

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.Fetching
import app.folio.core.NewVersion
import app.folio.core.Problem
import app.folio.core.Updates
import app.folio.core.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.security.MessageDigest

/**
 * A newer Folio, while it is not in a store: it is told at the start, in the settings and with a notice, and Android's own
 * installer puts it in place. What is brought has been checked by the core (`crates/mobile/src/update.rs`).
 */
class Renew(private val app: FolioPhone) {
    private val scope = MainScope()
    /** Not that of the notebooks: a download takes minutes. */
    private val work = Dispatchers.IO.limitedParallelism(1)
    // The texts are in its language once the core is there.
    private val core by lazy { app.folio; Updates(app.filesDir.path, BuildConfig.VERSION_NAME, BuildConfig.DEBUG) }
    private val notices = app.getSystemService(NotificationManager::class.java)
    private val prefs = app.getSharedPreferences("renew", Context.MODE_PRIVATE)

    /** A store brings the new ones by itself. */
    val ours: Boolean by lazy { runCatching { if (Build.VERSION.SDK_INT >= 30) app.packageManager.getInstallSourceInfo(app.packageName).installingPackageName else @Suppress("DEPRECATION") app.packageManager.getInstallerPackageName(app.packageName) }.getOrNull() != "com.android.vending" }

    var offer: NewVersion? by mutableStateOf(null)
        internal set
    /** Its sheet is seen. */
    var open by mutableStateOf(false)
    var looking by mutableStateOf(false)
        private set
    /** What there was to say the last time somebody asked. */
    var said: String? by mutableStateOf(null)
        private set
    var failed: String? by mutableStateOf(null)
        internal set
    var fetching by mutableStateOf(false)
        internal set
    /** How much of it is here, from 0 to 1. */
    var part by mutableFloatStateOf(0f)
        internal set

    private var looked = false
    @Volatile private var stopped = false

    /** [asked]: somebody wants to know; otherwise it is silent, and only now and then. */
    fun look(asked: Boolean = false) {
        if (!ours || looking || fetching) return
        val first = !looked
        looked = true
        looking = asked
        scope.launch {
            try {
                val c = withContext(work) { if (asked || first || core.due()) core.check() else null } ?: return@launch
                offer = c.offer
                if (asked) { said = c.said.ifEmpty { null }; open = c.offer != null }
            } catch (e: Problem) {
                if (asked) said = e.said
            } finally {
                looking = false
            }
        }
    }

    /** With the app closed: a notice, once for each version. */
    suspend fun meanwhile() {
        if (!ours) return
        val new = withContext(work) { runCatching { if (core.due()) core.check().offer else null }.getOrNull() } ?: return
        withContext(Dispatchers.Main) { offer = new }
        if (app.front || prefs.getString("told", null) == new.version || !notices.areNotificationsEnabled()) return
        prefs.edit().putString("told", new.version).apply()
        notices.createNotificationChannel(NotificationChannel(CHANNEL, tr("mobile-update"), NotificationManager.IMPORTANCE_LOW))
        val to = Intent(app, MainActivity::class.java).setAction(MainActivity.UPDATE).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        notices.notify(CHANNEL, 0, Notification.Builder(app, CHANNEL)
            .setSmallIcon(R.drawable.notice)
            .setContentTitle(tr("mobile-update-new"))
            .setContentText(new.version)
            .setAutoCancel(true)
            .setContentIntent(PendingIntent.getActivity(app, 0, to, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            .build())
    }

    /** From the notice: it may be from a Folio that was closed since. */
    fun show() { if (offer != null) open = true else look(true) }

    fun get() {
        if (fetching) return
        // Android closes the app to put the new one in its place.
        if (app.meets.going != null) { failed = tr("mobile-update-busy"); return }
        failed = null
        part = 0f
        stopped = false
        fetching = true
        scope.launch {
            try {
                val path = withContext(work) {
                    core.fetch(object : Fetching {
                        override fun at(done: ULong, total: ULong): Boolean {
                            part = if (total == 0uL) 0f else (done.toDouble() / total.toDouble()).toFloat()
                            return !stopped
                        }
                    })
                } ?: return@launch
                val file = File(path)
                failed = when {
                    app.meets.going != null -> tr("mobile-update-busy")
                    !withContext(Dispatchers.IO) { same(file) } -> tr("mobile-update-other-key")
                    !Lent.show(app, file, false) -> tr("mobile-update-cant")
                    else -> null
                }
            } catch (e: Problem) {
                failed = e.said
            } finally {
                fetching = false
            }
        }
    }

    fun stop() { stopped = true }

    /** Signed with the key of this one: Android would only say that it cannot be installed. */
    private fun same(file: File): Boolean {
        val mine = certificate(app) ?: return true
        val its = runCatching {
            if (Build.VERSION.SDK_INT >= 33) app.packageManager.getPackageArchiveInfo(file.path, PackageManager.PackageInfoFlags.of(PackageManager.GET_SIGNING_CERTIFICATES.toLong()))
            else @Suppress("DEPRECATION") app.packageManager.getPackageArchiveInfo(file.path, PackageManager.GET_SIGNING_CERTIFICATES)
        }.getOrNull()?.signingInfo ?: return true
        val all = listOfNotNull(its.apkContentsSigners, its.signingCertificateHistory).flatMap { it.toList() }
        return all.isEmpty() || all.any { MessageDigest.getInstance("SHA-256").digest(it.toByteArray()).contentEquals(mine) }
    }

    private companion object { const val CHANNEL = "updates" }
}
