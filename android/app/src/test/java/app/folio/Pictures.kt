package app.folio

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.MotionEvent
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.performClick
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextInputSelection
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.text.TextRange
import androidx.lifecycle.ViewModelProvider
import app.folio.ui.BoardView
import app.folio.core.Notebook
import app.folio.core.tr
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.time.LocalDate
import java.util.UUID

/** Here nobody starts what works in the background. */
class PicturesPhone : FolioPhone(), androidx.work.Configuration.Provider {
    override val workManagerConfiguration get() = androidx.work.Configuration.Builder().build()
}

/** Every screen, drawn on this computer with the real core: to put beside the mockup. */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], application = PicturesPhone::class, qualifiers = "es-w411dp-h891dp-night-420dpi")
class Pictures {
    init { assumeTrue("needs -Pfolio.host", System.getProperty("jna.library.path").orEmpty().isNotEmpty()) }

    @get:Rule val screen = createAndroidComposeRule<MainActivity>()

    private var theme = ""

    /** What the core does goes on its own thread: the screen waits a little for it. */
    private fun rest(ms: Long = 700) {
        repeat(4) { Thread.sleep(ms / 4); screen.waitForIdle() }
    }

    private fun snap(name: String) {
        rest()
        // A sheet and a menu are windows of their own, over the first.
        var out: Bitmap? = null
        screen.runOnUiThread {
            for (n in screen.onAllNodes(isRoot()).fetchSemanticsNodes(false).map { (it.root as ViewRootForTest).view.rootView }.distinct()) {
                val b = out ?: Bitmap.createBitmap(n.width, n.height, Bitmap.Config.ARGB_8888).also { out = it }
                val c = Canvas(b)
                val at = IntArray(2).also(n::getLocationOnScreen)
                if (n.width == b.width && out != null && at[1] == 0 && n.height == b.height) c.drawColor(if (n === screen.activity.window.decorView) 0 else 0x66000000)
                c.translate(at[0].toFloat(), at[1].toFloat())
                n.draw(c)
            }
        }
        File(System.getProperty("folio.pictures")!!).apply { mkdirs() }.resolve("$theme$name.png").outputStream().use { out!!.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun press(label: String) = screen.onAllNodesWithContentDescription(tr(label)).onFirst().performClick()

    private fun fill(nb: Notebook): Pair<String, String> {
        val today = LocalDate.now()
        fun id() = UUID.randomUUID().toString()
        val garden = nb.createPage(null, "Huerto")
        nb.setIcon(garden, "🪴")
        nb.setCover(garden, "colinas")
        nb.setTags(garden, listOf("casa", "primavera"))
        for ((kind, text) in listOf(
            "paragraph" to "Este año las tomateras van **al fondo**, donde da el sol hasta las seis.", "h2" to "Qué plantar", "bullet" to "Tomates de *Barbastro*", "bullet" to "Calabacines", "bullet" to "Albahaca, al lado",
            "h2" to "Antes de abril", "todo" to "Limpiar los bancales", "todo" to "Comprar mantillo", "callout" to "La última helada suele ser a mediados de abril.", "quote" to "Quien tiene un huerto y una biblioteca lo tiene todo.", "code" to "riego: 2 L/día",
        )) nb.add(garden, nb.page(garden).rows.last().id, kind, text, null, id())
        val seeds = nb.createPage(garden, "Semillas")
        nb.add(seeds, null, "paragraph", "Para [@Huerto](folio://open/$garden)", null, id())
        val trip = nb.createPage(null, "Viaje a Lisboa")
        nb.setIcon(trip, "✈️")
        nb.setCover(trip, "atardecer")
        nb.setFavorite(trip, true)
        nb.add(trip, null, "task", "Reservar el tren", "${today.plusDays(1)}", id())
        nb.add(trip, null, "task", "Mirar hoteles", null, id())
        nb.createPage(null, "Lecturas").also { nb.setIcon(it, "📚") }
        nb.catchTask("Llamar al dentista hoy a las 23:50", "$today", null)
        nb.catchTask("Regar las macetas hoy", "$today", null)
        nb.catchTask("Enviar el informe ayer !", "$today", null)
        nb.trashPage(nb.createPage(null, "Borrador viejo"))
        return garden to trip
    }

    /** What the keyboard does to a page, letter by letter and without waiting between them. */
    @Test
    fun writing() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { it to it.createPage(null, "Compra") } } }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)) }
        rest(1500)
        screen.runOnUiThread { phone.page!!.tail() }
        rest()
        fun field() = screen.onAllNodesWithContentDescription(tr("mobile-write-hint")).onFirst()
        fun look() = phone.page!!.lines.map { it.row.kind to it.text }.filter { it.second.isNotEmpty() }
        // All at once, as handwriting and some keyboards do.
        field().performTextReplacement("# Fruta")
        rest()
        assertEquals(listOf("h1" to "Fruta"), look())
        field().performTextInput("\n")
        rest()
        for (c in "- manzanas") field().performTextInput("$c")
        rest()
        field().performTextInput("\n")
        rest()
        for (c in "peras") field().performTextInput("$c")
        rest()
        assertEquals(listOf("h1" to "Fruta", "bullet" to "manzanas", "bullet" to "peras"), look())
        // Backspace at the start joins it to the one before.
        field().performTextInputSelection(TextRange(0))
        rest()
        field().performKeyInput { pressKey(Key.Backspace) }
        rest(1200)
        val kept = runBlocking { withContext(app.calls) { nb.page(page).rows.map { it.kind to it.text }.filter { it.second.isNotEmpty() } } }
        assertEquals(look(), kept)
        screen.runOnUiThread { phone.page!!.undo(false) }
        rest(1200)
        snap("writing")
    }

    /** With a pen: how hard it is pressed, its button held down (as Samsung says it), and the fingers beside it. */
    @Test
    fun drawing() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val block = UUID.randomUUID().toString()
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { nb -> nb to nb.createPage(null, "Bocetos").also { nb.add(it, null, "canvas", "", null, block) } } } }
        fun inks() = runBlocking { withContext(app.calls) { nb.canvas(page, block).inks } }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Canvas(page, block, true)) }
        rest(1500)
        fun board(v: android.view.View): BoardView? = v as? BoardView ?: (v as? android.view.ViewGroup)?.let { g -> (0 until g.childCount).firstNotNullOfOrNull { board(g.getChildAt(it)) } }
        val at = IntArray(2)
        screen.runOnUiThread { board(screen.activity.window.decorView)!!.getLocationInWindow(at) }
        fun touch(tool: Int, actions: List<Int> = listOf(0, 2, 1), way: (Float) -> Triple<Float, Float, Float>) {
            val t0 = android.os.SystemClock.uptimeMillis()
            for (i in 0..40) {
                val (x, y, p) = way(i / 40f)
                val props = arrayOf(MotionEvent.PointerProperties().apply { id = 0; toolType = tool })
                val coords = arrayOf(MotionEvent.PointerCoords().apply { this.x = at[0] + x; this.y = at[1] + y; pressure = p; size = 1f })
                val action = actions[if (i == 0) 0 else if (i == 40) 2 else 1]
                screen.runOnUiThread { screen.activity.dispatchTouchEvent(MotionEvent.obtain(t0, t0 + i * 8, action, 1, props, coords, 0, 0, 1f, 1f, 0, 0, android.view.InputDevice.SOURCE_STYLUS, 0)) }
            }
            rest(900)
        }
        // Before there is a pen, a finger draws.
        touch(MotionEvent.TOOL_TYPE_FINGER) { Triple(100 + 500 * it, 900f, 1f) }
        assertEquals(listOf(1), inks().map { it.widths.size })
        for (row in 0..2) touch(MotionEvent.TOOL_TYPE_STYLUS) { Triple(120 + 800 * it, 300 + 150 * row + 60 * kotlin.math.sin(it * 18), .1f + .9f * it) }
        assertEquals(4, inks().size)
        val w = inks()[1].widths
        assertEquals(true, w.first() < w.last())
        // From then on it only moves it.
        assertEquals(false, phone.likes.fingers)
        touch(MotionEvent.TOOL_TYPE_FINGER) { Triple(300f, 300 + 100 * it, 1f) }
        assertEquals(4, inks().size)
        snap("drawing")
        // The button: across the second one only, which the finger left 100 lower.
        touch(MotionEvent.TOOL_TYPE_STYLUS, listOf(211, 213, 212)) { Triple(500f, 540 + 100 * it, .5f) }
        assertEquals(3, inks().size)
        press("mobile-undo")
        rest(900)
        assertEquals(4, inks().size)
        screen.runOnUiThread { phone.goBack(); phone.go(Place.Page(page)) }
        rest(1500)
        snap("drawing-page")
        // Opened again, all of it is seen.
        screen.runOnUiThread { phone.go(Place.Canvas(page, block, true)) }
        rest(1500)
        snap("drawing-again")
    }

    /** A link and a photograph from other apps, and where they go. */
    @Test
    fun sharing() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun share(f: android.content.Intent.() -> Unit): Sent? {
            val i = android.content.Intent(android.content.Intent.ACTION_SEND).setClass(app, SharedActivity::class.java).apply(f)
            org.robolectric.Robolectric.buildActivity(SharedActivity::class.java, i).create()
            val next = org.robolectric.Shadows.shadowOf(app).nextStartedActivity ?: return null
            return sentIn(next)
        }
        val link = share { type = "text/plain"; putExtra("android.intent.extra.TEXT", "https://example.org/pan"); putExtra("android.intent.extra.SUBJECT", "Pan de masa madre") }!!
        assertEquals("[Pan de masa madre](https://example.org/pan)", link.text)
        // A file by its path, or one of Folio's own, is not somebody else's to share.
        for (u in listOf("file:///data/data/app.folio/files/x.jpg", "content://${app.packageName}.camera/camera/photo.jpg", "content://0@${app.packageName}.camera/camera/photo.jpg"))
            assertEquals(null, share { type = "image/jpeg"; putExtra("android.intent.extra.STREAM", android.net.Uri.parse(u)) })
        val (nb, garden) = runBlocking { withContext(app.calls) { val n = app.folio.createNotebook("Casa"); n to fill(n).first } }
        screen.runOnUiThread { phone.sent = link; phone.opened(nb) }
        rest(1500)
        snap("sharing")
        screen.runOnUiThread { phone.keep(link, garden) }
        rest(1200)
        assertEquals(link.text, runBlocking { withContext(app.calls) { nb.page(garden).rows.last().text } })
        assertEquals(null, phone.sent)
    }

    /** The widget: the tasks of today, one ticked there, and nothing of a notebook with a password. */
    @Test
    fun widget() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        val widgets = org.robolectric.Shadows.shadowOf(android.appwidget.AppWidgetManager.getInstance(app))
        screen.runOnUiThread { phone.opened(nb) }
        val id = widgets.createWidget(TodayWidget::class.java, R.layout.today)
        rest(2500)
        fun texts(v: android.view.View): List<String> = if (v is android.widget.TextView) listOf("${v.text}") else (v as? android.view.ViewGroup)?.let { g -> (0 until g.childCount).flatMap { texts(g.getChildAt(it)) } }.orEmpty()
        val v = widgets.getViewFor(id)
        assertEquals(true, texts(v).containsAll(listOf("Enviar el informe", "Regar las macetas", "Llamar al dentista", "23:50")))
        assertEquals(false, "Reservar el tren" in texts(v))
        screen.runOnUiThread {
            val (w, h) = 900 to 640
            v.measure(android.view.View.MeasureSpec.makeMeasureSpec(w, android.view.View.MeasureSpec.EXACTLY), android.view.View.MeasureSpec.makeMeasureSpec(h, android.view.View.MeasureSpec.EXACTLY))
            v.layout(0, 0, w, h)
            val b = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).also { v.draw(Canvas(it)) }
            File(System.getProperty("folio.pictures")!!).apply { mkdirs() }.resolve("widget.png").outputStream().use { b.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
        val t = phone.open.first { it.text == "Regar las macetas" }
        app.sendBroadcast(android.content.Intent(app, Tick::class.java).setData(android.net.Uri.parse("folio:${t.block}")).putExtra(Reminders.PAGE, t.page))
        rest(2500)
        assertEquals(false, "Regar las macetas" in texts(widgets.getViewFor(id)))
        assertEquals(true, phone.done.any { it.block == t.block })
        // From the button of the widget.
        screen.runOnUiThread { phone.ask(MainActivity.TASK) }
        rest()
        assertEquals(Catch.Task, phone.catching)
    }

    @Test
    fun all() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(3000)
        snap("01-welcome")
        val (nb, garden, trip) = runBlocking { withContext(app.calls) { val n = app.folio.createNotebook("Casa"); val (a, b) = fill(n); Triple(n, a, b) } }
        screen.runOnUiThread { phone.opened(nb) }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest() }
        rest(1500)
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.home() }
            snap("02-home")
            ui { phone.section = 1 }
            snap("03-tasks")
            ui { phone.section = 0; phone.treeOpen = true }
            snap("04-tree")
            ui { phone.treeOpen = false; phone.palette = true }
            snap("05-palette")
            ui { phone.palette = false; phone.catching = Catch.Task }
            snap("06-catch")
            ui { phone.catching = null; phone.go(Place.Page(trip)) }
            snap("07-trip")
            ui { phone.go(Place.Page(garden), true) }
            snap("08-page")
            press("mobile-panel")
            snap("09-panel")
            press("mobile-close")
            rest(1500)
            press("mobile-more")
            snap("10-page-menu")
            screen.onAllNodesWithText(tr("mobile-page-cover")).onFirst().performClick()
            snap("11-cover")
            screen.onAllNodesWithContentDescription(tr("editor-header-cover-colinas")).onFirst().performClick()
            rest(1200)
            ui { phone.go(Place.Tabs) }
            snap("12-tabs")
            ui { phone.go(Place.Page(garden)) }
            screen.onAllNodesWithText("Calabacines", substring = true).onFirst().performTouchInput { longClick() }
            snap("13-block-menu")
            val l = phone.page!!.lines
            ui { phone.page!!.chosen = setOf(l[2].id, l[3].id) }
            snap("14-chosen")
            ui { phone.page!!.chosen = emptySet(); phone.page!!.focus = l[2].id }
            snap("15-writing")
            ui { phone.page!!.focus = l[3].id }
            snap("15-list")
            press("mobile-insert")
            snap("15-insert")
            screen.onAllNodesWithText(tr("mobile-kind-image")).onFirst()
            ui { phone.go(Place.Home) }
            ui { phone.go(Place.Settings) }
            snap("16-settings")
            ui { phone.go(Place.Bars) }
            snap("17-bars")
            ui { phone.go(Place.Trash) }
            snap("18-trash")
            ui { phone.go(Place.Notebooks) }
            snap("19-notebooks")
        }
    }
}
