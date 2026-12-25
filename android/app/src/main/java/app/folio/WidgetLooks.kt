package app.folio

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Shader
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.util.TypedValue
import android.view.View
import android.widget.RemoteViews
import app.folio.core.NotebookHere
import app.folio.core.tr
import app.folio.core.trWith
import app.folio.ui.dateOf
import app.folio.ui.dayText
import app.folio.ui.timeText
import app.folio.ui.tongue
import app.folio.ui.trOf
import org.json.JSONObject
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.TextStyle
import kotlin.math.PI
import kotlin.math.sin

/** A colour of the widgets: as the home screen is, always light, always dark. */
private enum class Tone(val auto: Int, val light: Int, val dark: Int) {
    Strong(R.color.w_strong, R.color.w_strong_light, R.color.w_strong_dark),
    Second(R.color.w_second, R.color.w_second_light, R.color.w_second_dark),
    Late(R.color.w_late, R.color.w_late_light, R.color.w_late_dark),
    Accent(R.color.w_accent, R.color.w_accent_light, R.color.w_accent_dark),
    On(R.color.w_on, R.color.w_on_light, R.color.w_on_dark),
}

/** A background: the same three. */
private enum class Back(val light: Int, val dark: Int) {
    Whole(R.drawable.w_back_light, R.drawable.w_back_dark),
    Bar(R.drawable.w_bar_back_light, R.drawable.w_bar_back_dark),
    Circle(R.drawable.w_circle_light, R.drawable.w_circle_dark),
    Pill(R.drawable.w_pill_light, R.drawable.w_pill_dark),
    Tag(R.drawable.w_tag_light, R.drawable.w_tag_dark),
    Button(R.drawable.w_button_light, R.drawable.w_button_dark),
}

/** What each widget looks like with what is written down of the notebooks. */
class WidgetLooks(private val app: FolioPhone) {
    fun look(k: Kind, id: Int, w: Wish, here: List<NotebookHere>, size: Bundle?, read: (String) -> JSONObject?): RemoteViews = One(k, id, w, here, size, read).look()

    /** A line of a list, `tall` as its layout, and what it says of how many things there are. */
    private class Row(val tall: Int, val counts: Int = 0, val view: () -> RemoteViews)

    /** A task or an event and the notebook it is of. */
    private class Thing(val of: JSONObject, val it: JSONObject)

    private inner class One(val kind: Kind, val id: Int, val w: Wish, here: List<NotebookHere>, size: Bundle?, val read: (String) -> JSONObject?) {
        val today: LocalDate = LocalDate.now()
        val night = when (w.look) { "light" -> false; "dark" -> true; else -> null }
        val chosen = Widgets.chosen(w, here)
        val all = w.notebook == Wish.ALL && here.size > 1
        /** What there is of each. A notebook that nobody has read yet is not here. */
        val known = chosen.mapNotNull { n -> read(n.id)?.also { it.put("name", n.name) } }
        // What it has upright, which is how nearly every phone is held.
        val tall = size?.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT)?.takeIf { it > 0 } ?: if (kind == Kind.Full) 480 else 260
        val wide = size?.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH)?.takeIf { it > 0 } ?: 340

        fun look(): RemoteViews = when (kind) {
            Kind.Tasks -> tasks()
            Kind.Quill -> quill()
            Kind.Make -> make()
            Kind.Agenda -> agenda()
            Kind.Page -> page()
            Kind.Full -> full()
        }

        // -- colours. As the home screen is, the layouts have them already and Android changes them by itself

        private fun of(layout: Int) = RemoteViews(app.packageName, layout)

        /** [usual]: the layout has this one. */
        private fun RemoteViews.text(id: Int, t: Tone, usual: Boolean = true) = when {
            night != null -> setTextColor(id, app.getColor(if (night) t.dark else t.light))
            usual -> {}
            Build.VERSION.SDK_INT >= 31 -> setColor(id, "setTextColor", t.auto)
            else -> setTextColor(id, app.getColor(t.auto))
        }

        private fun RemoteViews.icon(id: Int, t: Tone) { if (night != null) setInt(id, "setColorFilter", app.getColor(if (night) t.dark else t.light)) }
        private fun RemoteViews.back(id: Int, b: Back) {
            if (night != null) setInt(id, "setBackgroundResource", if (night) b.dark else b.light)
            else if (w.look == "clear" && b == Back.Whole) setInt(id, "setBackgroundResource", R.drawable.w_clear)
            else if (w.look == "clear" && b == Back.Bar) setInt(id, "setBackgroundResource", R.drawable.w_bar_back_clear)
        }

        // -- where a touch goes

        private fun window(i: Intent): PendingIntent = PendingIntent.getActivity(app, 0, i.setClass(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

        /** Two that only differ in what they carry would be the same one for Android: the address tells them apart. */
        private fun ask(what: String, notebook: String? = null): PendingIntent = window(Intent(what).putExtra(MainActivity.INTO, notebook).setData(notebook?.let { Uri.fromParts("folio", it, null) }))
        private fun open(notebook: String, page: String, day: String? = null) = window(Intent("$page$day").setData(Uri.fromParts("folio", notebook, null)).putExtra(Reminders.NOTEBOOK, notebook).putExtra(Reminders.PAGE, page).putExtra(Reminders.DAY, day))

        /** The one it is of, when it is one. */
        private val one get() = chosen.singleOrNull()?.id

        private fun RemoteViews.gear() {
            setContentDescription(R.id.gear, tr("mobile-widget-set"))
            setOnClickPendingIntent(R.id.gear, PendingIntent.getActivity(app, 0, Intent(app, WidgetActivity::class.java).setData(Uri.fromParts("folio", "$id", null)).putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
        }

        // -- parts

        private fun box(layout: Int, title: String, sub: String): RemoteViews = of(layout).apply {
            back(android.R.id.background, Back.Whole)
            setTextViewText(R.id.title, title)
            setTextViewText(R.id.day, sub)
            text(R.id.title, Tone.Strong)
            text(R.id.day, Tone.Second)
            icon(R.id.gear, Tone.Second)
            gear()
        }

        private fun RemoteViews.add(label: String, to: PendingIntent) {
            back(R.id.add, Back.Button)
            icon(R.id.add, Tone.On)
            setContentDescription(R.id.add, tr(label))
            setOnClickPendingIntent(R.id.add, to)
        }

        private fun word(t: String, to: PendingIntent, counts: Int = 0) = Row(40, counts) {
            of(R.layout.today_word).apply { setTextViewText(R.id.word, t); text(R.id.word, Tone.Second); setOnClickPendingIntent(R.id.word, to) }
        }

        private fun section(t: String) = Row(30) { of(R.layout.w_section).apply { setTextViewText(R.id.section, t); text(R.id.section, Tone.Strong) } }

        /** As many as there is room for, and how many more. */
        private fun RemoteViews.rows(room: Int, all: List<Row>, more: PendingIntent) {
            removeAllViews(R.id.rows)
            var left = room
            var n = 0
            while (n < all.size && all[n].tall <= left) left -= all[n++].tall
            if (n < all.size) while (n > 0 && left < 40) left += all[--n].tall
            // The name of a day with nothing under it says nothing.
            while (n > 0 && n < all.size && all[n - 1].tall == 30) n--
            // Where only one fits, it is worth more than saying that there are others.
            if (n == 0 && all.isNotEmpty()) n = 1
            for (r in all.take(n)) addView(R.id.rows, r.view())
            val rest = all.drop(n).sumOf { it.counts }
            if (rest > 0 && left >= 40) addView(R.id.rows, word(trWith("mobile-widget-more", "n", "$rest"), more).view())
        }

        private fun RemoteViews.from(t: Thing, tag: String?) {
            val s = tag ?: if (all) t.of.getString("name") else ""
            setViewVisibility(R.id.from, if (s.isEmpty()) View.GONE else View.VISIBLE)
            setTextViewText(R.id.from, s)
            text(R.id.from, Tone.Second)
            back(R.id.from, Back.Tag)
        }

        private fun minute(o: JSONObject) = o.getInt("minute").let { if (it < 0) "" else timeText(it.toUInt()) }

        /** [day]: it says which one it is of, or how late it is. */
        private fun task(t: Thing, day: Boolean = true): Row = Row(44, 1) {
            of(R.layout.today_row).apply {
                val nb = t.of.getString("notebook")
                val due = t.it.optString("due")
                val late = due.isNotEmpty() && due < "$today"
                val done = t.it.optBoolean("done")
                setTextViewText(R.id.text, t.it.getString("text").ifBlank { tr("mobile-untitled") })
                text(R.id.text, if (done) Tone.Second else Tone.Strong, !done)
                tick(R.id.tick, done, true, Ticked(nb, t.it.getString("page"), t.it.getString("block"), t.it.getBoolean("real"), !done))
                setTextViewText(R.id.time, if (late || (day && due.isNotEmpty() && due != "$today")) listOf(dayText(due), if (late) "" else minute(t.it)).filter { it.isNotEmpty() }.joinToString(" ") else minute(t.it))
                text(R.id.time, if (late) Tone.Late else Tone.Second, !late)
                from(t, t.it.optString("lane").ifEmpty { null })
                setOnClickPendingIntent(R.id.row, open(nb, t.it.getString("page")))
            }
        }

        private fun RemoteViews.tick(id: Int, done: Boolean, round: Boolean, t: Ticked) {
            setImageViewResource(id, if (round) (if (done) R.drawable.w_done else R.drawable.w_open) else if (done) R.drawable.w_boxed else R.drawable.w_box)
            icon(id, if (done) Tone.Accent else Tone.Second)
            setContentDescription(id, tr(if (done) "mobile-widget-untick" else "mobile-widget-tick"))
            setOnClickPendingIntent(id, t.into(app))
        }

        private fun event(t: Thing, day: LocalDate): Row = Row(40, 1) {
            of(R.layout.w_event).apply {
                setTextViewText(R.id.text, t.it.getString("text").ifBlank { tr("mobile-untitled") })
                text(R.id.text, Tone.Strong)
                setInt(R.id.bar, "setColorFilter", colorOf(t.it.optString("color")))
                // It began another day: it is of the whole of this one.
                setTextViewText(R.id.time, if (t.it.getBoolean("whole") || t.it.getString("day") != "$day") tr("mobile-widget-all-day") else minute(t.it))
                text(R.id.time, Tone.Second)
                from(t, null)
                setOnClickPendingIntent(R.id.row, open(t.of.getString("notebook"), "", "$day"))
            }
        }

        /** Those of the calendar (`ui/Calendar.kt`), between its light ones and its dark ones: they are seen on both. */
        private fun colorOf(key: String): Int = when (key) {
            "info" -> 0xFF6590B6; "warning" -> 0xFFB58B3A; "danger" -> 0xFFCD5A47; "violet" -> 0xFF9E88D6; "success" -> 0xFF5FA97C; "neutral" -> 0xFF8A8B82; else -> 0xFF869952
        }.toInt()

        // -- what there is

        private val private get() = known.filter { it.getBoolean("private") }
        private val plain get() = known.filter { !it.getBoolean("private") }

        private val order = compareBy<Thing>({ it.it.optString("due").ifEmpty { "9" } }, { it.it.optInt("minute", -1).let { m -> if (m < 0) 9999 else m } })

        private fun due(from: List<JSONObject>, until: LocalDate) = from.flatMap { nb -> nb.optJSONArray("tasks").each().filter { it.getString("due") <= "$until" }.map { Thing(nb, it) } }.sortedWith(order)

        private fun events(from: List<JSONObject>, day: LocalDate) = from.flatMap { nb -> nb.optJSONArray("events").each().filter { "$day" in it.getString("day")..it.getString("last") }.map { Thing(nb, it) } }
            .sortedBy { if (it.it.optBoolean("whole") || it.it.getString("day") != "$day") -1 else it.it.optInt("minute") }

        private fun tasksOf(n: Int) = trWith("mobile-widget-count", "n", "$n")
        private fun eventsOf(n: Int) = trWith("mobile-widget-events", "n", "$n")

        /** Of those with a password, one line each: how many. */
        private fun counted(until: LocalDate, withEvents: Boolean): List<Row> = private.mapNotNull { nb ->
            val t = due(listOf(nb), until).size
            val e = if (withEvents) events(listOf(nb), today).size else 0
            if (t + e == 0) null else word(listOfNotNull(if (all) nb.getString("name") else null, if (e > 0) eventsOf(e) else null, if (t > 0) tasksOf(t) else null).joinToString(" · "), if (withEvents) open(nb.getString("notebook"), "", "$today") else ask(MainActivity.TASKS, nb.getString("notebook")))
        }

        private fun whose() = if (w.notebook == Wish.ALL) tr("mobile-widget-all-notebooks") else chosen.firstOrNull()?.name.orEmpty()

        /** What to say when there is nothing to show. */
        private fun nothing(none: String) = listOf(word(tr(if (known.isEmpty()) "mobile-widget-open" else none), ask(MainActivity.TASKS, one)))

        // -- each one

        private fun tasks(): RemoteViews {
            val go = ask(MainActivity.TASKS, one)
            val room = tall - 24 - 44 - 4
            if (w.what == "board") {
                val nb = plain.firstOrNull()
                val board = nb?.optJSONObject("boards")?.optJSONObject(w.block)
                val at = open(w.notebook, w.page)
                return box(R.layout.today, board?.optString("title")?.ifBlank { null } ?: tr("mobile-widget-board"), whose()).apply {
                    add("mobile-new-task", ask(MainActivity.TASK, one))
                    setOnClickPendingIntent(R.id.head, at)
                    val rows = board?.optJSONArray("cards").each().map { task(Thing(nb!!, it)) }
                    rows(room, rows.ifEmpty { listOf(word(tr(if (board != null) "mobile-widget-board-none" else if (nb == null) "mobile-widget-open" else "mobile-widget-gone"), at)) }, at)
                }
            }
            val week = w.what == "week"
            val until = if (week) today.plusDays(6) else today
            return box(R.layout.today, tr(if (week) "mobile-widget-week" else "mobile-today"), whose()).apply {
                add("mobile-new-task", ask(MainActivity.TASK, one))
                setOnClickPendingIntent(R.id.head, go)
                rows(room, (due(plain, until).map { task(it) } + counted(until, false)).ifEmpty { nothing(if (week) "mobile-widget-none-week" else "mobile-widget-none") }, go)
            }
        }

        /** «2 eventos · 1 tarea», those of today. */
        private fun sum(): Pair<Int, Int> = due(known, today).size to events(known, today).size

        /** [now]: what goes over what there is today. */
        private fun days(now: String?, tasks: Boolean): List<Row> = (0..Widgets.AHEAD).flatMap { i ->
            val d = today.plusDays(i)
            val rows = events(plain, d).map { event(it, d) } + if (!tasks) emptyList() else due(plain, d).filter { if (i == 0L) true else it.it.getString("due") == "$d" }.map { task(it, false) }
            val quiet = if (i == 0L) counted(today, true) else emptyList()
            if (rows.isEmpty() && quiet.isEmpty()) emptyList() else listOfNotNull(if (i == 0L) now?.let(::section) else section(dayText("$d"))) + rows + quiet
        }

        private fun agenda(): RemoteViews {
            val go = chosen.firstOrNull()?.let { open(it.id, "", "$today") } ?: ask(MainActivity.TASKS)
            val name = today.dayOfWeek.getDisplayName(TextStyle.FULL, tongue()).replaceFirstChar(Char::uppercase) + " " + today.dayOfMonth
            val (t, e) = sum()
            return box(R.layout.today, name, listOfNotNull(if (e > 0) eventsOf(e) else null, if (t > 0) tasksOf(t) else null).joinToString(" · ").ifEmpty { whose() }).apply {
                add("mobile-event-new", ask(MainActivity.EVENT, one))
                setOnClickPendingIntent(R.id.head, go)
                rows(tall - 24 - 44 - 4, days(null, true).ifEmpty { nothing("mobile-widget-none-agenda") }, go)
            }
        }

        private fun page(): RemoteViews {
            val nb = plain.firstOrNull()
            val p = nb?.optJSONObject("pages")?.optJSONObject(w.page)
            val go = open(w.notebook, w.page)
            return box(R.layout.w_page, p?.optString("title")?.ifBlank { null } ?: tr(if (p == null) "mobile-widget-page" else "mobile-untitled"), whose()).apply {
                setOnClickPendingIntent(R.id.head, go)
                val writes = p?.optBoolean("writable") == true
                val rows = p?.optJSONArray("lines").each().map { l -> if (l.getBoolean("tick")) box(nb!!, l, writes, go) else line(l, go) }
                rows(tall - 24 - 44 - 4, rows.ifEmpty { listOf(word(tr(if (p != null) "mobile-widget-page-none" else if (chosen.isEmpty() || known.isNotEmpty()) "mobile-widget-gone" else "mobile-widget-open"), go)) }, go)
            }
        }

        private fun box(nb: JSONObject, l: JSONObject, writes: Boolean, go: PendingIntent) = Row(44, 1) {
            of(R.layout.today_row).apply {
                val done = l.getBoolean("done")
                setTextViewText(R.id.text, l.getString("text"))
                text(R.id.text, if (done) Tone.Second else Tone.Strong, !done)
                setViewVisibility(R.id.from, View.GONE)
                setViewVisibility(R.id.time, View.GONE)
                val real = l.getBoolean("real")
                if (writes) tick(R.id.tick, done, real, Ticked(nb.getString("notebook"), w.page, l.getString("block"), real, !done))
                else { setImageViewResource(R.id.tick, if (done) R.drawable.w_boxed else R.drawable.w_box); icon(R.id.tick, Tone.Second) }
                setOnClickPendingIntent(R.id.row, go)
            }
        }

        private fun line(l: JSONObject, go: PendingIntent): Row {
            val kind = l.getString("kind")
            val large = when (kind) { "h1" -> 19f; "h2" -> 17f; "h3" -> 16f; else -> null }
            val text = when (kind) { "bullet", "toggle" -> "•  "; "numbered" -> "${l.getInt("number")}.  "; else -> "" } + l.getString("text")
            // Some 7 to a letter: nobody can measure it here.
            val lines = (text.length * 7 / (wide - 36).coerceAtLeast(60) + 1).coerceAtMost(3)
            return Row(8 + lines * if (large != null) 25 else 21, 1) {
                of(R.layout.w_line).apply {
                    setTextViewText(R.id.line, text)
                    setTextViewTextSize(R.id.line, TypedValue.COMPLEX_UNIT_SP, large ?: 15f)
                    text(R.id.line, Tone.Strong)
                    setViewPadding(R.id.line, px(6 + 14 * l.getInt("depth").coerceAtMost(4)), px(4), px(6), px(4))
                    setOnClickPendingIntent(R.id.line, go)
                }
            }
        }

        private fun px(dp: Int) = (dp * app.resources.displayMetrics.density).toInt()

        private fun RemoteViews.asks() {
            setTextViewText(R.id.say, tr("mobile-widget-ask"))
            text(R.id.say, Tone.Second)
            icon(R.id.shot, Tone.Second)
            icon(R.id.talk, Tone.On)
            back(R.id.talk, Back.Button)
            setContentDescription(R.id.shot, tr("mobile-widget-ask-photo"))
            setContentDescription(R.id.talk, tr("mobile-widget-ask-voice"))
            setOnClickPendingIntent(R.id.ask, ask(MainActivity.ASK, one))
            setOnClickPendingIntent(R.id.shot, ask(MainActivity.ASK_PHOTO, one))
            setOnClickPendingIntent(R.id.talk, ask(MainActivity.ASK_VOICE, one))
        }

        private fun RemoteViews.cells() {
            fun one(cell: Int, icon: Int, text: Int, name: String, to: String) {
                setTextViewText(text, tr(name))
                text(text, Tone.Strong)
                icon(icon, Tone.Accent)
                back(icon, Back.Circle)
                setOnClickPendingIntent(cell, ask(to, this@One.one))
            }
            one(R.id.make_page, R.id.make_page_icon, R.id.make_page_text, "mobile-new-page", MainActivity.PAGE)
            one(R.id.make_task, R.id.make_task_icon, R.id.make_task_text, "mobile-widget-task", MainActivity.TASK)
            one(R.id.make_talk, R.id.make_talk_icon, R.id.make_talk_text, "mobile-widget-dictate", MainActivity.DICTATE)
            one(R.id.make_meet, R.id.make_meet_icon, R.id.make_meet_text, "mobile-widget-meeting", MainActivity.RECORD)
            one(R.id.make_shot, R.id.make_shot_icon, R.id.make_shot_text, "mobile-widget-photo", MainActivity.SHOT)
        }

        // Of no notebook: what they do is done in the one that is open.
        private fun quill() = of(R.layout.w_quill).apply { back(R.id.ask, Back.Bar); asks() }
        private fun make() = of(R.layout.w_make).apply { back(android.R.id.background, Back.Whole); cells() }

        private fun full(): RemoteViews = of(R.layout.w_full).apply {
            back(android.R.id.background, Back.Whole)
            back(R.id.ask, Back.Pill)
            gear()
            val hour = LocalTime.now().hour
            setImageViewBitmap(R.id.picture, sky(hour))
            setTextViewText(R.id.hello, tr(if (hour in 6..12) "mobile-morning" else if (hour in 13..20) "mobile-afternoon" else "mobile-night"))
            val (t, e) = sum()
            setTextViewText(R.id.sum, if (known.isEmpty()) "" else if (t + e == 0) tr("mobile-widget-day-free") else if (e == 0) trOf("mobile-widget-day-tasks", "n" to t) else if (t == 0) trOf("mobile-widget-day-events", "n" to e) else trOf("mobile-widget-day", "tasks" to t, "events" to e))
            val go = ask(MainActivity.TASKS, one)
            setOnClickPendingIntent(R.id.sky, go)
            val makes = tall >= 400
            setViewVisibility(R.id.cells, if (makes) View.VISIBLE else View.GONE)
            cells()
            asks()
            val tasks = due(plain, today).map { task(it) }
            val quiet = counted(today, true)
            val days = days(tr("mobile-widget-agenda"), false)
            // The tasks leave some room for what comes after.
            val room = tall - 24 - 120 - 4 - 64 - if (makes) 74 else 0
            val some = if (days.isEmpty()) tasks else tasks.take(((room - 30 - 30 - 40 * 2) / 44).coerceAtLeast(1))
            val cut = tasks.size - some.size
            val first = if (tasks.isEmpty()) emptyList() else listOf(section(tr("mobile-today"))) + some + if (cut > 0) listOf(word(trWith("mobile-widget-more", "n", "$cut"), go)) else emptyList()
            rows(room, (first + (if (plain.isEmpty()) quiet else days)).ifEmpty { nothing("mobile-widget-none-agenda") }, go)
        }

        /** The landscape of Home (`Hero`), still and smaller. */
        private fun sky(hour: Int): Bitmap {
            val c = when (hour) {
                in 6..8 -> longArrayOf(0xFF7C93B8, 0xFFE5B7A0, 0xFFF6D3A2, 0xFF8E7F9C, 0xFF64697F, 0xFF4F6148, 0xFFFFE9BE)
                in 9..16 -> longArrayOf(0xFF5E93C4, 0xFF9CC1D8, 0xFFDCE8DC, 0xFF8FA9B0, 0xFF7D9A72, 0xFF5C7A48, 0xFFFFF6DC)
                in 17..20 -> longArrayOf(0xFFD98A52, 0xFFE08E63, 0xFFD9807A, 0xFF7E5F7E, 0xFF5B4A66, 0xFF45553A, 0xFFFFDB98)
                else -> longArrayOf(0xFF131A2B, 0xFF22304A, 0xFF3D4C66, 0xFF2C3850, 0xFF222D3C, 0xFF1B2620, 0xFFE9EAE0)
            }.map { it.toInt() }
            val night = hour !in 6..20
            // Twice is enough: it is a picture without edges to look at, and it travels to the home screen.
            val s = app.resources.displayMetrics.density.coerceAtMost(2f)
            val (w, h) = ((wide - 24).coerceIn(120, 640) * s) to 120 * s
            val b = Bitmap.createBitmap(w.toInt(), h.toInt(), Bitmap.Config.ARGB_8888)
            val on = Canvas(b)
            val p = Paint(Paint.ANTI_ALIAS_FLAG)
            on.clipPath(Path().apply { addRoundRect(RectF(0f, 0f, w, h), 16 * s, 16 * s, Path.Direction.CW) })
            p.shader = LinearGradient(0f, 0f, 0f, h, intArrayOf(c[0], c[1], c[2]), null, Shader.TileMode.CLAMP)
            on.drawRect(0f, 0f, w, h, p)
            p.shader = null
            val (x, y) = w * .72f to h * if (night) .3f else .5f
            p.color = c[6]
            p.alpha = 31
            for (r in listOf(50, 36)) on.drawCircle(x, y, r * s, p)
            p.alpha = 255
            on.drawCircle(x, y, (if (night) 14 else 21) * s, p)
            p.color = 0xFFFFFFFF.toInt()
            if (night) for (i in 0..22) { p.alpha = 64 + (i * 7 % 5) * 25; on.drawCircle(w * ((i * 37 % 97) / 97f), h * ((i * 23 % 53) / 53f) * .55f, (.6f + i % 3 * .35f) * s, p) }
            for (i in 0..2) {
                p.color = c[3 + i]
                on.drawPath(Path().apply {
                    moveTo(0f, h)
                    var at = 0f
                    while (at <= w + 5) { lineTo(at, h * (.6f + i * .13f) + sin(at / w * 2 * PI * (1.15 - i * .18) + i * 2.1 + .4).toFloat() * h * (.12f - i * .03f)); at += 5f }
                    lineTo(w, h)
                    close()
                }, p)
            }
            p.shader = LinearGradient(0f, h * .35f, 0f, h, 0, 0x59000000, Shader.TileMode.CLAMP)
            on.drawRect(0f, 0f, w, h, p)
            return b
        }
    }
}
