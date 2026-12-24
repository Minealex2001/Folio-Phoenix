package app.folio

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.workDataOf
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import app.folio.core.SyncLook
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.util.concurrent.TimeUnit

/**
 * With the app closed, brings now and then what other devices wrote, and with it the tasks to tell. The notebook that was
 * open last; one with a password stays shut. Android decides when, 15 minutes apart at least.
 *
 * https://developer.android.com/develop/background-work/background-tasks/persistent
 */
class Meanwhile(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val app = applicationContext as FolioPhone
        if (app.watched || app.meets.going != null) return Result.success()
        val notebook = withContext(app.calls) {
            if (app.watched || app.folio.resume() == null) null else app.folio.openLast()
        } ?: return Result.success()
        // What was ticked in the widget.
        val (page, block) = inputData.getString("page") to inputData.getString("block")
        if (page != null && block != null) withContext(app.calls) {
            runCatching { if (inputData.getBoolean("real", true)) notebook.setStatus(page, block, "done") else notebook.setDone(page, block, true) }
        }
        withContext(app.calls) { runCatching { app.today.write(notebook) } }
        // Not at the first «done»: that is from before asking the server.
        var calm = 0
        for (i in 0 until 90) {
            if (app.watched || isStopped) break
            delay(500)
            when (app.folio.state().look) {
                SyncLook.DONE -> if (++calm >= 4) break
                SyncLook.WORKING -> calm = 0
                else -> if (i > 20) break
            }
        }
        withContext(app.calls) {
            if (!app.watched) {
                app.reminders.plan(notebook)
                app.today.write(notebook)
                app.folio.closeNotebook()
            }
        }
        return Result.success()
    }

    companion object {
        /** At once, one after another, with or without network. */
        fun now(context: Context, page: String? = null, block: String? = null, real: Boolean = true) {
            val work = OneTimeWorkRequestBuilder<Meanwhile>().setInputData(workDataOf("page" to page, "block" to block, "real" to real)).build()
            WorkManager.getInstance(context).enqueueUniqueWork("now", ExistingWorkPolicy.APPEND_OR_REPLACE, work)
        }

        fun often(context: Context) {
            val work = PeriodicWorkRequestBuilder<Meanwhile>(30, TimeUnit.MINUTES)
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).setRequiresBatteryNotLow(true).build())
                .build()
            WorkManager.getInstance(context).enqueueUniquePeriodicWork("sync", ExistingPeriodicWorkPolicy.KEEP, work)
        }
    }
}
