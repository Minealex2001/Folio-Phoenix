package app.folio

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.widget.RemoteViews
import app.folio.core.Notebook
import app.folio.core.tr
import app.folio.core.trWith
import app.folio.ui.dayText
import app.folio.ui.longDay
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.time.LocalDate

/**
 * The tasks of today on the home screen. What it shows is written down when the tasks are read, and only while there is
 * a widget; of a notebook with a password, only how many there are.
 *
 * https://developer.android.com/develop/ui/views/appwidgets
 */
class Today(private val app: FolioPhone) {
    private val file = File(app.noBackupFilesDir, "today.json")
    private val widgets = AppWidgetManager.getInstance(app)
    private val ours get() = widgets.getAppWidgetIds(ComponentName(app, TodayWidget::class.java))

    /** Away from the interface's thread. */
    @Synchronized
    fun write(n: Notebook) {
        if (ours.isEmpty()) return forget()
        val today = LocalDate.now()
        val until = "${today.plusDays(7)}"
        val private = n.private()
        // Those of the next days too: tomorrow, without anybody opening Folio, they are the ones of today.
        val tasks = n.tasks(false, "$today").filter { it.due != null && it.due!! <= until }.map {
            JSONObject(mapOf("due" to it.due, "minute" to (it.minute?.toInt() ?: -1)) + if (private) emptyMap() else mapOf("page" to it.page, "block" to it.block, "text" to it.text, "real" to it.real))
        }
        val tmp = File(file.path + ".tmp")
        tmp.writeText(JSONObject(mapOf("notebook" to n.id(), "private" to private, "tasks" to JSONArray(tasks))).toString())
        tmp.renameTo(file)
        draw()
    }

    /** The notebook is not on this phone any more. */
    @Synchronized
    fun forget(id: String) {
        if (read()?.optString("notebook") != id) return
        file.delete()
        draw()
    }

    @Synchronized
    fun forget() {
        file.delete()
    }

    @Synchronized
    fun draw() = ours.forEach { widgets.updateAppWidget(it, look(widgets.getAppWidgetOptions(it))) }

    /** Ticked there: at once, before the notebook has it. */
    @Synchronized
    fun ticked(block: String) {
        val all = read() ?: return
        val l = all.getJSONArray("tasks")
        for (i in 0 until l.length()) l.getJSONObject(i).let { if (it.optString("block") == block) it.put("done", true) }
        file.writeText(all.toString())
        draw()
    }

    private fun read(): JSONObject? = try { JSONObject(file.readText()) } catch (_: Exception) { null }

    fun look(size: Bundle?): RemoteViews {
        val today = LocalDate.now()
        val v = RemoteViews(app.packageName, R.layout.today)
        v.setTextViewText(R.id.title, tr("mobile-today"))
        v.setTextViewText(R.id.day, longDay(today))
        v.setContentDescription(R.id.add, tr("mobile-new-task"))
        v.setOnClickPendingIntent(R.id.add, window(Intent(MainActivity.TASK)))
        v.setOnClickPendingIntent(R.id.head, window(Intent(MainActivity.TASKS)))
        v.removeAllViews(R.id.rows)
        fun word(t: String) = v.addView(R.id.rows, RemoteViews(app.packageName, R.layout.today_word).apply { setTextViewText(R.id.word, t); setOnClickPendingIntent(R.id.word, window(Intent(MainActivity.TASKS))) })
        val all = read() ?: return v.also { word(tr("mobile-widget-open")) }
        val l = all.getJSONArray("tasks")
        val tasks = List(l.length()) { l.getJSONObject(it) }.filter { it.getString("due") <= "$today" }.sortedWith(compareBy({ it.getString("due") }, { it.getInt("minute").let { m -> if (m < 0) 9999 else m } }))
        if (tasks.isEmpty()) return v.also { word(tr("mobile-widget-none")) }
        if (all.getBoolean("private")) return v.also { word(trWith("mobile-widget-count", "n", "${tasks.size}")) }
        // As many as there is room for, and how many more.
        val tall = size?.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT)?.takeIf { it > 0 } ?: 220
        val room = ((tall - 70) / 44).coerceIn(1, 14)
        val shown = if (tasks.size <= room) tasks else tasks.take(maxOf(1, room - 1))
        for (t in shown) {
            val r = RemoteViews(app.packageName, R.layout.today_row)
            val late = t.getString("due") < "$today"
            val done = t.optBoolean("done")
            val (page, block) = t.getString("page") to t.getString("block")
            r.setTextViewText(R.id.text, t.getString("text"))
            r.setImageViewResource(R.id.tick, if (done) R.drawable.w_done else R.drawable.w_open)
            r.setContentDescription(R.id.tick, tr("mobile-widget-tick"))
            if (done) r.color(R.id.text, R.color.w_second)
            if (late) r.color(R.id.time, R.color.w_late)
            r.setTextViewText(R.id.time, if (late) dayText(t.getString("due")) else t.getInt("minute").let { if (it < 0) "" else "%d:%02d".format(it / 60, it % 60) })
            r.setOnClickPendingIntent(R.id.row, window(Intent(block).putExtra(Reminders.NOTEBOOK, all.getString("notebook")).putExtra(Reminders.PAGE, page)))
            if (!done) r.setOnClickPendingIntent(R.id.tick, PendingIntent.getBroadcast(app, 0, Intent(app, Tick::class.java).setData(Uri.parse("folio:$block")).putExtra(Reminders.PAGE, page).putExtra("real", t.getBoolean("real")), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            v.addView(R.id.rows, r)
        }
        if (shown.size < tasks.size && room > 1) word(trWith("mobile-widget-more", "n", "${tasks.size - shown.size}"))
        return v
    }

    /** From Android 12 on, light or dark as the home screen is at each moment. */
    private fun RemoteViews.color(view: Int, color: Int) = if (Build.VERSION.SDK_INT >= 31) setColor(view, "setTextColor", color) else setTextColor(view, app.getColor(color))

    private fun window(i: Intent) = PendingIntent.getActivity(app, 0, i.setClass(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    /** Holding the icon of the app. In the language of Folio, which is not always that of the phone. */
    fun shortcuts() {
        val s = app.getSystemService(ShortcutManager::class.java)
        fun one(action: String, name: String, icon: Int) = ShortcutInfo.Builder(app, action).setShortLabel(tr(name)).setIcon(Icon.createWithResource(app, icon)).setIntent(Intent(action).setClass(app, MainActivity::class.java)).build()
        runCatching { s.dynamicShortcuts = listOf(one(MainActivity.TASK, "mobile-shortcut-task", R.drawable.s_task), one(MainActivity.PAGE, "mobile-cmd-page", R.drawable.s_note), one(MainActivity.SEARCH, "mobile-search", R.drawable.s_search)) }
    }
}

/** With the language of Folio there, and away from the interface's thread. */
private fun BroadcastReceiver.away(context: Context, f: (FolioPhone) -> Unit) {
    val app = context.applicationContext as FolioPhone
    val done = goAsync()
    Thread {
        try {
            app.folio
            f(app)
        } finally {
            done?.finish()
        }
    }.start()
}

class TodayWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = away(context) {
        it.today.draw()
        // The first one: what there is has to be read.
        if (it.watched) it.said.tryEmit(Said.Changed(emptySet(), true)) else Meanwhile.now(it)
    }

    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) = away(context) { it.today.draw() }

    override fun onDisabled(context: Context) = (context.applicationContext as FolioPhone).today.forget()
}

/** A task ticked in the widget. */
class Tick : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val block = intent.data?.schemeSpecificPart ?: return
        val page = intent.getStringExtra(Reminders.PAGE) ?: return
        val real = intent.getBooleanExtra("real", true)
        away(context) {
            it.today.ticked(block)
            if (it.watched) it.said.tryEmit(Said.Ticked(page, block, real)) else Meanwhile.now(it, page, block, real)
        }
    }
}
