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
import android.os.Bundle
import android.widget.RemoteViews
import app.folio.core.BlockRow
import app.folio.core.Notebook
import app.folio.core.NotebookHere
import app.folio.core.pieces
import app.folio.core.tr
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.time.LocalDate

/** The widgets there are. */
enum class Kind(val of: Class<out AppWidgetProvider>) {
    Tasks(TodayWidget::class.java),
    Quill(QuillWidget::class.java),
    Make(MakeWidget::class.java),
    Agenda(AgendaWidget::class.java),
    Page(PageWidget::class.java),
    Full(FullWidget::class.java),
}

/** How one of them was asked to be. As it comes, it is the widget Folio had before they could be chosen. */
data class Wish(
    /** [LAST], [ALL] or the id of one. */
    val notebook: String = LAST,
    /** Of the tasks: `today`, `week` or `board`. */
    val what: String = "today",
    val page: String = "",
    /** The board, in [page]. */
    val block: String = "",
    /** `auto`, `light`, `dark` or `clear`. */
    val look: String = "auto",
) {
    companion object {
        const val LAST = "last"
        const val ALL = "all"
    }
}

/** What has to be known of a notebook for its widgets. */
class Need {
    var tasks = false
    var events = false
    /** Page and block. */
    val boards = HashSet<Pair<String, String>>()
    val pages = HashSet<String>()

    fun also(k: Kind, w: Wish) = apply {
        when (k) {
            Kind.Tasks -> if (w.what == "board") boards += w.page to w.block else tasks = true
            Kind.Agenda, Kind.Full -> { tasks = true; events = true }
            Kind.Page -> if (w.page.isNotEmpty()) pages += w.page
            Kind.Quill, Kind.Make -> {}
        }
    }
}

/**
 * The widgets of the home screen. What they show is written down when a notebook is read, a file for each notebook and
 * only what its widgets use; of a notebook with a password, only how many things there are each day.
 *
 * https://developer.android.com/develop/ui/views/appwidgets
 */
class Widgets(private val app: FolioPhone) {
    private val dir = File(app.noBackupFilesDir, "widgets")
    private val kept = app.getSharedPreferences("widgets", Context.MODE_PRIVATE)
    private val system = AppWidgetManager.getInstance(app)
    private val looks = WidgetLooks(app)

    private fun ids(k: Kind) = system.getAppWidgetIds(ComponentName(app, k.of))
    private fun all() = Kind.entries.flatMap { k -> ids(k).map { k to it } }

    /** What [id] is. `null`: it is not one of ours. */
    fun kind(id: Int): Kind? = Kind.entries.firstOrNull { id in ids(it) }

    // -- how each one is

    fun wish(id: Int): Wish = kept.getString("$id", null)?.let { runCatching { JSONObject(it) }.getOrNull() }?.let { Wish(it.optString("notebook", Wish.LAST), it.optString("what", "today"), it.optString("page"), it.optString("block"), it.optString("look", "auto")) } ?: Wish()

    fun wish(id: Int, w: Wish) {
        // Android draws over what there is, with the colours of before: it starts again with nothing.
        if (w.look != wish(id).look) system.updateAppWidget(id, RemoteViews(app.packageName, R.layout.w_wait))
        kept.edit().putString("$id", JSONObject(mapOf("notebook" to w.notebook, "what" to w.what, "page" to w.page, "block" to w.block, "look" to w.look)).toString()).apply()
    }

    /** They are not on the screen any more. */
    fun dropped(gone: IntArray) {
        kept.edit().apply { for (i in gone) remove("$i") }.apply()
        // While they say goodbye Android may still count them.
        val left = all().filter { it.second !in gone }
        prune(app.folio.notebooksHere(), left)
    }

    // -- what they show

    private fun needs(here: List<NotebookHere>, of: List<Pair<Kind, Int>> = all()): Map<String, Need> {
        val out = HashMap<String, Need>()
        for ((k, id) in of) {
            if (k == Kind.Quill || k == Kind.Make) continue
            val w = wish(id)
            for (n in chosen(w, here)) out.getOrPut(n.id) { Need() }.also(k, w)
        }
        return out
    }

    private fun file(id: String) = File(dir, "$id.json")
    fun read(id: String): JSONObject? = try { JSONObject(file(id).readText()) } catch (_: Exception) { null }

    /** What no widget uses goes, and what was written of a notebook before it had a password. */
    @Synchronized
    private fun prune(here: List<NotebookHere>, of: List<Pair<Kind, Int>> = all()) {
        val used = needs(here, of).keys
        for (f in dir.listFiles().orEmpty()) {
            val n = here.firstOrNull { it.id == f.nameWithoutExtension }
            if (n == null || n.id !in used || (n.locked && read(n.id)?.optBoolean("private") != true)) f.delete()
        }
    }

    /** [n] was read: its widgets too. In the core's thread. */
    fun write(n: Notebook) {
        if (keep(n)) draw()
    }

    @Synchronized
    private fun keep(n: Notebook): Boolean {
        val here = app.folio.notebooksHere()
        prune(here)
        val need = needs(here)[n.id()] ?: return all().isNotEmpty()
        dir.mkdirs()
        val tmp = File(dir, "${n.id()}.tmp")
        tmp.writeText(of(n, need).toString())
        tmp.over(file(n.id()))
        return true
    }

    /** What [need] asks of [n]. In the core's thread. */
    fun of(n: Notebook, need: Need): JSONObject {
        val today = LocalDate.now()
        // Those of the next days too: tomorrow, without anybody opening Folio, they are the ones of today.
        val until = "${today.plusDays(AHEAD)}"
        val private = n.private()
        val out = JSONObject(mapOf("notebook" to n.id(), "name" to n.name(), "private" to private))
        if (need.tasks) out.put("tasks", JSONArray(n.tasks(false, "$today").filter { it.due != null && it.due!! <= until }.map {
            JSONObject(mapOf("due" to it.due, "minute" to (it.minute?.toInt() ?: -1)) + if (private) emptyMap() else mapOf("page" to it.page, "block" to it.block, "text" to it.text, "real" to it.real))
        }))
        if (need.events) out.put("events", JSONArray(n.events("$today", until).map {
            JSONObject(mapOf("day" to it.day, "last" to it.lastDay) + if (private) emptyMap() else mapOf("minute" to it.minute.toInt(), "whole" to it.allDay, "text" to it.title, "color" to it.color))
        }))
        if (private) return out
        val titles = if (need.boards.isEmpty()) emptyMap() else n.tree().associate { it.id to it.title }
        if (need.boards.isNotEmpty()) out.put("boards", JSONObject().apply {
            for ((page, block) in need.boards) if (page in titles) runCatching { n.kanban(page, block, "$today") }.getOrNull()?.let { b ->
                put(block, JSONObject(mapOf("title" to titles[page], "cards" to JSONArray(b.lanes.flatMap { l -> l.cards.filter { !it.done }.map { c ->
                    JSONObject(mapOf("page" to page, "block" to c.block, "text" to c.title, "real" to true, "lane" to l.name, "due" to c.due.orEmpty(), "minute" to (c.minute?.toInt() ?: -1)))
                } }.distinctBy { it.getString("block") }))))
            }
        })
        if (need.pages.isNotEmpty()) out.put("pages", JSONObject().apply {
            for (p in need.pages) runCatching { n.page(p) }.getOrNull()?.let { v -> put(p, JSONObject(mapOf("title" to v.title, "writable" to v.writable, "lines" to JSONArray(v.rows.mapNotNull(::line).take(LINES))))) }
        })
        return out
    }

    private fun line(r: BlockRow): JSONObject? {
        val text = pieces(r.text).joinToString("") { it.text }.ifBlank { r.label }.trim().take(400)
        if (text.isEmpty()) return null
        return JSONObject(mapOf("kind" to r.kind, "block" to r.id, "text" to text, "depth" to r.depth.toInt(), "number" to r.number.toInt(), "done" to r.done, "tick" to (r.kind == "todo" || r.kind == "task"), "real" to (r.kind == "task")))
    }

    /** Reads again those that are on this phone and need no password. In the core's thread. */
    fun fill(only: String? = null) {
        val here = app.folio.notebooksHere()
        for (id in needs(here).keys) if (only == null || only == id) runCatching { app.folio.aside(id)?.use(::keep) }
        prune(here)
        draw()
    }

    /** Those the widgets show, for who brings what other devices wrote. */
    fun shown(): List<String> {
        val here = app.folio.notebooksHere()
        val need = needs(here)
        return here.filter { it.synced && !it.locked && it.id in need }.map { it.id }
    }

    /** The notebook is not on this phone any more. */
    @Synchronized
    fun forget(id: String) {
        file(id).delete()
        draw()
    }

    @Synchronized
    fun draw() {
        // Of before there was a file for each notebook.
        File(app.noBackupFilesDir, "today.json").delete()
        val all = all()
        if (all.isEmpty()) return
        val here = app.folio.notebooksHere()
        for ((k, id) in all) system.updateAppWidget(id, looks.look(k, id, wish(id), here, system.getAppWidgetOptions(id), ::read))
    }

    // -- ticked there

    /** At once, before the notebook has it. */
    @Synchronized
    private fun seen(t: Ticked) {
        val all = read(t.notebook) ?: return
        val lists = listOfNotNull(all.optJSONArray("tasks")) + all.optJSONObject("boards").each().mapNotNull { it.optJSONArray("cards") } + all.optJSONObject("pages").each().mapNotNull { it.optJSONArray("lines") }
        for (l in lists) for (o in l.each()) if (o.optString("block") == t.block) o.put("done", t.done)
        file(t.notebook).writeText(all.toString())
        draw()
    }

    fun tick(t: Ticked) {
        seen(t)
        // The screens are told what was done there.
        if (app.watched && app.shown()?.id() == t.notebook) { app.said.tryEmit(Said.Ticked(t)); return }
        runBlocking { withContext(app.calls) { put(t); fill(t.notebook) } }
        // To the other devices.
        if (!app.watched) Meanwhile.now(app)
    }

    /** In its notebook, open or not. In the core's thread. */
    fun put(t: Ticked): Boolean = runCatching { app.folio.aside(t.notebook)?.use { t.on(it); true } ?: false }.getOrDefault(false)

    /** Holding the icon of the app. In the language of Folio, which is not always that of the phone. */
    fun shortcuts() {
        val s = app.getSystemService(ShortcutManager::class.java)
        fun one(action: String, name: String, icon: Int) = ShortcutInfo.Builder(app, action).setShortLabel(tr(name)).setIcon(Icon.createWithResource(app, icon)).setIntent(Intent(action).setClass(app, MainActivity::class.java)).build()
        runCatching { s.dynamicShortcuts = listOf(one(MainActivity.TASK, "mobile-shortcut-task", R.drawable.s_task), one(MainActivity.PAGE, "mobile-cmd-page", R.drawable.s_note), one(MainActivity.SEARCH, "mobile-search", R.drawable.s_search)) }
    }

    companion object {
        /** Days written down, from today. */
        const val AHEAD = 14L
        private const val LINES = 60

        fun chosen(w: Wish, here: List<NotebookHere>): List<NotebookHere> = when (w.notebook) {
            Wish.LAST -> here.take(1)
            Wish.ALL -> here
            else -> here.filter { it.id == w.notebook }
        }
    }
}

/** Takes the place of [to] in one go. `File.renameTo` does not where these screens are tested on Windows. */
fun File.over(to: File) = runCatching { Files.move(toPath(), to.toPath(), StandardCopyOption.ATOMIC_MOVE) }.isSuccess

fun JSONArray?.each(): List<JSONObject> = if (this == null) emptyList() else List(length()) { getJSONObject(it) }
fun JSONObject?.each(): List<JSONObject> = this?.keys()?.asSequence()?.map { getJSONObject(it) }?.toList().orEmpty()

/** What a widget opens Folio with. */
enum class Door { AskPhoto, AskVoice, Dictate, Shot }

/** A task or a box, ticked or not from a widget. */
class Ticked(val notebook: String, val page: String, val block: String, val real: Boolean, val done: Boolean) {
    fun on(n: Notebook) = if (real) n.setStatus(page, block, if (done) "done" else "todo") else n.setDone(page, block, done)

    fun into(c: Context): PendingIntent = PendingIntent.getBroadcast(
        c, 0,
        Intent(c, Tick::class.java).setData(Uri.fromParts("folio", "$notebook/$block", null)).putExtra(Reminders.NOTEBOOK, notebook).putExtra(Reminders.PAGE, page).putExtra("block", block).putExtra("real", real).putExtra("done", done),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    companion object {
        fun of(i: Intent): Ticked? = Ticked(i.getStringExtra(Reminders.NOTEBOOK) ?: return null, i.getStringExtra(Reminders.PAGE) ?: return null, i.getStringExtra("block") ?: return null, i.getBooleanExtra("real", true), i.getBooleanExtra("done", true))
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

abstract class FolioWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = away(context) {
        runBlocking { withContext(it.calls) { it.widgets.fill() } }
        // And what other devices wrote.
        if (!it.watched) Meanwhile.now(it)
    }

    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) = away(context) { it.widgets.draw() }

    override fun onDeleted(context: Context, ids: IntArray) = away(context) { it.widgets.dropped(ids) }
}

/** Android remembers those already on the screen by this name. */
class TodayWidget : FolioWidget()
class AgendaWidget : FolioWidget()
class PageWidget : FolioWidget()
class FullWidget : FolioWidget()

/** They show nothing of the notebooks. */
abstract class StillWidget : FolioWidget() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = away(context) { it.widgets.draw() }
}
class QuillWidget : StillWidget()
class MakeWidget : StillWidget()

/** Something ticked in a widget. */
class Tick : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val t = Ticked.of(intent) ?: return
        away(context) { it.widgets.tick(t) }
    }
}
