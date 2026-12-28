package app.folio

import android.Manifest
import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import app.folio.core.Notebook
import app.folio.core.Reminder
import app.folio.core.tr
import app.folio.core.trWith
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId

/**
 * Tells the person about their tasks and events at their time, with the app closed too. What there is to tell is written down each
 * time the tasks are read, and Android wakes the app for the next one: nothing runs meanwhile.
 *
 * https://developer.android.com/develop/background-work/services/alarms
 */
class Reminders(private val app: Context) {
    private val file = File(app.noBackupFilesDir, "reminders.json")
    private val notices = app.getSystemService(NotificationManager::class.java)

    private class Entry(val notebook: String, val page: String, val block: String, val title: String, val text: String, val day: String, val minute: Int, val on: String) {
        val key get() = "$block $day $minute"
        /** Where the phone is now: a task at nine is at nine after a flight too. */
        fun at(): Long = LocalDateTime.of(LocalDate.parse(day), LocalTime.of(minute / 60, minute % 60)).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
    }

    fun allowed(): Boolean = notices.areNotificationsEnabled()

    /** There is something to tell and the person was never asked whether they want it. */
    @get:Synchronized
    val unasked: Boolean
        get() = Build.VERSION.SDK_INT >= 33 && app.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED && prefs.getBoolean("ask", true) && read().isNotEmpty()

    private val prefs = app.getSharedPreferences("reminders", Context.MODE_PRIVATE)

    fun asked() = prefs.edit().putBoolean("ask", false).apply()

    /** The notebook is not on this phone any more. */
    @Synchronized
    fun forget(id: String) {
        write(read().filter { it.notebook != id })
        for (n in notices.activeNotifications) if (n.notification.extras.getString(NOTEBOOK) == id) notices.cancel(n.tag, 0)
        next()
    }

    /** Reads again those of [notebook]; the other notebooks keep theirs. Away from the interface's thread. */
    @Synchronized
    fun plan(notebook: Notebook) {
        val today = LocalDate.now().toString()
        val list = notebook.reminders(today)
        // Those of before whose time has come first: what is new and already past is not told.
        tell()
        val id = notebook.id()
        write(read().filter { it.notebook != id && it.day >= today } + list.map { entry(id, it) })
        val left = list.map { it.block }.toSet()
        // Done, deleted or moved: its notice goes.
        for (n in notices.activeNotifications) if (n.tag != null && n.tag !in left && n.notification.extras.getString(NOTEBOOK) == id) notices.cancel(n.tag, 0)
        next()
    }

    private fun entry(notebook: String, r: Reminder): Entry {
        val time = "%d:%02d".format(r.minute.toInt() / 60, r.minute.toInt() % 60)
        return Entry(notebook, r.page, r.block, r.text.ifBlank { tr("mobile-notice-task") }, r.note ?: trWith("cal-alarms-due-now", "time", time), r.day, r.minute.toInt(), r.on.orEmpty())
    }

    /** Tells those whose time has come, and sets the alarm of the next. */
    @Synchronized
    fun wake() {
        tell()
        next()
    }

    private fun tell() {
        val now = System.currentTimeMillis()
        // Off all night, the phone says in the morning what it missed; not what it missed on a holiday.
        val since = maxOf(prefs.getLong("told", now), now - 24 * 3_600_000L)
        prefs.edit().putLong("told", now).apply()
        if (!allowed()) return
        for (e in read()) if (e.at() in (since + 1)..now) show(e)
    }

    private fun next() {
        val now = System.currentTimeMillis()
        val at = read().map { it.at() }.filter { it > now }.minOrNull()
        val alarms = app.getSystemService(AlarmManager::class.java)
        val wake = PendingIntent.getBroadcast(app, 0, Intent(app, Wake::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        when {
            at == null -> alarms.cancel(wake)
            Build.VERSION.SDK_INT < 31 || alarms.canScheduleExactAlarms() -> alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, wake)
            else -> alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, wake)
        }
    }

    private fun show(e: Entry) {
        notices.createNotificationChannel(NotificationChannel(CHANNEL, tr("mobile-notices"), NotificationManager.IMPORTANCE_HIGH))
        val open = Intent(app, MainActivity::class.java).putExtra(NOTEBOOK, e.notebook).putExtra(PAGE, e.page).putExtra(DAY, e.on).setAction(e.key).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        fun notice(title: String, text: String) = Notification.Builder(app, CHANNEL)
            .setSmallIcon(R.drawable.notice)
            .setContentTitle(title)
            .setContentText(text)
            .setCategory(Notification.CATEGORY_REMINDER)
            .setAutoCancel(true)
        val n = notice(e.title, e.text)
            .setContentIntent(PendingIntent.getActivity(app, 0, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            // On a locked screen, only that there is one, for who set their phone so.
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(notice(tr(if (e.page.isEmpty()) "mobile-notice-event" else "mobile-notice-task"), "").build())
            .build()
        n.extras.putString(NOTEBOOK, e.notebook)
        notices.notify(e.block, 0, n)
    }

    private fun read(): List<Entry> = try {
        val all = JSONArray(file.readText())
        List(all.length()) { all.getJSONObject(it) }.map { Entry(it.getString("notebook"), it.getString("page"), it.getString("block"), it.getString("title"), it.getString("text"), it.getString("day"), it.getInt("minute"), it.optString("on")) }
    } catch (_: Exception) {
        emptyList()
    }

    private fun write(list: List<Entry>) {
        val all = JSONArray(list.map { JSONObject(mapOf("notebook" to it.notebook, "page" to it.page, "block" to it.block, "title" to it.title, "text" to it.text, "day" to it.day, "minute" to it.minute, "on" to it.on)) })
        val tmp = File(file.path + ".tmp")
        tmp.writeText(all.toString())
        tmp.over(file)
    }

    companion object {
        const val NOTEBOOK = "app.folio.notebook"
        const val PAGE = "app.folio.page"
        const val DAY = "app.folio.day"
        private const val CHANNEL = "tasks"
    }
}

/** An alarm, or what makes Android forget them: the phone started, its clock or its place changed, a new version. */
class Wake : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as FolioPhone
        val done = goAsync()
        Thread {
            try {
                // The texts are in its language once it is there.
                app.folio
                app.reminders.wake()
                if (intent.action == Intent.ACTION_BOOT_COMPLETED || intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) app.oye.remind()
            } finally {
                done.finish()
            }
        }.start()
    }
}
