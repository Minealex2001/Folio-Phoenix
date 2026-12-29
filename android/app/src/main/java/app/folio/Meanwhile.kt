package app.folio

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import app.folio.core.CalWhich
import app.folio.core.SyncLook
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.util.concurrent.TimeUnit

/**
 * With the app closed, brings now and then what other devices wrote, and with it the tasks to tell. The notebook that was
 * open last and those of the widgets; one with a password stays shut. Android decides when, 15 minutes apart at least.
 *
 * https://developer.android.com/develop/background-work/background-tasks/persistent
 */
class Meanwhile(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val app = applicationContext as FolioPhone
        app.renew.meanwhile()
        if (app.taken || app.meets.going != null) return Result.success()
        // Those that are locked, sealed as they are.
        if (app.folio.cloudLockedSync()) withContext(app.calls) { if (!app.taken && app.folio.resume() != null) app.folio.deliverLocked() }
        // Those of the widgets too, one after another.
        val all = withContext(app.calls) {
            if (app.taken || app.folio.resume() == null) emptyList()
            else (listOfNotNull(app.folio.notebooksHere().firstOrNull()?.id) + app.widgets.shown()).distinct()
        }
        all.forEachIndexed { i, id -> if (!app.taken && !isStopped) one(app, id, i == 0) }
        return Result.success()
    }

    private suspend fun one(app: FolioPhone, id: String, last: Boolean) {
        val notebook = withContext(app.calls) { if (app.taken) null else runCatching { app.folio.visit(id) }.getOrNull() } ?: return
        withContext(app.calls) { runCatching { app.widgets.write(notebook) } }
        // Calendars of accounts and subscriptions, those that are due.
        withContext(Dispatchers.IO) { runCatching { notebook.calRead(CalWhich.DUE) } }
        // Boards of Jira, GitHub… and what the channels are told.
        withContext(Dispatchers.IO) { runCatching { notebook.linkDesk().use { it.look(false) } } }
        // Not at the first «done»: that is from before asking the server.
        var calm = 0
        for (i in 0 until 90) {
            if (app.taken || isStopped) break
            delay(500)
            when (app.folio.state().look) {
                SyncLook.DONE -> if (++calm >= 4) break
                SyncLook.WORKING -> calm = 0
                else -> if (i > 20) break
            }
        }
        // Quill learns, if a model was chosen for it: what other devices learnt is here by now. It goes up before it shuts.
        val learnt = if (app.taken || isStopped) 0u else withContext(Dispatchers.IO) { runCatching { notebook.quillLearn(true) }.getOrDefault(0u) }
        if (learnt > 0u) for (i in 0 until 40) {
            if (app.taken || isStopped) break
            delay(500)
            if (i > 2 && app.folio.state().look == SyncLook.DONE) break
        }
        withContext(app.calls) {
            if (!app.taken) {
                runCatching {
                    if (last) app.reminders.plan(notebook)
                    app.widgets.write(notebook)
                }
                app.folio.closeNotebook()
            }
        }
    }

    companion object {
        /** At once, one after another, with or without network. */
        fun now(context: Context) {
            WorkManager.getInstance(context).enqueueUniqueWork("now", ExistingWorkPolicy.APPEND_OR_REPLACE, OneTimeWorkRequestBuilder<Meanwhile>().build())
        }

        fun often(context: Context) {
            val work = PeriodicWorkRequestBuilder<Meanwhile>(30, TimeUnit.MINUTES)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).setRequiresBatteryNotLow(true).build())
                .build()
            WorkManager.getInstance(context).enqueueUniquePeriodicWork("sync", ExistingPeriodicWorkPolicy.KEEP, work)
        }
    }
}
