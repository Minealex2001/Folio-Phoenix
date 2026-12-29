package app.folio

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.MotionEvent
import androidx.activity.compose.setContent
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performMouseInput
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextInputSelection
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.rightClick
import androidx.compose.ui.test.swipe
import androidx.compose.ui.text.TextRange
import androidx.lifecycle.ViewModelProvider
import app.folio.core.LessonAt
import app.folio.core.OyeVoice
import app.folio.core.QuillShut
import app.folio.core.ShutWhy
import app.folio.ui.Lesson
import app.folio.ui.Sheet
import app.folio.core.CalHealth
import app.folio.core.CanvasAct
import app.folio.core.Clash
import app.folio.core.ClashChoice
import app.folio.core.CopyAt
import app.folio.core.DataAct
import app.folio.core.DataPart
import app.folio.core.DataWhen
import app.folio.core.dataPlaces
import app.folio.core.dataWhenRaw
import app.folio.core.DrawLook
import app.folio.core.DriveAct
import app.folio.core.EventDraft
import app.folio.core.Face
import app.folio.core.Folio
import app.folio.core.InnerAct
import app.folio.core.Invited
import app.folio.core.KanbanAct
import app.folio.core.Lost
import app.folio.core.MeetCloud
import app.folio.core.MeetingLook
import app.folio.core.NewVersion
import app.folio.core.Notebook
import app.folio.core.NotebookRow
import app.folio.core.PageOut
import app.folio.core.PageSeen
import app.folio.core.PageWant
import app.folio.core.PagesOut
import app.folio.core.Part
import app.folio.core.Person
import app.folio.core.PlanLook
import app.folio.core.PropAct
import app.folio.core.QuillChoice
import app.folio.core.QuillCloud
import app.folio.core.QuillNow
import app.folio.core.QuillPainter
import app.folio.core.QuillWho
import app.folio.core.Reach
import app.folio.core.RecordLook
import app.folio.core.Remark
import app.folio.core.Sent as Pending
import app.folio.core.Shared
import app.folio.core.Spoken
import app.folio.core.Talk
import app.folio.core.TaskAct
import app.folio.core.TaskPick
import app.folio.core.WakeModel
import app.folio.core.WriterState
import app.folio.core.fell
import app.folio.core.tr
import app.folio.core.trOf
import app.folio.core.trWith
import app.folio.core.weatherCities
import app.folio.core.weatherSet
import app.folio.ui.AssistantWindow
import app.folio.ui.BoardView
import app.folio.ui.Carried
import app.folio.ui.FolioTheme
import app.folio.ui.Shape
import app.folio.ui.forcedHour
import app.folio.ui.shownOffset
import app.folio.ui.AssistantSettings
import app.folio.ui.Hues
import app.folio.ui.Life
import app.folio.ui.MemoryScreen
import app.folio.ui.Mode
import app.folio.ui.Pose
import app.folio.ui.Prop
import app.folio.ui.Rig
import app.folio.ui.colors
import app.folio.core.QuillReach
import app.folio.core.Via
import app.folio.ui.Quill as Drawn
import app.folio.ui.system
import app.folio.ui.trOf
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.ui.unit.dp
import java.io.File
import java.time.Duration
import java.time.LocalDate
import java.util.UUID
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowSystemClock

/** Here nobody starts what works in the background. */
class PicturesPhone : FolioPhone(), androidx.work.Configuration.Provider {
    override val workManagerConfiguration get() = androidx.work.Configuration.Builder().build()

    /**
     * AndroidX keeps the first `Application` of the process for every `ViewModel`. A phone has only one, but here each
     * test has its own: without this the screens of the second test are of the application of the first.
     */
    override fun onCreate() {
        val factory = ViewModelProvider.AndroidViewModelFactory::class.java
        factory.declaredFields.single { java.lang.reflect.Modifier.isStatic(it.modifiers) && it.type == factory }.apply { isAccessible = true }.set(null, null)
        super.onCreate()
    }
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
        nb.propAct(garden, PropAct.Add("multi_select"))
        for (t in listOf("casa", "primavera")) nb.propAct(garden, PropAct.Choose(nb.page(garden).props[0].id, t))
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

    /** Words written by hand: the keyboard corrects the word in the making, puts the cursor where it likes and goes on. */
    @Test
    fun handwriting() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { it to it.createPage(null, "A mano") } } }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)) }
        rest(1500)
        screen.runOnUiThread { phone.page!!.tail() }
        rest()
        lateinit var k: android.view.inputmethod.InputConnection
        fun hand(f: android.view.inputmethod.InputConnection.() -> Unit) { screen.runOnUiThread { k.f() }; rest(150) }
        fun at() = phone.page!!.current!!.let { it.text to it.cursor }
        screen.runOnUiThread { k = screen.activity.window.decorView.findFocus().onCreateInputConnection(android.view.inputmethod.EditorInfo())!! }
        val log = StringBuilder()
        // The word grows, and each time the whole of it is said again.
        for (w in listOf("h", "ho", "hola")) { hand { setComposingText(w, 1) }; log.append("${at()} ") }
        hand { finishComposingText() }
        // Written fast: the place, the region and the text in one go.
        hand { beginBatchEdit(); setSelection(4, 4); commitText(" ", 1); setComposingText("que", 1); endBatchEdit() }
        log.append("${at()} ")
        hand { beginBatchEdit(); setComposingRegion(0, 8); setComposingText("hola qué", 1); endBatchEdit() }
        log.append("${at()} ")
        hand { commitText("hola qué tal", 1) }
        log.append("${at()} ")
        // Again from the start, as when it reads all the line at once.
        hand { beginBatchEdit(); setSelection(0, 0); setComposingRegion(0, 12); commitText("hola, qué tal", 1); endBatchEdit() }
        log.append("${at()} ")
        hand { commitText(" estás", 1) }
        assertEquals("$log", "hola, qué tal estás" to 19, at())
        // Enter, and the first letters come before the keyboard knows of the line below.
        hand { commitText("\n", 1) }
        hand { setComposingText("p", 1); setComposingText("pe", 1); commitText("per", 1) }
        rest()
        assertEquals("per" to 3, at())
        assertEquals("hola, qué tal estás", phone.page!!.lines.let { it[it.size - 2].text })
        // The title and the other fields hear the same.
        fun again(name: String, said: () -> String) {
            screen.runOnUiThread { k = screen.activity.window.decorView.findFocus().onCreateInputConnection(android.view.inputmethod.EditorInfo())!! }
            hand { setComposingText("ho", 1) }
            hand { setComposingText("hola", 1); finishComposingText() }
            hand { beginBatchEdit(); setSelection(4, 4); commitText(" ", 1); setComposingText("que", 1); endBatchEdit() }
            hand { setComposingRegion(0, 8); commitText("hola qué tal", 1); commitText(" estás", 1) }
            assertEquals(name, "hola qué tal estás", said())
            assertEquals(name, 18, k.getTextBeforeCursor(99, 0)!!.length)
        }
        screen.runOnUiThread { phone.page!!.rename("") }
        rest()
        screen.onNodeWithContentDescription(tr("mobile-title-hint")).performClick()
        rest()
        again("title") { phone.page!!.title!! }
        screen.runOnUiThread { phone.catching = true }
        rest(1200)
        val task = androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.hasContentDescription(tr("mobile-new-task"))
        val roots = org.robolectric.shadows.ShadowDialog.getLatestDialog()
        screen.runOnUiThread { k = roots.window!!.decorView.findFocus().onCreateInputConnection(android.view.inputmethod.EditorInfo())!! }
        hand { setComposingText("ho", 1) }
        hand { setComposingText("hola", 1); finishComposingText(); commitText(" ", 1); setComposingText("que", 1); setComposingRegion(0, 8); commitText("hola qué tal", 1) }
        screen.onNode(task).assert(androidx.compose.ui.test.hasText("hola qué tal"))
        screen.runOnUiThread { phone.catching = false; phone.page!!.let { p -> p.focus = p.lines.first { it.text.isNotEmpty() }.id } }
        rest(900)
        screen.runOnUiThread { k = screen.activity.window.decorView.findFocus().onCreateInputConnection(android.view.inputmethod.EditorInfo())!! }
        // A Backspace of the keyboard at the start, where there is nothing to delete.
        hand { setSelection(0, 0); deleteSurroundingText(1, 0) }
        rest(1200)
        assertEquals(listOf("hola, qué tal estás", "per"), phone.page!!.lines.map { it.text }.filter { it.isNotEmpty() })
    }

    /** The tree comes with the finger from anywhere: over a block, over the title, over the first section. */
    @Test
    fun tree() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { it to fill(it).first } } }
        screen.runOnUiThread { phone.opened(nb) }
        rest(1500)
        fun slide(from: Float, to: Float, y: Float, on: Int = 0) {
            screen.onAllNodes(androidx.compose.ui.test.isRoot())[on].performTouchInput { down(androidx.compose.ui.geometry.Offset(width * from, height * y)); for (i in 1..12) moveTo(androidx.compose.ui.geometry.Offset(width * (from + (to - from) * i / 12), height * y), 16); up() }
            rest(900)
        }
        // What is said of the box of a task: that it is one, and how it is.
        fun boxes(v: android.view.View): List<String> {
            val from = v.accessibilityNodeProvider ?: return (v as? android.view.ViewGroup)?.let { g -> (0 until g.childCount).flatMap { boxes(g.getChildAt(it)) } }.orEmpty()
            return screen.onAllNodes(androidx.compose.ui.test.isToggleable()).fetchSemanticsNodes().mapNotNull { from.createAccessibilityNodeInfo(it.id) }.map { "${it.className} ${it.isCheckable} ${it.isChecked}" }
        }
        val said = mutableListOf<String>()
        screen.runOnUiThread { said += boxes(screen.activity.window.decorView) }
        assertEquals("$said", true, said.isNotEmpty() && said.all { it.contains(" true ") })
        slide(.3f, .9f, .5f)
        assertEquals("at home", true, phone.treeOpen)
        snap("tree-slid")
        slide(.7f, .1f, .5f)
        assertEquals("back", false, phone.treeOpen)
        // To the other side, the sections.
        slide(.9f, .2f, .8f)
        assertEquals(false to 1, phone.treeOpen to phone.section)
        slide(.3f, .9f, .8f)
        assertEquals(false to 0, phone.treeOpen to phone.section)
        screen.runOnUiThread { phone.go(Place.Page(page)) }
        rest(1500)
        for (y in listOf(.17f, .4f, .9f)) {
            slide(.2f, .8f, y)
            assertEquals("page $y", true, phone.treeOpen)
            slide(.7f, .1f, .5f)
            assertEquals("page $y back", false, phone.treeOpen)
        }
        // To the left a block is chosen, as before.
        slide(.8f, .3f, .4f)
        assertEquals(1, phone.page!!.chosen.size)
    }

    /** Plans, flows, the memory and the web. */
    @Test
    fun quillMore() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { n -> n to fill(n).first.also {
            n.quillMemoryAdd("Las tomateras van en el tejado, nunca antes de abril"); n.quillMemoryAdd("Prefiere las reuniones por la mañana")
            n.quillMemory("", null).facts.first().let { f -> n.quillMemoryPin(f.id, true) }
        } } } }
        fun model(m: String) { runBlocking { withContext(app.calls) { app.folio.quillUse("fake", null, m, null) } }; screen.runOnUiThread { phone.quill.look() }; rest(900) }
        fun until(what: String, f: () -> Boolean) { repeat(80) { if (f()) return; rest(200) }; throw AssertionError(what) }
        val q = phone.quill
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            screen.runOnUiThread { phone.likes.theme(t); phone.opened(nb); phone.go(Place.Page(page)) }
            rest(1500)
            model("fake-say:Lo haría así:\n1. Leer las notas del huerto\n2. Crear la página «Primavera» con lo pendiente\n3. Poner fecha a cada tarea")
            screen.runOnUiThread { q.fresh(false); q.show(); q.planning = true }
            rest(1200)
            // «@» brings a page.
            screen.onNodeWithContentDescription(tr("mobile-quill-hint")).performTextInput("@")
            rest(1200)
            snap("quill-at")
            screen.onAllNodesWithText("Lecturas").onLast().performClick()
            until("the page goes with it") { q.pages.isNotEmpty() }
            rest(900)
            screen.runOnUiThread { q.ask("Prepara la primavera") }
            until("it plans") { q.talk.turns.lastOrNull()?.plan != null && !q.talk.busy }
            snap("quill-plan")
            screen.onAllNodesWithContentDescription(tr("common-remove"))[1].performClick()
            until("a step less") { q.talk.turns.last().plan?.steps?.size == 2 }
            model("fake-tool:plan_step_done:{\"step\":1}")
            screen.onNodeWithText(tr("quillui-chat-plan-go")).performClick()
            until("it stops half way") { q.talk.turns.size == 2 && !q.talk.busy }
            assertEquals(PlanLook.HALTED, q.talk.turns[0].plan?.look)
            snap("quill-plan-half")
            screen.onAllNodesWithContentDescription(tr("mobile-more")).onLast().performClick()
            rest(900)
            screen.onNodeWithText(tr("quillui-chat-flows")).performClick()
            rest(1500)
            snap("quill-flows")
            if (t == "dark") { screen.onAllNodesWithContentDescription(tr("quillui-chat-flow-add"))[1].performClick(); rest(1200) }
            screen.onNodeWithContentDescription(tr("quillui-chat-flow-edit")).performClick()
            rest(1200)
            snap("quill-flow-edit")
            screen.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).onLast().performSemanticsAction(SemanticsActions.Dismiss)
            rest(1200)
            screen.onNodeWithText("Acta para …").performClick()
            rest(1200)
            snap("quill-flow-words")
            screen.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).onLast().performSemanticsAction(SemanticsActions.Dismiss)
            rest(900)
            screen.runOnUiThread { q.hide(); phone.go(Place.QuillMemory) }
            rest(1500)
            snap("quill-memory")
            screen.onNodeWithText("Prefiere las reuniones", substring = true).performClick()
            rest(1200)
            snap("quill-memory-one")
            screen.onNodeWithText(tr("mobile-delete")).performClick()
            rest(1500)
            snap("quill-memory-gone")
            screen.onNodeWithText(tr("mobile-undo")).performClick()
            rest(900)
            runBlocking { withContext(app.calls) { app.folio.setQuillWeb(true, "basic", "", null) } }
            screen.runOnUiThread { phone.go(Place.QuillWeb) }
            rest(1500)
            snap("quill-web")
            screen.onNodeWithText(app.folio.quillWeb().let { w -> w.engines.first { it.id == w.engine }.name }).performClick()
            rest(1200)
            snap("quill-web-engines")
            screen.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).onLast().performSemanticsAction(SemanticsActions.Dismiss)
            rest(900)
            screen.runOnUiThread { phone.goBack(); phone.goBack() }
            rest(900)
        }
    }

    /** Every part of Home, its landscapes and choosing them. The weather is of a made-up answer: nobody is asked. */
    @Test
    fun homeParts() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        val now = System.currentTimeMillis()
        val steps = (0 until 120).joinToString(",") { i ->
            val at = java.time.Instant.ofEpochMilli(now - now % 3_600_000 + i * 3_600_000L)
            val h = at.atZone(java.time.ZoneId.systemDefault()).hour
            val sky = if (h in 8..19) listOf("partlycloudy_day", "rain", "clearsky_day", "cloudy")[i / 24 % 4] else "clearsky_night"
            """{"time":"$at","data":{"instant":{"details":{"air_temperature":${9 + 6 * kotlin.math.sin((h - 9) / 24.0 * 6.283)},"wind_speed":4.2}},"next_1_hours":{"summary":{"symbol_code":"$sky"},"details":{"precipitation_amount":0.2}}}}"""
        }
        val place = weatherCities("Vigo").first().place
        java.io.File(app.filesDir, "weather.json").writeText(org.json.JSONObject(mapOf("place" to org.json.JSONObject(place), "text" to """{"properties":{"timeseries":[$steps]}}""", "changed" to "", "until" to now + 3_600_000)).toString())
        val likes = phone.likes
        screen.runOnUiThread {
            forcedHour = 10.4f
            likes.weather(weatherSet("", place, false))
            phone.opened(nb)
        }
        rest(2500)
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            screen.runOnUiThread { likes.theme(t); likes.parts(listOf("weather", "clock", "calendar", "capture", "shortcuts", "tip")); phone.go(Place.Home) }
            rest(2500)
            snap("home-parts-1")
            screen.runOnUiThread { likes.parts(listOf("search", "notebook", "cloud", "activity", "roots")) }
            rest(1500)
            snap("home-parts-2")
            screen.runOnUiThread { likes.parts(listOf("repeats", "bookmarks", "databases", "favorites", "news")) }
            rest(1500)
            snap("home-parts-3")
            screen.runOnUiThread { phone.go(Place.Arrange) }
            rest(2000)
            snap("home-arrange")
            screen.onNodeWithText(tr("ui-scene-mountains")).performClick()
            screen.onNodeWithText(tr("ui-tint-hour")).performClick()
            rest(1500)
            assertTrue(likes.scene == "mountains" && likes.tint == "hour")
            for ((scene, h) in listOf("mountains" to 19.2f, "sea" to 23f, "dunes" to 7.6f)) {
                screen.runOnUiThread { forcedHour = h; phone.goBack(); likes.parts(listOf("today")); likes.scene(scene) }
                rest(2000)
                snap("home-$scene")
                screen.runOnUiThread { phone.go(Place.Arrange) }
                rest(800)
            }
            screen.runOnUiThread { forcedHour = 10.4f; likes.scene("hills"); likes.tint("accent"); likes.takeParts(""); phone.goBack() }
            rest(600)
        }
        forcedHour = null
    }

    /** Calendars of an account and at an address, from a small server of the test. */
    @Test
    fun calendarLinks() {
        Keys.begin()
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val day = LocalDate.now()
        val plain = "$day".replace("-", "")
        fun ics(uid: String, title: String, from: String, to: String) = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//x//x//ES\r\nX-WR-CALNAME:Fiestas de Lavapiés\r\nBEGIN:VEVENT\r\nUID:$uid\r\nDTSTAMP:20270101T000000Z\r\nDTSTART$from\r\nDTEND$to\r\nSUMMARY:$title\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        val items = java.util.concurrent.ConcurrentSkipListMap<String, Pair<Int, String>>()
        items["/cal/work/a.ics"] = 1 to ics("a", "Revisión del trimestre", ":${plain}T100000", ":${plain}T113000")
        val srv = com.sun.net.httpserver.HttpServer.create(java.net.InetSocketAddress("127.0.0.1", 0), 0)
        srv.createContext("/") { x ->
            val path = x.requestURI.path
            val body = x.requestBody.readBytes().decodeToString()
            fun head(n: String) = x.requestHeaders.getFirst(n)
            fun say(code: Int, text: String = "") { val b = text.toByteArray(); x.sendResponseHeaders(code, if (b.isEmpty()) -1 else b.size.toLong()); if (b.isNotEmpty()) x.responseBody.write(b); x.close() }
            fun item(p: String, n: Int, d: String?) = "<response><href>$p</href><propstat><prop><getetag>\"$n\"</getetag>${d?.let { "<C:calendar-data>$it</C:calendar-data>" }.orEmpty()}</prop><status>HTTP/1.1 200 OK</status></propstat></response>"
            fun multi(t: String) = say(207, "<?xml version=\"1.0\"?><multistatus xmlns=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\">$t</multistatus>")
            when {
                path == "/fiestas.ics" -> say(200, ics("f", "Verbena", ";VALUE=DATE:$plain", ";VALUE=DATE:${"${day.plusDays(1)}".replace("-", "")}"))
                head("Authorization") == null -> say(401)
                x.requestMethod == "PROPFIND" && path.startsWith("/cal/work") -> multi("<response><href>/cal/work/</href><propstat><prop><resourcetype><collection/><C:calendar/></resourcetype><displayname>Trabajo</displayname><current-user-privilege-set><privilege><all/></privilege></current-user-privilege-set></prop><status>HTTP/1.1 200 OK</status></propstat></response>" + if (head("Depth") == "1") items.entries.joinToString("") { item(it.key, it.value.first, null) } else "")
                x.requestMethod == "REPORT" -> if ("sync-collection" in body) say(403) else multi(items.entries.filter { "calendar-multiget" !in body || it.key in body }.joinToString("") { item(it.key, it.value.first, it.value.second) })
                x.requestMethod == "PUT" -> {
                    val was = items[path]?.first
                    if (head("If-Match").let { it != null && it != "\"$was\"" }) say(412) else { items[path] = (was ?: 0) + 1 to body; x.responseHeaders.add("ETag", "\"${(was ?: 0) + 1}\""); say(201) }
                }
                else -> say(404)
            }
        }
        srv.executor = java.util.concurrent.Executors.newCachedThreadPool()
        srv.start()
        val at = "http://127.0.0.1:${srv.address.port}"
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest() }
        fun field(i: Int) = screen.onAllNodes(androidx.compose.ui.test.hasSetTextAction())[i]
        fun until(f: () -> Boolean) { repeat(60) { if (!f()) rest(200) }; assertTrue(f()) }
        ui { phone.likes.theme("dark"); phone.opened(nb) }
        rest(1500)
        theme = "dark-"
        ui { phone.go(Place.CalLinks) }
        until { phone.linked.links != null }
        snap("cal-links-none")
        // An address.
        screen.onNodeWithText(tr("cal-integ-ics")).performScrollTo().performClick()
        rest(1200)
        field(0).performTextInput("$at/fiestas.ics")
        rest()
        screen.onNodeWithText(tr("cal-connect-check")).performClick()
        until { screen.onAllNodesWithText(tr("cal-connect-add")).fetchSemanticsNodes().isNotEmpty() }
        rest(800)
        snap("cal-sub-new")
        screen.onNodeWithText(tr("cal-connect-add")).performClick()
        until { phone.linked.links?.subs?.size == 1 }
        rest(1500)
        // An account.
        screen.onNodeWithText("CalDAV").performScrollTo().performClick()
        rest(1200)
        field(0).performTextInput("$at/cal/work/")
        field(1).performTextInput("ana")
        field(2).performTextInput(UUID.randomUUID().toString())
        rest()
        snap("cal-sign-in")
        screen.onAllNodesWithText(tr("cal-acct-connect")).let { it[it.fetchSemanticsNodes().size - 1] }.performClick()
        until { screen.onAllNodesWithText(tr("cal-acct-title-pick")).fetchSemanticsNodes().isNotEmpty() }
        rest(800)
        snap("cal-pick")
        screen.onNodeWithText(tr("cal-acct-ok")).performClick()
        until { phone.linked.links?.accounts?.firstOrNull()?.health == CalHealth.GOOD }
        rest(1500)
        val mine = phone.calendars.first { it.service == "caldav" }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.notice = null }
            snap("cal-account")
            ui { phone.goBack() }
            snap("cal-links")
            ui { phone.go(Place.CalAccount(phone.linked.links!!.accounts[0].id)) }
        }
        // One is made in it: it is on the server at once.
        ui { while (phone.place != Place.Home) phone.goBack(); phone.section = 2; phone.changeEvents(mine.id) { addEvent(EventDraft(mine.id, "Dentista", "", "", "$day", 720u, "$day", 780u, false, null, listOf(10u))) } }
        until { items.values.any { "Dentista" in it.second } && phone.linked.busy == 0 }
        // Changed here and there: theirs stays, and it is said.
        val (path, v) = items.entries.first { "Dentista" in it.value.second }.toPair()
        items[path] = v.first + 1 to v.second.replace("SUMMARY:Dentista", "SUMMARY:Dentista (otra hora)")
        val e = phone.events.first { it.title == "Dentista" }
        ui { phone.moveEvent(e, EventDraft(mine.id, "Dentista", "", "", "$day", 840u, "$day", 900u, false, null, listOf(10u)), Reach.ALL) }
        until { phone.linked.clashes.size == 1 && phone.linked.busy == 0 }
        rest(1000)
        for (t in listOf("light", "dark")) { theme = "$t-"; ui { phone.likes.theme(t); phone.notice = null }; snap("cal-clash") }
        screen.onNodeWithText(tr("cal-conflict-view-mine")).performClick()
        snap("cal-clash-both")
        screen.onNodeWithText(tr("cal-conflict-recover")).performClick()
        until { phone.linked.clashes.isEmpty() && phone.linked.busy == 0 && phone.events.any { it.title == "Dentista" && it.minute == 840u } }
        // Its account can be left.
        ui { phone.go(Place.CalAccount(phone.linked.links!!.accounts[0].id)) }
        rest(1200)
        screen.onNodeWithText(tr("cal-acct-disconnect")).performScrollTo().performClick()
        rest(1200)
        screen.onAllNodesWithText(tr("cal-acct-disconnect")).let { it[it.fetchSemanticsNodes().size - 1] }.performClick()
        until { phone.linked.links?.accounts?.isEmpty() == true && phone.calendars.none { it.service == "caldav" } }
        assertTrue(phone.place == Place.Home || phone.place == Place.CalLinks)
        srv.stop(0)
    }

    /** A PDF made by hand, of three leaves, with a highlight and a note in the first. */
    private fun pdf(file: java.io.File) {
        val leaves = listOf(listOf("Informe de la obra", "La cubierta se cambia en marzo.", "El presupuesto incluye la retirada."), listOf("Materiales", "Teja curva y canalones de cobre.", "La cubierta lleva aislante."), listOf("Plazos", "Seis semanas desde la firma."))
        val marks = "/Annots [ << /Type /Annot /Subtype /Highlight /Rect [50 640 330 665] /QuadPoints [50 665 330 665 50 640 330 640] /C [1 0.9 0] /Contents (Confirmar fecha) >> << /Type /Annot /Subtype /Text /Rect [300 500 320 520] /Contents (Llamar) >> ]"
        val all = mutableListOf("<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [${leaves.indices.joinToString(" ") { "${4 + it * 2} 0 R" }}] /Count ${leaves.size} >>", "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
        leaves.forEachIndexed { i, l ->
            val text = "BT /F1 26 Tf 50 720 Td (${l[0]}) Tj /F1 18 Tf " + l.drop(1).joinToString(" ") { "0 -${if (it == l[1]) 75 else 30} Td ($it) Tj" } + " ET"
            all.add("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents ${5 + i * 2} 0 R /Resources << /Font << /F1 3 0 R >> >> ${if (i == 0) marks else ""} >>")
            all.add("<< /Length ${text.length} >>\nstream\n$text\nendstream")
        }
        val out = StringBuilder("%PDF-1.4\n")
        val at = all.mapIndexed { i, o -> out.length.also { out.append("${i + 1} 0 obj\n$o\nendobj\n") } }
        val x = out.length
        out.append("xref\n0 ${all.size + 1}\n0000000000 65535 f \n")
        at.forEach { out.append("%010d 00000 n \n".format(it)) }
        out.append("trailer\n<< /Size ${all.size + 1} /Root 1 0 R >>\nstartxref\n$x\n%%EOF")
        file.writeBytes(out.toString().toByteArray(Charsets.ISO_8859_1))
    }

    /** Seen in the page: a PDF, a film and a sound. */
    @Test
    fun media() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        val page = runBlocking {
            withContext(app.calls) {
                nb.createPage(null, "La obra").also { p ->
                    val f = java.io.File(app.cacheDir, "Informe.pdf").also { pdf(it) }
                    nb.addFile(p, null, f.path, "doc")
                    for ((n, i) in listOf("Visita.mp4" to "film", "Nota de voz.m4a" to "voice")) nb.addFile(p, null, java.io.File(app.cacheDir, n).apply { writeBytes(ByteArray(4000)) }.path, i)
                }
            }
        }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest() }
        fun until(f: () -> Boolean) { repeat(60) { if (!f()) rest(200) }; assertTrue(f()) }
        fun has(text: String) = screen.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
        org.robolectric.shadows.ShadowMediaPlayer.setMediaInfoProvider { org.robolectric.shadows.ShadowMediaPlayer.MediaInfo(84_000, 0) }
        ui { phone.likes.theme("dark"); phone.opened(nb); phone.go(Place.Page(page)) }
        rest(1500)
        theme = "dark-"
        snap("media-cards")
        ui { phone.page!!.within { seeInPage(page, "doc", true) } }
        until { has(trOf("media-pdf-page-of", mapOf("page" to "1", "pages" to "3"))) }
        rest(1500)
        snap("media-pdf")
        screen.onNodeWithContentDescription(tr("media-pdf-next")).performClick()
        until { has(trOf("media-pdf-page-of", mapOf("page" to "2", "pages" to "3"))) }
        screen.onNodeWithText("Informe.pdf").assertExists()
        // It is below, and what is not in sight is not there.
        val voice = androidx.compose.ui.test.hasText("Nota de voz.m4a")
        screen.onAllNodes(androidx.compose.ui.test.hasScrollToIndexAction() and androidx.compose.ui.test.hasAnyDescendant(androidx.compose.ui.test.hasText("Informe.pdf"))).onLast().performScrollToNode(voice)
        rest()
        screen.onNode(voice).performClick()
        until { screen.onAllNodesWithContentDescription(tr("media-mute")).fetchSemanticsNodes().isNotEmpty() }
        rest(800)
        snap("media-sound")
        ui { phone.go(Place.Paper(page, "doc", phone.page!!.lines.first { it.id == "doc" }.row.file!!, "Informe.pdf")) }
        until { screen.onNodeWithContentDescription(tr("media-pdf-find")).fetchSemanticsNode().config.getOrNull(androidx.compose.ui.semantics.SemanticsProperties.Disabled) == null }
        rest(1500)
        screen.onNodeWithContentDescription(tr("media-pdf-find")).performClick()
        rest()
        screen.onAllNodes(androidx.compose.ui.test.hasSetTextAction())[0].performTextInput("cubierta")
        until { screen.mainClock.advanceTimeBy(350); has(trOf("media-pdf-hit-of", mapOf("hit" to "1", "hits" to "2"))) }
        rest(1500)
        snap("media-pdf-find")
        screen.onNodeWithContentDescription(tr("mobile-more")).performClick()
        until { has(tr("media-pdf-bring")) }
        rest(600)
        snap("media-pdf-menu")
        screen.onNodeWithText(tr("media-pdf-bring")).performClick()
        until { phone.place == Place.Page(page) && phone.page!!.lines.count { it.row.kind == "quote" } == 1 }
        rest(1200)
        snap("media-pdf-marks")
    }

    /** A keyboard and a mouse, as in DeX. */
    @Test
    fun keyboard() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun until(what: String, f: () -> Boolean) { repeat(100) { if (f()) return; rest(200) }; throw AssertionError(what) }
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        fun press(code: Int, meta: Int = 0): Boolean {
            var took = false
            screen.runOnUiThread { took = screen.activity.dispatchKeyEvent(android.view.KeyEvent(0, 0, android.view.KeyEvent.ACTION_DOWN, code, 0, meta)) }
            rest(400)
            return took
        }
        val ctrl = android.view.KeyEvent.META_CTRL_ON or android.view.KeyEvent.META_CTRL_LEFT_ON
        val shift = android.view.KeyEvent.META_SHIFT_ON
        screen.runOnUiThread { phone.opened(nb) }
        until("there are pages") { phone.tree.any { !it.section && !it.folder } }
        assertTrue(press(android.view.KeyEvent.KEYCODE_K, ctrl) && phone.palette)
        assertTrue(press(android.view.KeyEvent.KEYCODE_ESCAPE) && !phone.palette)
        assertTrue(press(android.view.KeyEvent.KEYCODE_N, ctrl))
        until("a new page") { phone.page?.lines?.isNotEmpty() == true || phone.place is Place.Page }
        val made = (phone.place as Place.Page).id
        // What is written alone is of the text.
        assertFalse(phone.key(android.view.KeyEvent(android.view.KeyEvent.ACTION_DOWN, android.view.KeyEvent.KEYCODE_K)))
        assertTrue(press(android.view.KeyEvent.KEYCODE_W, ctrl) && made !in phone.tabs)
        assertTrue(press(android.view.KeyEvent.KEYCODE_COMMA, ctrl) && phone.place == Place.Settings)
        assertTrue(press(android.view.KeyEvent.KEYCODE_DPAD_LEFT, android.view.KeyEvent.META_ALT_ON) && phone.place != Place.Settings)

        // Bold, and undone.
        val p = phone.tree.first { it.title == "Huerto" }
        screen.runOnUiThread { phone.go(Place.Page(p.id)) }
        until("its text") { phone.page?.lines?.any { it.row.kind == "paragraph" && it.text.isNotBlank() } == true }
        val state = phone.page!!
        val line = state.lines.first { it.row.kind == "paragraph" && it.text.isNotBlank() }
        val was = line.text
        screen.runOnUiThread { state.focus = line.id; line.field = line.field.copy(selection = androidx.compose.ui.text.TextRange(0, 4)) }
        rest(600)
        assertTrue(press(android.view.KeyEvent.KEYCODE_B, ctrl))
        until("it is bold") { state.lines.first { it.id == line.id }.text.startsWith("**") }
        assertTrue(press(android.view.KeyEvent.KEYCODE_Z, ctrl))
        until("it is as it was") { state.lines.first { it.id == line.id }.text == was }
        assertTrue(press(android.view.KeyEvent.KEYCODE_Z, ctrl or shift))
        until("it is bold again") { state.lines.first { it.id == line.id }.text.startsWith("**") }
        assertTrue(press(android.view.KeyEvent.KEYCODE_ESCAPE) && state.focus == null)

        // The right button: the menu of the block, which on a phone comes by holding.
        screen.onNodeWithText("Calabacines").performMouseInput { rightClick() }
        rest(900)
        assertTrue(screen.onAllNodesWithText(tr("mobile-duplicate")).fetchSemanticsNodes().isNotEmpty())
        snap("mouse-block")
        screen.runOnUiThread { phone.goBack() }
        rest(900)
        screen.runOnUiThread { phone.treeOpen = true }
        rest(900)
        screen.onAllNodesWithText("Huerto").onLast().performMouseInput { rightClick() }
        rest(900)
        assertTrue(screen.onAllNodesWithText(tr("mobile-duplicate")).fetchSemanticsNodes().isNotEmpty())
        snap("mouse-menu")
    }

    /** Two people in a meeting, told apart by their voice (here, by how loud they are). */
    @Test
    fun voices() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun until(what: String, f: () -> Boolean) { repeat(100) { if (f()) return; rest(200) }; throw AssertionError(what) }
        fun has(text: String) = screen.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
        app.filesDir.resolve("ears.txt").writeText("Vale, entonces las tomateras van al fondo, donde da el sol.\nSí, pero falta decidir quién riega en agosto.\n")
        app.filesDir.resolve("voices.txt").writeText("")
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        fun tone(ms: Int, by: Int) = ByteArray(ms * 32).also { b -> for (i in 0 until ms * 16) { val v = (kotlin.math.sin(i * .17) * by).toInt(); b[i * 2] = v.toByte(); b[i * 2 + 1] = (v shr 8).toByte() } }
        fun hold(title: String): Place.Meeting {
            val r = runBlocking { withContext(app.calls) { nb.meetingRecord(title, null, false) } }
            for ((ms, by) in listOf(8000 to 9000, 1500 to 0, 7000 to 2500, 1500 to 0)) r.feed(tone(ms, by))
            until("it is heard") { r.now().heard == 2u }
            r.stop()
            until("it ends") { r.now().look == RecordLook.DONE }
            app.folio.recordingSeen()
            return Place.Meeting(r.now().page, r.now().block)
        }
        screen.runOnUiThread { phone.likes.theme("dark"); phone.opened(nb) }
        theme = "dark-"
        val one = hold("El huerto en agosto")
        screen.runOnUiThread { phone.go(one) }
        until("who speaks is told") { has("Hablante 2") }
        rest(1200)
        snap("voices-new")
        screen.onAllNodesWithText("Hablante 1")[1].performClick()
        rest()
        screen.onAllNodes(androidx.compose.ui.test.hasSetTextAction()).onLast().performTextInput("Ana Ruiz")
        rest(900)
        snap("voices-who")
        screen.onNodeWithText(tr("common-save")).performClick()
        until("she has a name") { has("Ana Ruiz") }
        // Another day, she is known.
        val two = hold("El huerto en septiembre")
        screen.runOnUiThread { phone.go(two) }
        until("she is known") { has(tr("meet-page-voices-st-recognised")) }
        rest(1200)
        snap("voices-known")
        screen.runOnUiThread { phone.go(Place.Voices) }
        until("she is saved") { has("Ana Ruiz") && has(tr("meet-voices-recognise")) }
        rest(900)
        snap("voices-saved")
        screen.onNodeWithText("Ana Ruiz").performScrollTo().performClick()
        rest()
        screen.onNodeWithText(tr("meet-voices-m-forget")).performClick()
        until("she is not") { has(tr("meet-voices-empty-body")) }
        snap("voices-forgotten")
        screen.onNodeWithText(tr("mobile-undo")).performScrollTo().performClick()
        until("she is back") { has("Ana Ruiz") }
        screen.runOnUiThread { phone.go(Place.Ears) }
        until("the switch is there") { has(tr("meet-settings-split-speakers")) }
        rest(900)
        screen.onNodeWithText(tr("meet-settings-split-speakers")).performScrollTo()
        snap("voices-ears")
    }

    /** Spotify, against one of here (its address, in `build.gradle.kts`). */
    @Test
    fun music() {
        Keys.begin()
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val told = java.util.concurrent.CopyOnWriteArrayList<String>()
        val songs = listOf("Mareas" to "Lúa Nova", "El faro" to "Costa Norte", "Horas lentas" to "Ana Riego", "Papel y tinta" to "Costa Norte", "Invierno en casa" to "Lúa Nova", "Los tejados" to "Ana Riego")
        val port = 43219
        fun pics(n: Int) = """[{"url":"http://127.0.0.1:$port/pic/$n","width":300,"height":300}]"""
        fun song(n: Int) = """{"uri":"spotify:track:$n","name":"${songs[n].first}","duration_ms":${190_000 + n * 9000},"artists":[{"name":"${songs[n].second}"}],"album":{"name":"Orilla","images":${pics(n)}}}"""
        fun list(name: String, n: Int) = """{"uri":"spotify:playlist:$n","name":"$name","owner":{"display_name":"Ana Riego"},"images":${pics(n)},"items":{"total":${n * 7 + 6}}}"""
        fun items(all: List<String>) = all.joinToString(",", """{"next":null,"total":${all.size},"items":[""", "]}")
        val srv = com.sun.net.httpserver.HttpServer.create(java.net.InetSocketAddress("127.0.0.1", port), 0)
        var on = true
        srv.createContext("/") { x ->
            val path = x.requestURI.path
            val body = x.requestBody.readBytes().decodeToString()
            fun raw(code: Int, b: ByteArray) { x.sendResponseHeaders(code, b.size.toLong()); x.responseBody.write(b); x.close() }
            fun say(text: String) = raw(200, text.toByteArray())
            if (x.requestMethod != "GET" && path != "/api/token") told.add("${x.requestMethod} ${x.requestURI} $body")
            when {
                path == "/api/token" -> say("""{"access_token":"a","refresh_token":"r","expires_in":3600}""")
                path == "/api/get" -> say("""{"syncedLyrics":"[00:10.00] Sube la marea despacio\n[00:42.00] y el puerto se queda en silencio\n[00:50.00] Nadie pregunta la hora\n[00:58.00] nadie recoge las redes\n[01:10.00] Sube la marea despacio","plainLyrics":""}""")
                path.startsWith("/pic/") -> {
                    val n = path.removePrefix("/pic/").toInt()
                    val b = android.graphics.Bitmap.createBitmap(300, 300, android.graphics.Bitmap.Config.ARGB_8888)
                    val c = android.graphics.Canvas(b)
                    c.drawColor(android.graphics.Color.HSVToColor(floatArrayOf(n * 61f % 360, .45f, .45f)))
                    c.drawCircle(150f, 190f, 90f, android.graphics.Paint().apply { color = android.graphics.Color.HSVToColor(floatArrayOf(n * 61f % 360 + 20, .3f, .85f)) })
                    raw(200, java.io.ByteArrayOutputStream().also { b.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }.toByteArray())
                }
                x.requestMethod != "GET" -> { if (path.endsWith("/pause")) on = false; if (path.endsWith("/play")) on = true; say("{}") }
                path == "/v1/me" -> say("""{"display_name":"Ana Riego"}""")
                path == "/v1/me/player" -> say("""{"device":{"name":"Altavoz del salón","volume_percent":40},"item":${song(0)},"is_playing":$on,"progress_ms":47000,"repeat_state":"off","shuffle_state":true}""")
                path == "/v1/me/player/devices" -> say("""{"devices":[{"id":"d1","name":"Altavoz del salón","type":"Speaker","is_active":true},{"id":"d2","name":"Portátil","type":"Computer","is_active":false}]}""")
                path == "/v1/me/player/queue" -> say("""{"queue":[${song(1)},${song(2)},${song(3)}]}""")
                path == "/v1/me/player/recently-played" -> say(items(listOf(3, 4, 5, 1).map { """{"track":${song(it)}}""" }))
                path == "/v1/me/tracks" -> say(items(songs.indices.map { """{"track":${song(it)}}""" }))
                path.startsWith("/v1/playlists/") -> say(items(songs.indices.map { """{"item":${song(it)}}""" }))
                path == "/v1/me/playlists" -> say(items(listOf(list("Para leer", 1), list("Paseos", 2), list("Domingo por la mañana", 3))))
                path == "/v1/me/library/contains" -> say("[true]")
                path == "/v1/search" -> say("""{"tracks":${items(listOf(song(1), song(3)))},"artists":${items(listOf("""{"uri":"spotify:artist:1","name":"Costa Norte","images":${pics(4)}}"""))},"albums":${items(listOf("""{"uri":"spotify:album:1","name":"Orilla","artists":[{"name":"Costa Norte"}],"images":${pics(5)},"total_tracks":6,"release_date":"2024"}"""))},"playlists":${items(emptyList())}}""")
                else -> raw(404, "{}".toByteArray())
            }
        }
        srv.executor = java.util.concurrent.Executors.newCachedThreadPool()
        srv.start()
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        val page = runBlocking { withContext(app.calls) { nb.createPage(null, "Escuchar") } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest() }
        fun field(i: Int) = screen.onAllNodes(androidx.compose.ui.test.hasSetTextAction())[i]
        fun until(f: () -> Boolean) { repeat(60) { if (!f()) rest(200) }; assertTrue(f()) }
        fun has(text: String) = screen.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
        fun last(text: String) = screen.onAllNodesWithText(text).let { it[it.fetchSemanticsNodes().size - 1] }
        ui { phone.likes.theme("dark"); phone.opened(nb) }
        rest(1500)
        theme = "dark-"
        ui { phone.go(Place.Music) }
        until { phone.music.state != null && has(tr("music-step-app")) }
        rest(600)
        snap("music-connect")
        screen.onNodeWithText(tr("music-sign-in")).performScrollTo()
        field(0).performTextInput("ab".repeat(16))
        rest()
        screen.onNodeWithText(tr("music-sign-in")).performScrollTo().performClick()
        // What the browser would do.
        val shadow = org.robolectric.Shadows.shadowOf(app)
        var sent: android.net.Uri? = null
        until { shadow.nextStartedActivity?.data?.takeIf { it.path == "/authorize" }?.let { sent = it }; sent != null }
        val back = java.net.URL("${sent!!.getQueryParameter("redirect_uri")}?code=x&state=${sent!!.getQueryParameter("state")}")
        val left = Thread { runCatching { back.readText() } }.apply { start() }
        until { phone.place == Place.Music && has("Para leer") && has("Papel y tinta") }
        left.join(5000)
        rest(2500)
        snap("music-home")
        screen.onNodeWithText(tr("music-search")).performClick()
        rest(800)
        field(0).performTextInput("costa")
        until { screen.mainClock.advanceTimeBy(400); has("El faro") && has("Orilla") }
        rest(1500)
        snap("music-search")
        screen.onNodeWithText(tr("music-library")).performClick()
        until { has("Paseos") }
        rest(1500)
        snap("music-library")
        screen.onNodeWithText("Domingo por la mañana").performClick()
        until { has("Los tejados") }
        rest(1500)
        snap("music-list")
        screen.onNodeWithText("Horas lentas").performClick()
        until { told.any { "spotify:playlist:3" in it && "spotify:track:2" in it } }
        rest(1500)
        // What sounds.
        ui { phone.go(Place.Player) }
        until { phone.music.now?.title == "Mareas" }
        rest(1500)
        snap("music-player")
        screen.onNodeWithText(tr("music-words")).performClick()
        until { phone.music.words?.ready == true }
        rest(1800)
        snap("music-words")
        screen.onNodeWithText(tr("music-queue")).performClick()
        until { phone.music.queue?.size == 3 }
        rest(1200)
        snap("music-queue")
        screen.onNodeWithText("Altavoz del salón").performScrollTo().performClick()
        until { has("Portátil") }
        rest(1200)
        snap("music-places")
        last("Portátil").performClick()
        until { told.any { "d2" in it } }
        rest(1500)
        screen.onAllNodesWithContentDescription(tr("music-pause"))[0].performClick()
        until { told.any { "/pause" in it } && phone.music.now?.on == false }
        rest(1800)
        // Its menu, and into a page.
        ui { phone.go(Place.Page(page)) }
        rest(1200)
        ui { phone.go(Place.Player) }
        rest(1200)
        screen.onAllNodesWithContentDescription(tr("mobile-more"))[0].performClick()
        rest(1500)
        snap("music-song")
        last(tr("music-into-page")).performClick()
        until { runBlocking { withContext(app.calls) { nb.page(page) } }.rows.any { it.kind == "spotify" } }
        ui { phone.go(Place.Page(page)) }
        rest(2000)
        snap("music-page")
        // Home, and the light theme.
        ui { phone.go(Place.Home) }
        rest(1000)
        ui { phone.likes.parts(listOf("music", "links")) }
        rest(1500)
        snap("music-part")
        ui { phone.likes.theme("light"); phone.go(Place.Player) }
        rest(1500)
        theme = "light-"
        snap("music-player")
        ui { phone.go(Place.MusicSetup) }
        rest(1200)
        snap("music-account")
        screen.onNodeWithText(tr("music-disconnect")).performClick()
        rest(1200)
        last(tr("music-disconnect")).performClick()
        until { phone.music.state?.connected == false && phone.music.now == null }
        srv.stop(0)
    }

    /** A board that brings tasks from GitHub, both sides at once, and a channel. */
    @Test
    fun links() {
        Keys.begin()
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val token = UUID.randomUUID().toString()
        val issues = java.util.concurrent.ConcurrentSkipListMap<Int, org.json.JSONObject>()
        val told = java.util.concurrent.CopyOnWriteArrayList<String>()
        val clock = java.util.concurrent.atomic.AtomicInteger()
        fun put(n: Int, what: org.json.JSONObject): org.json.JSONObject {
            val now = "2026-12-26T10:00:%02dZ".format(clock.incrementAndGet())
            val i = org.json.JSONObject((issues[n] ?: org.json.JSONObject("""{"number":$n,"body":null,"state":"open","labels":[],"html_url":"https://github.com/folio/app/issues/$n","created_at":"$now"}""")).toString())
            for (k in what.keys()) i.put(k, if (k == "labels") org.json.JSONArray(what.getJSONArray(k).let { l -> (0 until l.length()).map { org.json.JSONObject().put("name", l.getString(it)) } }) else what.get(k))
            i.put("updated_at", now)
            issues[n] = i
            return i
        }
        put(212, org.json.JSONObject("""{"title":"La búsqueda no encuentra acentos","labels":["bug"]}"""))
        put(214, org.json.JSONObject("""{"title":"Cambiar el icono de la barra","labels":["doing"]}"""))
        put(215, org.json.JSONObject("""{"title":"Copiar un enlace a un bloque","labels":[]}"""))
        val srv = com.sun.net.httpserver.HttpServer.create(java.net.InetSocketAddress("127.0.0.1", 0), 0)
        srv.createContext("/") { x ->
            val path = x.requestURI.path
            val body = x.requestBody.readBytes().decodeToString()
            fun say(code: Int, text: String) { val b = text.toByteArray(); x.sendResponseHeaders(code, b.size.toLong()); x.responseBody.write(b); x.close() }
            val one = path.removePrefix("/repos/folio/app/issues/").toIntOrNull()
            when {
                path == "/canal" -> { told.add(org.json.JSONObject(body).getString("text")); say(200, "{}") }
                x.requestHeaders.getFirst("Authorization") != "Bearer $token" -> say(401, "{}")
                path == "/user" -> say(200, """{"login":"ana-riego"}""")
                path == "/user/repos" -> say(200, """[{"full_name":"folio/app"},{"full_name":"folio/web"}]""")
                path.endsWith("/labels") -> say(200, """[{"name":"doing"},{"name":"bug"}]""")
                path == "/repos/folio/app/issues" -> {
                    val since = Regex("since=([^&]+)").find(x.requestURI.query.orEmpty())?.groupValues?.get(1)
                    say(200, issues.values.filter { if (since == null) it.getString("state") == "open" else it.getString("updated_at") >= since }.joinToString(",", "[", "]"))
                }
                one != null && x.requestMethod == "PATCH" -> say(200, put(one, org.json.JSONObject(body)).toString())
                one != null -> say(200, issues[one].toString())
                else -> say(404, "{}")
            }
        }
        srv.executor = java.util.concurrent.Executors.newCachedThreadPool()
        srv.start()
        val at = "http://127.0.0.1:${srv.address.port}"
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        val page = runBlocking { withContext(app.calls) { nb.createPage(null, "Folio").also { nb.add(it, null, "kanban", "", null, "board") } } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest() }
        fun field(i: Int) = screen.onAllNodes(androidx.compose.ui.test.hasSetTextAction())[i]
        fun until(f: () -> Boolean) { repeat(60) { if (!f()) rest(200) }; assertTrue(f()) }
        fun has(text: String) = screen.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()
        fun last(text: String) = screen.onAllNodesWithText(text).let { it[it.fetchSemanticsNodes().size - 1] }
        ui { phone.likes.theme("dark"); phone.opened(nb) }
        rest(1500)
        theme = "dark-"
        ui { phone.go(Place.Links) }
        until { phone.desk.links != null }
        rest(600)
        snap("links-none")
        screen.onNodeWithText("GitHub").performClick()
        rest(1200)
        field(0).performTextInput(UUID.randomUUID().toString())
        field(1).performTextInput(at)
        rest()
        last(tr("connect-done")).performClick()
        until { has(tr("connect-err-key")) }
        rest(400)
        snap("links-key")
        field(0).performTextReplacement(token)
        rest()
        last(tr("connect-done")).performClick()
        until { phone.desk.links?.conns?.size == 1 }
        rest(1500)
        // The board.
        ui { phone.go(Place.Kanban(page, "board", true)) }
        rest(1500)
        screen.onNodeWithContentDescription(tr("mobile-kanban-look")).performClick()
        rest(1200)
        screen.onNodeWithText(tr("connect-menu")).performClick()
        until { has(tr("connect-panel-choose")) }
        rest(800)
        last(tr("connect-panel-choose")).performClick()
        rest(1200)
        last("folio/app").performClick()
        val bring = trOf("connect-panel-bring-n", mapOf("n" to "3"))
        until { has(bring) }
        rest(1000)
        snap("links-bring")
        last(bring).performClick()
        until { has("Cambiar el icono de la barra") && phone.desk.pills["board"]?.running == false }
        rest(1200)
        // Changed here and there.
        val card = runBlocking { withContext(app.calls) { nb.kanban(page, "board", LocalDate.now().toString()) } }.lanes.flatMap { it.cards }.first { "acentos" in it.title }
        put(212, org.json.JSONObject("""{"title":"Buscar sin mirar los acentos"}"""))
        ui { phone.change { taskAct(page, card.block, TaskAct.Title("Acentos en la búsqueda")) } }
        rest(800)
        ui { phone.desk.sync(page, "board") }
        until { has(tr("connect-clash")) }
        rest(1200)
        snap("links-board")
        screen.onNodeWithText(tr("connect-clash-keep-here")).performClick()
        until { !has(tr("connect-clash")) }
        ui { phone.desk.sync(page, "board") }
        until { issues[212]!!.getString("title") == "Acentos en la búsqueda" }
        // A channel.
        ui { phone.goBack(); phone.go(Place.Links) }
        until { phone.desk.links != null }
        rest(800)
        screen.onNodeWithText("Slack").performScrollTo().performClick()
        rest(1200)
        field(0).performTextInput("$at/canal")
        rest()
        last(tr("connect-done")).performClick()
        until { phone.place is Place.LinkChan && told.size == 1 }
        rest(1500)
        screen.onNodeWithText(tr("connect-chan-test")).performClick()
        until { has(tr("connect-chan-sent")) && told.size == 2 }
        rest(500)
        snap("links-channel")
        ui { phone.goBack() }
        rest(1000)
        snap("links-some")
        screen.onAllNodesWithText("Slack")[0].performClick()
        rest(1000)
        screen.onNodeWithText(tr("connect-remove")).performScrollTo().performClick()
        rest(1200)
        last(tr("connect-remove")).performClick()
        until { phone.desk.links?.chans?.isEmpty() == true }
        assertEquals(Place.Links, phone.place)
        srv.stop(0)
    }

    /** Several keys, how much context, and tools of other apps, from a small server of the test. */
    @Test
    fun quillApps() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val srv = com.sun.net.httpserver.HttpServer.create(java.net.InetSocketAddress("127.0.0.1", 0), 0)
        srv.createContext("/mcp") { x ->
            val m = org.json.JSONObject(x.requestBody.readBytes().decodeToString().ifEmpty { "{}" })
            fun tool(n: String, t: String, about: String, hints: String) = """{"name":"$n","title":"$t","description":"$about","inputSchema":{"type":"object"},"annotations":{$hints}}"""
            val r = when (m.optString("method")) {
                "initialize" -> """{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"prueba","version":"1"}}"""
                "tools/list" -> """{"tools":[${tool("buscar", "Buscar incidencias", "Busca por texto o proyecto", "\"readOnlyHint\":true")},${tool("crear", "Crear incidencia", "Crea una incidencia nueva", "\"readOnlyHint\":false")},${tool("borrar", "Borrar incidencia", "La quita del proyecto", "\"destructiveHint\":true")}]}"""
                "tools/call" -> """{"content":[{"type":"text","text":"FOL-12: pintar la valla"}]}"""
                else -> null
            }
            val said = when { !m.has("id") -> ""; r != null -> """{"jsonrpc":"2.0","id":${m.get("id").let { if (it is String) "\"$it\"" else it }},"result":$r}"""; else -> """{"jsonrpc":"2.0","id":${m.get("id").let { if (it is String) "\"$it\"" else it }},"error":{"code":-32601,"message":"no"}}""" }.toByteArray()
            x.responseHeaders.add("Content-Type", "application/json")
            x.sendResponseHeaders(if (said.isEmpty()) 202 else 200, if (said.isEmpty()) -1 else said.size.toLong())
            if (said.isNotEmpty()) x.responseBody.write(said)
            x.close()
        }
        srv.start()
        fun <T> core(f: Folio.() -> T): T = runBlocking { withContext(app.calls) { app.folio.f() } }
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { n -> n to fill(n).first } } }
        // (there is no Keystore here: written as it would be)
        fun conn(id: String, name: String) = """"$id":{"id":"$id","provider":"mistral","name":"$name","region":"eu","url":"","models":[]}"""
        java.io.File(app.filesDir, "quill.json").writeText("""{"provider":"mistral","connections":{${conn("a", "Casa")},${conn("b", "Trabajo")}},"picks":{"mistral":"b"},"models":{"a":"mistral-large","b":"mistral-small"}}""")
        val q = phone.quill
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            screen.runOnUiThread { phone.likes.theme(t); phone.opened(nb); phone.go(Place.Page(page)); q.look(); phone.go(Place.Quill) }
            rest(1500)
            screen.onNodeWithText(tr("quillset-conn-add")).performScrollTo()
            snap("quill-conns")
            screen.runOnUiThread { phone.go(Place.QuillApps) }
            rest(1200)
            if (t == "dark") {
                screen.onNodeWithText(tr("quillset-extset-add-server")).performClick()
                rest(1200)
                screen.onAllNodes(androidx.compose.ui.test.hasSetTextAction())[0].performTextInput("http://127.0.0.1:${srv.address.port}/mcp")
                screen.onAllNodes(androidx.compose.ui.test.hasSetTextAction())[1].performTextInput("Tablero")
                rest(600)
                snap("quill-app-new")
                screen.onNodeWithText(tr("quillset-extset-add-test")).performClick()
                repeat(60) { if (nb.quillApps().firstOrNull()?.tools?.size != 3) rest(200) }
                rest(1500)
                assertTrue(nb.quillApps().first().let { it.on && it.tools.size == 3 })
            } else { screen.onNodeWithText("Tablero").performClick(); rest(1500) }
            snap("quill-app")
            screen.runOnUiThread { phone.goBack() }
            rest(1200)
            snap("quill-apps")
            core { quillUse("fake", null, "fake-tool:Tablero__crear:{\"titulo\":\"Pintar la valla\",\"proyecto\":\"FOL\"}", null) }
            screen.runOnUiThread { q.look(); q.fresh(false); q.show(); q.ask("Apunta en el tablero que hay que pintar la valla") }
            repeat(60) { if (q.talk.turns.lastOrNull()?.card == null) rest(200) }
            assertNotNull(q.talk.turns.last().card)
            rest(900)
            snap("quill-app-card")
            screen.onAllNodesWithText(tr("quillset-perm-once")).onLast().performClick()
            repeat(60) { if (q.talk.busy) rest(200) }
            rest(900)
            screen.runOnUiThread { q.hide(); phone.goBack(); phone.goBack() }
            rest(900)
        }
        srv.stop(0)
    }

    /** Quill inside a page: what is asked, what it proposes and what is written. */
    @Test
    fun quillPen() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { it to fill(it).first } } }
        fun until(what: String, f: () -> Boolean) { repeat(80) { if (f()) return; rest(200) }; throw AssertionError(what) }
        val q = phone.quill
        runBlocking { withContext(app.calls) { app.folio.quillUse("fake", null, "fake", null) } }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            screen.runOnUiThread { phone.likes.theme(t); phone.opened(nb); phone.go(Place.Page(page)) }
            until("the page") { phone.page?.lines?.isNotEmpty() == true }
            rest(1200)
            val l = phone.page!!.lines.first { it.row.kind == "paragraph" && it.text.length > 20 }
            val was = l.text
            screen.runOnUiThread { q.pen(phone.page!!, listOf(l.id)) }
            rest(1500)
            snap("pen-ask")
            screen.onNodeWithText(tr("quillui-inline-translate")).performClick()
            rest(1200)
            snap("pen-languages")
            screen.onNodeWithText("Inglés").performClick()
            until("it proposes") { q.pen?.now?.state == WriterState.DONE }
            snap("pen-proposal")
            screen.onNodeWithText(tr("quillui-inline-adjust")).performClick()
            rest(1200)
            snap("pen-adjust")
            screen.onNodeWithText(tr("quillui-inline-replace")).performClick()
            until("it is written") { q.pen == null && phone.page!!.lines.first { it.id == l.id }.text == "[EN] $was" }
            screen.runOnUiThread { phone.page!!.undo(false) }
            until("it is undone") { phone.page!!.lines.first { it.id == l.id }.text == was }
            screen.runOnUiThread { q.pen(phone.page!!, listOf(l.id), blank = true) }
            until("ideas") { q.pen?.ideas?.isNotEmpty() == true }
            rest(1200)
            snap("pen-write")
            screen.runOnUiThread { q.penAway(); q.allow { q.ask("¿Qué planto?") } }
            until("it answers") { q.talk.turns.isNotEmpty() && !q.talk.busy }
            screen.runOnUiThread { phone.go(Place.QuillTasks) }
            rest(1200)
            snap("tasks-quill")
            screen.onNodeWithText(tr("quillset-task-editor")).performClick()
            rest(1200)
            snap("tasks-quill-pick")
            screen.onNodeWithText(tr("quillset-tasks-dont-use")).performClick()
            rest(1200)
            screen.runOnUiThread { phone.go(Place.QuillUsage) }
            rest(1200)
            snap("usage-quill")
            runBlocking { withContext(app.calls) { app.folio.setQuillTask("editor", TaskPick.Same) } }
        }
    }

    /** The memory with a model that is not in the phone: nothing is sent until the person says yes, for this notebook. */
    @Test
    fun quillLearns() {
        Keys.begin()
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        fun learns() = runBlocking { withContext(app.calls) { nb.quillLearns() } }
        screen.runOnUiThread { phone.likes.theme("dark"); phone.opened(nb); phone.go(Place.QuillTasks) }
        rest(1500)
        screen.onNodeWithText(tr("quillset-task-memory")).performClick()
        rest(1200)
        screen.onNodeWithText(tr("quillui-memory-learns-needs-far")).assertExists()
        snap("learn-nobody")
        screen.runOnUiThread { phone.goBack() }
        runBlocking { withContext(app.calls) { app.folio.quillUse("mistral", null, "mistral-small-latest", java.util.UUID.randomUUID().toString()) } }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            screen.runOnUiThread { phone.likes.theme(t); phone.opened(nb); phone.go(Place.QuillMemory) }
            rest(1500)
            screen.onNodeWithText(tr("mobile-quill-learns-none"), substring = true).assertExists()
            snap("learn-none")
            screen.onNodeWithText(tr("quillset-tasks-section")).performClick()
            rest(1200)
            screen.onNodeWithText(tr("quillset-task-memory")).performClick()
            rest(1200)
            snap("learn-pick")
            screen.onAllNodesWithText("mistral-small-latest", substring = true).onLast().performClick()
            rest(1500)
            assertTrue("not chosen until it is said yes", learns().by == null)
            snap("learn-sends")
            screen.onNodeWithText(tr("quillset-consent-then-learn")).performClick()
            rest(1500)
            learns().let { assertTrue("$it", it.by?.provider == "mistral" && it.chats && it.pages && it.meetings) }
            screen.runOnUiThread { phone.goBack() }
            rest(1500)
            screen.onNodeWithText(tr("quillui-memory-f-page")).performClick()
            rest(900)
            assertTrue("switching off asks nothing", learns().let { it.chats && !it.pages })
            snap("learn-on")
            screen.onNodeWithText(tr("quillui-memory-f-page")).performClick()
            rest(1200)
            assertFalse("switching on asks again", learns().pages)
            snap("learn-again")
            screen.onNodeWithText(tr("quillset-consent-then-learn")).performClick()
            rest(1200)
            assertTrue(learns().pages)
            screen.runOnUiThread { phone.goBack() }
            rest(900)
            runBlocking { withContext(app.calls) { nb.setQuillLearns(false, false, false); app.folio.setQuillTask("memory", TaskPick.Same); nb.setQuillLearns(true, true, true) } }
        }
    }

    /** Quill, with the provider of the tests: a question, a change it asks for, its settings. */
    /** Sharing, as if there were an account: what the server says is put by hand. */
    @Test
    fun crews() {
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun mate(n: String, d: app.folio.core.Duty, me: Boolean = false) = app.folio.core.Mate(n, n, "${n.lowercase()}@example.com", d, me, "3f9a12c07be45d81")
        val crew = app.folio.core.Crew("1", "Cometa", "rocket", true,
            listOf(mate("Ana", app.folio.core.Duty.ADMIN, true), mate("Leo", app.folio.core.Duty.EDITOR), mate("Eva", app.folio.core.Duty.READER)),
            listOf(app.folio.core.CrewSent("2", "nora@example.com", app.folio.core.Duty.EDITOR, "x", false)),
            listOf(app.folio.core.CrewBook("3", "Estudio Cometa", false, false, app.folio.core.Enter.CHOSEN, listOf(app.folio.core.CrewOwn("Ana", true), app.folio.core.CrewOwn("Eva", false)), false, 640_000_000uL), app.folio.core.CrewBook("4", "Clientes", true, false, app.folio.core.Enter.EVERYBODY, emptyList(), true, 0uL)),
            6_300_000_000uL, 20_000_000_000uL, 10_000_000_000uL, 2u, 5u, true)
        val invited = app.folio.core.CrewInvited("9", "Taller", "leaf", "Leo", "leo@example.com", app.folio.core.Duty.EDITOR, 4u, 2u, false)
        fun away() { screen.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss), true).onLast().performSemanticsAction(SemanticsActions.Dismiss); rest(1200) }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.go(Place.Crews) }
            ui { phone.crews.failed = null; phone.crews.all = listOf(crew); phone.crews.invitations = listOf(invited) }
            snap("crews")
            screen.onAllNodesWithText("Leo").onLast().performClick(); rest(1200)
            snap("crews-one")
            away()
            screen.onNodeWithText("Estudio Cometa").performScrollTo().performClick(); rest(1200)
            snap("crews-book")
            away()
            ui { phone.crews.shown(listOf(app.folio.core.CrewCould("7", "Recetas", false)), "1", (1..7).map { app.folio.core.CrewEvent(1_766_000_000_000L - it * 90_000_000L, "Leo pasó «Clientes» al equipo", "Leo") }) }
            screen.onNodeWithText(tr("cloud-team-bring")).performScrollTo()
            snap("crews-more")
            screen.onNodeWithText(tr("cloud-team-bring")).performClick(); rest(1200)
            screen.onNodeWithText("Recetas").performClick(); rest(1200)
            snap("crews-bring")
            ui { phone.crews.proof = {} }
            snap("crews-proof")
            away()
            screen.onNodeWithText(tr("cloud-team-create")).performScrollTo().performClick(); rest(1200)
            snap("crews-new")
            away()
            ui { phone.crews.answer(invited) }
            snap("crews-invited")
            ui { phone.crews.answering = null; phone.goBack() }
        }
    }

    /** The account in the cloud, as if the server had said it. */
    @Test
    fun cloud() {
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val ms = 1_766_000_000_000L
        fun device(n: String, me: Boolean = false) = app.folio.core.CloudDevice(n, n, ms, me)
        val home = app.folio.core.CloudHome("ana@example.com", "Ana", "2,1 GB", "10 GB", .21f, ms, listOf(device("Pixel 9", true), device("PC de casa"), device("Galaxy Tab")))
        val takes = listOf(
            app.folio.core.CloudTakes("1", "Casa", "1,6 GB", .76f, "12 MB", "640 MB", "82 MB", "910 MB", "24 MB", "41 MB", true),
            app.folio.core.CloudTakes("2", "Trabajo", "500 MB", .24f, "8 MB", "492 MB", null, null, null, null, false),
        )
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        fun tap(t: String) { screen.onAllNodesWithText(t).onLast().performScrollTo().performClick(); rest(1200) }
        fun away() { screen.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss), true).onLast().performSemanticsAction(SemanticsActions.Dismiss); rest(1200) }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.cloudHome = home; phone.cloudTakes = takes; phone.go(Place.Cloud) }
            snap("cloud")
            tap("Casa"); snap("cloud-space"); screen.onNodeWithText(tr("cloud-space-empty")).performClick(); rest(1200); snap("cloud-history"); away()
            tap("PC de casa"); snap("cloud-device"); away()
            tap(tr("cloud-set-password")); snap("cloud-password"); away()
            tap(tr("cloud-set-recovery-key")); snap("cloud-key"); away()
            tap(tr("cloud-yours-export-title")); snap("cloud-take"); away()
            ui { phone.guest = app.folio.core.CloudGuest("1", "Portátil") }
            snap("cloud-guest")
            ui { phone.guest = null; phone.goBack() }
        }
    }

    /** Publishing a page, as if the server had said it. */
    @Test
    fun renew() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        ui { phone.opened(nb) }
        val new = NewVersion("0.1.0-nightly.202612260400", "## Cambios desde la Nightly anterior\n- Android: avisa de que hay una versión nueva (e47b742)\n- Quill: crear imágenes en el chat (b60c83a)", 41_300_000uL)
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.renew.offer = null; phone.home() }
            screen.onAllNodesWithText(tr("mobile-update-new")).assertCountEquals(0)
            ui { phone.renew.offer = new }
            snap("renew-home")
            screen.onNodeWithText(tr("mobile-update-new")).performClick(); rest(1200)
            screen.onAllNodesWithText("(e47b742)", substring = true).assertCountEquals(0)
            snap("renew")
            ui { phone.renew.fetching = true; phone.renew.part = .4f }
            snap("renew-part")
            ui { phone.renew.fetching = false; phone.renew.failed = tr("mobile-update-other-key") }
            snap("renew-key")
            ui { phone.renew.failed = null; phone.renew.open = false; phone.go(Place.Settings) }
            screen.onNodeWithText(tr("mobile-update-new")).performScrollTo()
            snap("renew-settings")
            // This one is made by hand: it says that it does not look.
            ui { phone.renew.offer = null }
            screen.onNodeWithText(tr("mobile-update-look")).performScrollTo().performClick(); rest(1500)
            snap("renew-looked")
            ui { phone.goBack() }
        }
    }

    @Test
    fun publish() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { it to fill(it).first } } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        ui { phone.opened(nb) }
        val want = PageWant(true, "huerto-de-casa", false, true, true, "Ana", true)
        val one = PageOut("1", page, "Huerto de casa", true, want, "https://paginas.example.org/huerto-de-casa", System.currentTimeMillis() - 7_200_000, 90_000uL, false, null)
        val other = one.copy(id = "2", page = "x", title = "Recetas", want = want.copy(open = false), link = "https://paginas.example.org/x#y")
        val none = PagesOut(true, true, "https://paginas.example.org/", emptyList())
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.go(Place.Page(page)) }
            ui { phone.pages.show(page, "Huerto de casa") }
            ui { phone.pages.failed = null; phone.pages.all = none }
            snap("publish")
            screen.onAllNodesWithText(tr("cloud-pub-anyone")).onLast().performClick(); rest(1000)
            snap("publish-open")
            ui { phone.pages.all = none.copy(pages = listOf(one, other)) }
            snap("publish-there")
            ui { phone.pages.close(); phone.go(Place.Published) }
            ui { phone.pages.failed = null; phone.pages.all = none.copy(pages = listOf(one, other)) }
            snap("publish-all")
            ui { phone.pages.found(PageSeen("Ruta por Asturias", null, 3u, "Leo", true)) }
            snap("publish-copy")
            ui { phone.pages.seen = null; phone.goBack() }
        }
    }

    /** A page from a template, one kept as a template, and a copy of a page. */
    /** What the desktop had and the phone did not: a toggle shut, a page locked, a synced block, a link to a block, and a task with everything. */
    @Test
    fun levelled() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa") } }
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun id() = UUID.randomUUID().toString()
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        val (one, two) = with { nb.createPage(null, "Obra del salón") to nb.createPage(null, "Otra página") }
        val (shut, inside, last) = Triple(id(), id(), id())
        with {
            nb.add(one, null, "toggle", "Presupuestos", null, shut)
            nb.add(one, shut, "paragraph", "Pintura: 420 €", null, inside)
            nb.indent(one, inside, 1)
            nb.add(one, inside, "paragraph", "Lo que <u>no se puede olvidar</u>", null, last)
            nb.deleteBlock(one, nb.page(one).rows.first().id)
            nb.syncBlock(one, last, two, id())
        }
        ui { phone.opened(nb); phone.goTo(nb.id(), one) }
        assertEquals(listOf(shut, inside, last), phone.page!!.seen.map { it.id })
        assertEquals(2u, phone.page!!.lines.last().row.twins)
        press("mobile-fold")
        rest(900)
        assertEquals(listOf(shut, last), phone.page!!.seen.map { it.id })
        snap("nivel-1-plegado")
        // What is shut goes with what it has inside.
        ui { phone.page!!.run { was = lines.map { it.id }; lines.add(lines.removeAt(0)); placed(lines.last()) } }
        assertEquals(listOf(last, shut, inside), with { nb.page(one).rows.map { it.id } })
        assertEquals(listOf(0u, 0u, 1u), with { nb.page(one).rows.map { it.depth } })
        // A link opens it.
        ui { phone.go(Place.Page(two)) }
        ui { phone.follow(with { nb.outside(one, inside) }) }
        assertEquals(one, phone.page!!.id)
        assertEquals(null, phone.seek)
        ui { phone.page!!.set { lockPage(one, true) } }
        assertTrue(phone.page!!.locked && !phone.page!!.writable)
        snap("nivel-2-bloqueada")
        ui { phone.page!!.set { lockPage(one, false) } }

        // Somebody changed the same thing somewhere else.
        val value = Clash(1, one, "Obra del salón", last, "Fecha de «Pintar»", "«Fecha» se cambió en dos sitios a la vez.", listOf(ClashChoice("Aquí", "mar 23 dic"), ClashChoice("Portátil", "sáb 27 dic")))
        ui { phone.pretend(listOf(value, Clash(2, one, "Obra del salón", null, "Página borrada en Portátil", "Esta página se borró en Portátil.", emptyList()))) }
        snap("nivel-3-conflictos")
        ui { phone.pretend(emptyList()) }

        with { nb.catchTask("Pintar mañana", "${LocalDate.now()}", null) }
        val t = with { nb.tasks(false, "${LocalDate.now()}") }.first()
        with {
            for (a in listOf(TaskAct.AddStep("Lijar"), TaskAct.AddStep("Dar la imprimación"), TaskAct.StepDue(1u, "Dar la imprimación", "${LocalDate.now().plusDays(2)}"), TaskAct.StepPriority(1u, "Dar la imprimación", "highest"), TaskAct.Remind(true), TaskAct.Repeat("FREQ=WEEKLY"), TaskAct.Start("${LocalDate.now()}"), TaskAct.Estimate("1h30"), TaskAct.Points("3"))) nb.taskAct(t.page, t.block, a)
        }
        ui { phone.look(); phone.home(); phone.section = 1 }
        // It is for tomorrow: it is not among those of today.
        screen.onAllNodesWithText("Todas").onFirst().performClick()
        rest(900)
        screen.onAllNodesWithText("Pintar", substring = true).onFirst().performClick()
        rest(1500)
        snap("nivel-4-tarea")
        screen.onAllNodesWithText("Dar la imprimación").onFirst().performScrollTo().performClick()
        rest(1200)
        snap("nivel-5-paso")
        screen.onAllNodesWithText(tr("views-kanban-sheet-start")).onLast().performScrollTo()
        rest(900)
        snap("nivel-6-mas")
    }

    /** The day to day of a notebook: its tree, the properties of a page, and how a block is painted. */
    @Test
    fun everyday() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        fun tap(t: String) { screen.onAllNodesWithText(t).onLast().performClick(); rest(1200) }
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with {
            val p = fill(nb).first
            for (k in listOf("date", "status", "checkbox")) nb.propAct(p, PropAct.Add(k))
            val props = nb.page(p).props
            nb.propAct(p, PropAct.Day(props[1].id, "${LocalDate.now().plusDays(9)}"))
            nb.propAct(p, PropAct.Choose(props[2].id, props[2].options[1]))
            nb.describe(p, "Lo que se planta y cuándo")
            val rows = nb.page(p).rows
            nb.blockLook(p, rows[1].id, "tertiary", null, 1.15f)
            nb.blockLook(p, rows[3].id, null, "primary", 1f)
            nb.createFolder(null, "Recetas").let { f -> nb.movePageTo(nb.createPage(null, "Gazpacho"), f) }
            p
        }
        ui { phone.opened(nb); phone.goTo(nb.id(), page) }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.treeOpen = false }
            snap("dia-1-pagina")
            ui { phone.page!!.asking = "" }
            snap("dia-2-propiedades")
            tap("Selección múltiple")
            snap("dia-3-una")
            ui { phone.page!!.asking = null }
            ui { phone.treeOpen = true }
            snap("dia-4-arbol")
            screen.onAllNodesWithText("Recetas").onLast().performTouchInput { longClick() }
            rest(1200)
            snap("dia-5-carpeta")
            tap(tr("mobile-delete-page"))
            snap("dia-6-quitar")
            tap(tr("shell-chrome-delete-only-the-folder-its-contents-move"))
            assertEquals(false, phone.tree.any { it.title == "Recetas" })
            assertEquals(null, phone.tree.first { it.title == "Gazpacho" }.parent)
            if (t == "dark") with { nb.createFolder(null, "Recetas").let { f -> nb.movePageTo(nb.tree().first { it.title == "Gazpacho" }.id, f) } }
            ui { phone.look() }
        }
        theme = ""
    }

    /** What is put in a page: from its sheet, with a `/` or an `@`, and how it looks. */
    @Test
    fun put() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        fun id() = UUID.randomUUID().toString()
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with {
            val garden = fill(nb).first
            val p = nb.createPage(garden, "Riego")
            fun last() = nb.page(p).rows.last().id
            nb.add(p, last(), "breadcrumb", "", null, id())
            nb.add(p, last(), "toc", "", null, id())
            nb.add(p, last(), "h1", "Por goteo", null, id())
            nb.add(p, last(), "paragraph", "El caudal es \\(Q = \\frac{V}{t}\\) en litros por hora.", null, id())
            nb.addWeb(p, last(), "bookmark", "https://es.wikipedia.org/wiki/Riego_por_goteo", id())
            nb.add(p, last(), "h2", "Lo del huerto", null, id())
            nb.addPageEmbed(p, last(), garden, id())
            p
        }
        ui { phone.opened(nb); phone.goTo(nb.id(), page) }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t) }
            snap("pon-1-pagina")
        }
        theme = ""
        ui { phone.page!!.tail() }
        fun write(t: String) = ui { phone.page!!.current!!.let { l -> l.put(t, t.length) } }
        write("/mar")
        snap("pon-2-barra")
        write("Mira @sem")
        snap("pon-3-mencion")
        // The first: the tree, out of sight, has one too.
        screen.onAllNodesWithText("Semillas").onFirst().performClick()
        rest(1200)
        assertEquals("Mira [@Semillas](folio://open/${phone.tree.first { it.title == "Semillas" }.id}) ", phone.page!!.current!!.text)
        // An empty paragraph turns into what is asked for.
        ui { phone.page!!.tail() }
        write("")
        write("/lista")
        screen.onAllNodesWithText(tr("shell-ext-block-numbered-label")).onLast().performClick()
        rest(1200)
        assertEquals("numbered" to "", phone.page!!.lines.last().let { it.row.kind to it.text })
        ui { phone.page!!.child() }
        assertEquals("Riego", phone.tree.first { it.id == phone.tree.first { p -> p.id == phone.page!!.id }.parent }.title)
    }

    @Test
    fun code() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with { fill(nb); nb.createPage(null, "Bomba de riego") }
        ui { phone.opened(nb); phone.goTo(nb.id(), page) }
        fun p() = phone.page!!
        ui { p().tail() }
        // Pasted: it takes the place of the empty paragraph.
        val md = "> Se abre de noche\n\n```python\n# El caudal, en litros\ndef riega(minutos=10):\n    caudal = 4.5\n    if minutos > 60:\n        return None\n    return \"Listo: \" + str(caudal * minutos)\n```\n\n| Zona | Día |\n| --- | --- |\n| Tomates | Lunes |"
        screen.onNode(androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.isFocused()).performTextReplacement(md)
        rest(1500)
        assertEquals(listOf("quote", "code", "table"), p().lines.map { it.row.kind })
        with { nb.setKind(page, p().lines[0].id, "callout"); nb.setBlockIcon(page, p().lines[0].id, "🌙"); nb.setIcon(page, "💧") }
        ui { p().focus = null; phone.goTo(nb.id(), page) }
        ui { p().within { setLanguage(page, p().lines[1].id, "python") } }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t) }
            snap("codigo-1-pagina")
        }
        theme = ""
        screen.onNodeWithText("Python").performClick()
        snap("codigo-2-lenguajes")
        screen.onNode(androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.hasContentDescription(tr("editor-blocks-menu-language"))).performTextReplacement("rust")
        rest(800)
        screen.onNodeWithText("Rust").performClick()
        rest(1200)
        assertEquals("rust", p().lines[1].row.language)
        // Its icon, among all of them.
        screen.onNodeWithText("💧").performClick()
        snap("codigo-3-iconos")
        screen.onNode(androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.hasContentDescription(tr("mobile-page-icon"))).performTextReplacement("cohete")
        rest(1200)
        snap("codigo-4-busca")
        screen.onNodeWithText("🚀").performClick()
        rest(1200)
        assertEquals("🚀", p().icon)
        assertEquals(listOf("🚀"), phone.likes.icons)
    }

    /** Backups, the password of the notebook, and what goes out of Folio and comes in. */
    @Test
    fun copies() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1500) }
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with { fill(nb).first }
        ui { phone.opened(nb) }
        ui { phone.go(Place.Copies) }
        val now = tr("data-backup-now-row")
        screen.onNodeWithText(now).performClick()
        rest(3000)
        assertEquals(1, with { nb.copies(CopyAt.HERE) }.size)
        phone.notice = null
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t) }
            snap("copias-1")
        }
        theme = ""
        screen.onAllNodesWithText(tr("mobile-task-today"), substring = true).onLast().performClick()
        rest(1200)
        snap("copias-2-una")
        screen.onNodeWithText(tr("data-backup-restore-as-new")).performClick()
        rest(2500)
        snap("copias-3-restaurar")
        screen.onNodeWithText(tr("data-backup-restore-short")).performClick()
        rest(2500)
        screen.onNodeWithText(tr("data-backup-open-now")).performClick()
        repeat(60) { if (phone.place != Place.Home) rest(500) }
        rest(1000)
        assertEquals(Place.Home, phone.place)
        assert(phone.notebook!!.id() != nb.id())

        // Its password: put, and asked for by what goes out.
        ui { phone.go(Place.Lockup) }
        screen.onNodeWithText(tr("shell-settings-encrypt")).performClick()
        rest(1200)
        snap("clave-1-poner")
        val secret = java.util.UUID.randomUUID().toString()
        fun type(label: String, text: String) { screen.onNode(androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.hasContentDescription(tr(label))).performTextReplacement(text); rest(600) }
        type("mobile-notebook-password", secret)
        type("mobile-password-again", secret)
        screen.onAllNodesWithText(tr("data-security-dlg-encrypt-title")).onLast().performClick()
        rest(6000)
        snap("clave-2-clave")
        screen.onNodeWithText(tr("mobile-key-saved")).performClick()
        rest(2000)
        assertEquals(true, phone.secret)
        ui { phone.go(Place.Lockup) }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t) }
            snap("clave-3")
        }
        theme = ""
        ui { phone.go(Place.Page(page)) }
        assertEquals("Huerto", phone.page!!.title?.take(6))
        ui { phone.go(Place.Settings) }
        screen.onNodeWithText(tr("data-impex-export-title")).performScrollTo()
        snap("ajustes-libreta")
        screen.onNodeWithText(tr("data-impex-export-title")).performClick()
        rest(1000)
        snap("exportar-1")
        type("data-impex-export-pw", secret)
        screen.onAllNodesWithText(tr("data-impex-export-title")).onLast().performClick()
        rest(3000)
        snap("exportar-2-hecho")
    }

    /** Files in their folders, and the tasks looked for and by page. */
    @Test
    fun drive() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1500) }
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with {
            fill(nb)
            val p = nb.createPage(null, "Papeles")
            nb.add(p, null, "drive", "", null, "d")
            for (n in listOf("Facturas", "Seguros")) nb.driveAct(p, "d", DriveAct.Folder(null, n))
            val bills = nb.drive(p, "d", null, "").folders[0].id
            nb.driveAct(p, "d", DriveAct.Paint(bills, "#81C784"))
            for ((to, n) in listOf(null to "presupuesto cocina.pdf", null to "notas de voz.m4a", bills to "luz enero.pdf", bills to "luz febrero.pdf")) {
                val f = java.io.File(app.cacheDir, n).apply { writeBytes(ByteArray(48_000)) }
                nb.driveAdd(p, "d", to, f.path)
            }
            p
        }
        ui { phone.opened(nb) }
        ui { phone.go(Place.Page(page)) }
        snap("archivos-1-pagina")
        ui { phone.go(Place.Drive(page, "d", true)) }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t) }
            snap("archivos-2")
        }
        theme = ""
        screen.onNodeWithText("Facturas").performClick()
        rest(1500)
        snap("archivos-3-carpeta")
        screen.onNodeWithText("luz enero.pdf").performTouchInput { longClick() }
        rest(1200)
        snap("archivos-4-opciones")
        screen.onNodeWithText(tr("mobile-delete")).performClick()
        rest(2000)
        assertEquals(1, with { nb.drive(page, "d", null, "") }.folders[0].files.toInt())
        screen.onNodeWithContentDescription(tr("mobile-undo")).performClick()
        rest(2000)
        assertEquals(2, with { nb.drive(page, "d", null, "") }.folders[0].files.toInt())
        ui { phone.go(Place.Home); phone.section = 1 }
        screen.onNodeWithContentDescription(tr("views-tasks-by-date")).performClick()
        rest(1200)
        snap("tareas-por-pagina")
        screen.onNodeWithContentDescription(tr("mobile-tasks-search")).performTextInput("zzz")
        rest(1200)
        screen.onNodeWithText(tr("views-tasks-no-match")).assertIsDisplayed()
    }

    @Test
    fun stencils() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { it to fill(it).first } } }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        ui { phone.opened(nb) }
        runBlocking { withContext(app.calls) { nb.saveTemplate(page, "Mi huerto") } }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.stencils = true }
            snap("stencils")
            // (the page of the turn before is behind, with the same name)
            screen.onAllNodesWithText("Mi huerto").onLast().performClick()
            rest(1500)
            assertEquals(false, phone.stencils)
            assertEquals("Mi huerto", phone.page?.title)
            assertEquals(true, phone.page!!.id != page && phone.page!!.lines.size > 5)
            snap("stencils-page")
        }
        theme = ""
        ui { phone.duplicatePage(page) }
        assertEquals("Huerto (copia)", phone.page?.title)
        snap("stencils-copy")
    }

    @Test
    fun people() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { it to fill(it).first } } }
        screen.runOnUiThread { phone.opened(nb) }
        rest(1500)
        val code = "3f9a12c07be45d81"
        fun who(n: String, part: Part, me: Boolean = false) = Person(n, n, "${n.lowercase()}@example.com", part, me, code)
        val mine = Shared(listOf(who("Ana", Part.OWNER, true), who("Leo", Part.EDITOR), who("Eva", Part.READER)), listOf(Pending("1", "nora@example.com", Part.EDITOR, "x", false), Pending("2", null, Part.READER, "x", false)), true, null, emptyList(), true)
        val invited = Invited("9", "Viaje a Lisboa", "Leo", "leo@example.com", Part.EDITOR, true, 3u, false, code)
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        fun tap(t: String) { screen.onAllNodesWithText(t).onLast().performClick(); rest(1200) }
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.people.invitations = listOf(invited); phone.people.faces = listOf(Face("Leo", 1u, page, null, 0u), Face("Eva", 2u, null, null, 0u)) }
            snap("people-home")
            // What is said of the page, and the chat.
            val now = System.currentTimeMillis()
            fun word(id: String, who: String, text: String, min: Int, color: UInt = 1u, edited: Boolean = false) = Spoken(id, who, color, text, now - min * 60_000L, edited)
            val talk = Talk(
                true,
                listOf(Remark(word("1", "Leo", "¿No era a las 9:35?", 20), "x", "El tren es a las 9:05.", listOf(word("2", "", "Lo han adelantado", 12, 0u, true)), false), Remark(word("3", "Eva", "Falta el presupuesto", 5, 2u), "", "", emptyList(), false), Remark(word("4", "Leo", "Hecho", 90), "", "", emptyList(), true)),
                listOf(word("5", "Leo", "He cambiado la hora del tren, mirad arriba", 9), word("6", "Leo", "Y llevo toallas", 8), word("7", "", "Visto. ¿Quién lleva las sábanas?", 3, 0u), word("8", "Eva", "Yo", 1, 2u)),
                1u, 0u, 0u, now, null,
            )
            ui { phone.go(Place.Page(page)) }
            ui { phone.talks.show(false); phone.talks.now = talk; phone.page!!.panel = true }
            screen.onNodeWithContentDescription(tr("cloud-talk-title")).performClick()
            rest(1200)
            snap("talk-comments")
            // (read: showing what is not makes Folio ask its notebook, where nobody said anything)
            ui { phone.talks.now = talk.copy(newChat = 0u) }
            tap(tr("cloud-talk-chat"))
            snap("talk-chat")
            ui { phone.page!!.panel = false }
            ui { phone.home() }
            ui { phone.people.show() }
            ui { phone.people.now = mine; phone.people.failed = null }
            snap("people-share")
            tap("Leo")
            snap("people-one")
            tap(trWith("cloud-share-check", "name", "Leo"))
            snap("people-check")
            tap(tr("mobile-back"))
            tap("Leo")
            tap(tr("cloud-share-remove"))
            snap("people-remove")
            ui { phone.people.close() }
            ui { phone.people.show() }
            ui { phone.people.now = mine.copy(owned = false, sent = emptyList(), people = mine.people.map { it.copy(me = it.name == "Eva") }); phone.people.failed = null }
            snap("people-guest")
            ui { phone.people.close(); phone.people.answer(invited) }
            snap("people-invited")
            ui { phone.people.answering = invited.copy(waiting = true) }
            snap("people-waiting")
            ui { phone.people.answering = null; phone.go(Place.Page(page)) }
            snap("people-page")
            ui { phone.home() }
        }
    }

    /** Taking notebooks away, and the passkeys: the cloud is put by hand. */
    @Test
    fun notebooks() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking {
            withContext(app.calls) {
                // Let go of first: Windows does not move the folder of an open file.
                app.folio.createNotebook("Vieja").use { it.id() }.let { app.folio.removeNotebook(it) }
                app.folio.createNotebook("Casa").also { fill(it) }
            }
        }
        screen.runOnUiThread { phone.opened(nb) }
        rest(1500)
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest(1200) }
        fun more(name: String) { screen.onNodeWithContentDescription(trWith("mobile-nb-more", "name", name)).performClick(); rest(1200) }
        fun tap(t: String) { screen.onAllNodesWithText(t).onLast().performClick(); rest(1200) }
        val away = NotebookRow("2", "Trabajo", false, true, null, true, false)
        val guest = NotebookRow("3", "Viaje a Lisboa", false, false, null, true, true)
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            fun list() {
                ui { phone.home() }
                ui { phone.go(Place.Notebooks) }
                ui { phone.email = "ana@example.com"; phone.notebooks = phone.notebooks.filter { it.here }.map { it.copy(synced = true) } + away + guest }
            }
            ui { phone.likes.theme(t) }
            list()
            snap("notebooks-list")
            more("Casa")
            snap("notebooks-menu")
            tap(tr("mobile-nb-off"))
            snap("notebooks-off")
            tap(tr("mobile-cancel"))
            tap(tr("mobile-nb-cloud"))
            snap("notebooks-cloud")
            list()
            more("Viaje a Lisboa")
            snap("notebooks-guest")
            list()
            tap(trOf("mobile-nb-trash", mapOf("count" to "1")))
            snap("notebooks-trash")
            ui { phone.passkeys = true; phone.go(Place.Settings) }
            tap(tr("mobile-passkeys"))
            snap("notebooks-passkeys")
            ui { phone.email = null; phone.home() }
        }
        // For real: the open one goes to the trash too.
        // Not on Windows, which does not move the folder of an open notebook. A phone does, and so does the CI.
        if (System.getProperty("os.name").startsWith("Windows")) return
        ui { phone.go(Place.Notebooks) }
        more("Casa")
        tap(tr("mobile-nb-delete"))
        tap(tr("mobile-nb-delete"))
        rest(1500)
        assertEquals(null to 0, phone.notebook to phone.notebooks.size)
        snap("notebooks-none")
    }

    @Test
    fun quill() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { it to fill(it).first } } }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)) }
        rest(1500)
        press("mobile-quill")
        rest(1200)
        screen.runOnUiThread { phone.quill.gemini.state = Within.Here }
        snap("quill-pick")
        fun model(m: String) { runBlocking { withContext(app.calls) { app.folio.quillUse("fake", null, m, null) } }; screen.runOnUiThread { phone.quill.look() }; rest(900) }
        fun until(what: String, f: () -> Boolean) { repeat(80) { if (f()) return; rest(200) }; throw AssertionError(what) }
        model("fake")
        snap("quill-empty")
        screen.onNodeWithContentDescription(tr("mobile-quill-hint")).performTextInput("¿Dónde van las tomateras?")
        press("mobile-quill-send")
        until("it answers") { phone.quill.talk.run { turns.isNotEmpty() && !busy } }
        assertEquals("${phone.quill.talk.turns}", true, phone.quill.talk.turns[0].cites.isNotEmpty())
        assertEquals("", phone.quill.draft)
        snap("quill-answer")
        model("fake-tool:rename_page:{\"page\":\"$page\",\"title\":\"El huerto de casa\"}")
        screen.runOnUiThread { phone.quill.ask("Ponle otro nombre a esta página") }
        until("it asks") { phone.quill.talk.turns.lastOrNull()?.card != null }
        snap("quill-ask")
        screen.onNodeWithText(tr("quillset-perm-once")).performClick()
        until("it ends") { !phone.quill.talk.busy }
        until("the page has its new name") { phone.page?.title == "El huerto de casa" }
        snap("quill-done")
        screen.onAllNodesWithText(tr("mobile-undo")).onLast().performClick()
        until("the page has its name") { phone.page?.title == "Huerto" }
        // Of a cloud, it is asked before anything goes. (No key: these tests have no Keystore.)
        runBlocking { withContext(app.calls) { app.folio.quillUse("mistral", null, "mistral-small-latest", null) } }
        screen.runOnUiThread { phone.quill.look(); phone.quill.ask("¿Qué hay antes de abril?") }
        until("it waits") { phone.quill.waiting != null && phone.quill.now?.provider == "mistral" }
        snap("quill-consent")
        // Quill Cloud, as an account that has it gives it.
        val cloud = QuillCloud(listOf(QuillChoice("fast", "Rápida", "Para el día a día"), QuillChoice("deep", "Capaz", "Para lo difícil. Gasta más")), "fast", "Quedan 1.412 gotas de tinta", "El 1 de enero de 2027 tendrás 500 más.", true, true)
        val who = listOf(QuillWho("Mistral AI", "Unión Europea · no guarda nada"), QuillWho("OpenAI", "Unión Europea · no guarda nada"))
        fun lit() = screen.runOnUiThread { phone.quill.cloud = cloud; phone.quill.now = QuillNow("quill-cloud", "Quill Cloud", "Quill Cloud", "Rápida", false, true, who) }
        lit(); rest(900)
        snap("quill-cloud-consent")
        screen.runOnUiThread { phone.quill.waiting = null }
        // A picture: what it takes is said, and nothing goes before a yes.
        val painter = QuillPainter("Quill Cloud", "46 gotas · quedan 1.412", "Si la paras, gasta igual sus 46 gotas.", true, who.takeLast(1))
        fun paint() { screen.runOnUiThread { phone.quill.painter = painter }; rest(900) }
        paint()
        press("mobile-quill-plus")
        rest(1200)
        snap("quill-plus")
        screen.onNodeWithText(tr("quillui-draw-menu")).performClick()
        rest(1200)
        screen.onNodeWithContentDescription(tr("quillui-draw-what")).performTextInput("Un huerto en un tejado, con acuarela")
        snap("quill-draw-what")
        press("mobile-quill-send")
        until("the picture is offered") { phone.quill.talk.turns.lastOrNull()?.draws?.singleOrNull()?.look == DrawLook.ASKING }
        paint()
        snap("quill-draw-ask")
        screen.runOnUiThread { phone.quill.asked = Asked(painter.name, painter.who, tr("quillset-cloud-sent-picture")) {} }
        rest(900)
        snap("quill-draw-consent")
        val turn = phone.quill.talk.turns.last()
        fun look(l: DrawLook, why: String? = null) {
            screen.runOnUiThread { phone.quill.asked = null; phone.quill.painter = painter; phone.quill.talk.turns.run { this[lastIndex] = turn.copy(draws = turn.draws.map { it.copy(look = l, by = "OpenAI (UE) · 46 gotas", why = why) }) } }
            rest(1200)
        }
        look(DrawLook.DRAWING); snap("quill-draw-doing")
        look(DrawLook.DONE); paint(); snap("quill-draw-done")
        look(DrawLook.FAILED, "Quill Cloud está muy ocupado. Prueba dentro de un rato."); snap("quill-draw-failed")
        press("mobile-quill-chats")
        snap("quill-chats")
        screen.runOnUiThread { phone.quill.hide(); phone.go(Place.Quill) }
        rest(1200)
        snap("quill-settings")
        lit(); rest(900)
        snap("quill-cloud-settings")
        screen.onNodeWithText("OpenAI").performClick()
        rest(900)
        snap("quill-key")
    }

    /** What moves by itself does not in a test: it is moved by hand, so many seconds of it. */
    private fun live(life: Life, mode: Mode, seconds: Float = 1.4f, mic: Float = .7f) = screen.runOnUiThread { repeat((seconds * 60).toInt()) { life.step(1 / 60f, mode, mic) } }

    /** All that Quill does and takes out, to put beside «Lo que saca» of the mockup. */
    @Test
    fun rig() {
        val app = screen.activity.application as FolioPhone
        rest(1500)
        val rigs = Prop.entries.map { p -> Rig().also { it.take(p) } to p.name } + Pose.entries.map { p -> Rig().also { it.to(p) } to p.name }
        fun move(s: Float) = screen.runOnUiThread { for ((r, _) in rigs) repeat((s * 60).toInt()) { r.step(1 / 60f, .5f) } }
        for ((t, name) in listOf("dark" to "", "light" to "light-")) {
            app.likes.theme(t)
            screen.runOnUiThread {
                screen.activity.setContent { FolioTheme(app.likes) {
                    val hues = Hues.of(app.likes.accent, colors.accent)
                    androidx.compose.foundation.lazy.grid.LazyVerticalGrid(androidx.compose.foundation.lazy.grid.GridCells.Fixed(5), androidx.compose.ui.Modifier.fillMaxSize().background(colors.content).padding(8.dp, 50.dp)) {
                        items(rigs.size) { i -> androidx.compose.foundation.layout.Column(androidx.compose.ui.Modifier.padding(4.dp, 14.dp), horizontalAlignment = androidx.compose.ui.Alignment.CenterHorizontally) {
                            Drawn(rigs[i].first, hues, androidx.compose.ui.Modifier.size(62.dp))
                            androidx.compose.material3.Text(rigs[i].second, style = androidx.compose.material3.MaterialTheme.typography.labelSmall)
                        } }
                    }
                } }
            }
            move(if (name.isEmpty()) 1.7f else .35f)
            snap("${name}rig")
        }
        screen.runOnUiThread { for ((r, _) in rigs) r.settle() }
        snap("still-rig")
        app.likes.theme("system")
        // Sixty times a second: nothing is made meanwhile.
        val of = java.lang.management.ManagementFactory.getThreadMXBean() as com.sun.management.ThreadMXBean
        val (r, _) = rigs[Prop.entries.indexOf(Prop.Alarm)]
        fun steps() = repeat(600) { r.step(1 / 60f, .5f) }
        repeat(20) { steps() }
        val id = Thread.currentThread().id
        val before = of.getThreadAllocatedBytes(id)
        steps()
        val made = (of.getThreadAllocatedBytes(id) - before) / 600
        assertTrue("$made bytes at each step", made < 200)
    }

    /** The assistant: what it does with the phone, with the notebook and with a question. */
    @Test
    fun assistant() {
        val app = screen.activity.application as FolioPhone
        // Here a microphone never waits, and its pipe is a file: listening with it would fill the disk and keep the screen busy.
        app.likes.ownMic(false)
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it); app.folio.quillUse("fake", null, "fake", null); it.quillAllow() } } }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Assistant) }
        rest(1500)
        snap("assist-settings")
        screen.onNodeWithText(tr("assist-aloud-never")).performClick()
        rest()
        assertEquals("never", app.likes.aloud)
        screen.runOnUiThread { app.likes.aloud("spoken") }
        screen.onNodeWithText(tr("mobile-assist-model")).performScrollTo()
        snap("assist-settings-end")
        org.robolectric.shadows.ShadowSpeechRecognizer.setIsOnDeviceRecognitionAvailable(true)
        val pm = org.robolectric.Shadows.shadowOf(app.packageManager)
        pm.setSystemFeature(android.content.pm.PackageManager.FEATURE_TELEPHONY_MESSAGING, true)
        for (n in listOf("com.whatsapp", "org.telegram.messenger")) pm.installPackage(android.content.pm.PackageInfo().apply { packageName = n; applicationInfo = android.content.pm.ApplicationInfo().apply { packageName = n } })
        org.robolectric.shadows.ShadowSubscriptionManager.setDefaultSmsSubscriptionId(1)
        val lens = org.robolectric.shadows.ShadowCameraCharacteristics.newCameraCharacteristics()
        org.robolectric.Shadows.shadowOf(lens).set(android.hardware.camera2.CameraCharacteristics.FLASH_INFO_AVAILABLE, true)
        org.robolectric.Shadows.shadowOf(app.getSystemService(android.hardware.camera2.CameraManager::class.java)).addCamera("0", lens)
        val started = ArrayList<android.content.Intent>()
        val asked = ArrayList<String>()
        var closed = 0
        var shut = false
        var mic = false
        val stage = object : Stage {
            override val locked get() = shut
            override fun start(i: android.content.Intent) = started.add(i)
            override fun need(permission: String, then: (Boolean) -> Unit) { asked += permission; then(permission != android.Manifest.permission.RECORD_AUDIO || mic) }
            override fun unlock(then: () -> Unit) { shut = false; then() }
            override fun close() { closed++ }
        }
        /** The clock of the phone stands still here: it is moved. */
        fun pass(ms: Long) { screen.runOnUiThread { org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(ms)) }; rest(200) }
        lateinit var a: Assistant
        fun until(what: String, f: () -> Boolean) { repeat(80) { if (f()) return; pass(200) }; throw AssertionError("$what: ${a.seen}") }
        val life = Life()
        screen.runOnUiThread {
            a = Assistant(app, kotlinx.coroutines.MainScope(), stage)
            screen.activity.setContent { FolioTheme(phone.likes) { androidx.compose.foundation.layout.Box(androidx.compose.ui.Modifier.fillMaxSize().background(androidx.compose.ui.graphics.Brush.linearGradient(listOf(androidx.compose.ui.graphics.Color(0xFF22324A), androidx.compose.ui.graphics.Color(0xFF3A4C55), androidx.compose.ui.graphics.Color(0xFF6D6A54))))) { AssistantWindow(a, life) } } }
        }
        rest()
        fun done() = a.seen as? Seen.Done
        fun hear(t: String, aloud: Boolean = false) { screen.runOnUiThread { a.hear(t, aloud) }; rest(500) }
        fun see(name: String, mode: Mode = Mode.Rest, seconds: Float = 1.4f) { rest(300); live(life, mode, seconds); snap("assist-$name") }

        // Without the microphone it is written.
        screen.runOnUiThread { a.listen() }
        rest()
        assertEquals(Seen.Typing, a.seen)
        screen.runOnUiThread { a.words = "Código del portal de Ana" }
        see("write")
        mic = true
        screen.runOnUiThread { a.listen(); a.part("¿Qué decidimos ayer sobre el viaje a Lisboa?"); a.loud(.8f) }
        assertEquals(Seen.Listening, a.seen)
        see("hear", Mode.Listen)

        // «Oye Quill»: the order that comes after it, or nothing at all.
        val gone = closed
        val quiet = object : Sound { var ended = false; override fun read(b: ByteArray) = -1; override fun end() { ended = true } }
        screen.runOnUiThread { a.called(quiet) }
        until("it listens") { a.seen == Seen.Listening }
        assertTrue("this recogniser opens the microphone itself", quiet.ended)
        screen.runOnUiThread { a.nothing() }
        until("the phrase alone: it goes on listening") { a.seen == Seen.Listening }
        screen.runOnUiThread { a.said("pon un temporizador de cinco minutos") }
        until("it does it") { done()?.title == "5:00" }
        assertEquals(gone, closed)
        screen.runOnUiThread { a.called(quiet) }
        until("it listens") { a.seen == Seen.Listening }
        pass(6000)
        screen.runOnUiThread { if (closed == gone) a.nothing() }
        until("it was not said: it goes as it came") { closed == gone + 1 }

        // What is done with the phone.
        hear("Enciende la linterna")
        assertEquals(tr("mobile-assist-torch-on"), done()?.title)
        see("torch")
        hear("Pon un temporizador de diez minutos")
        assertEquals("10:00", done()!!.title)
        assertEquals(600, started.last().getIntExtra(android.provider.AlarmClock.EXTRA_LENGTH, 0))
        see("timer")
        hear("Despiértame a las siete")
        see("alarm")
        hear("Pon un temporizador de diez minutos y despiértame a las siete")
        assertEquals("two orders, two things done", 2, (a.seen as Seen.Several).rows.size)
        see("several")
        hear("Pon el móvil en silencio")
        see("silent")
        hear("Llama al 600 000 000")
        assertEquals("nobody is called without a yes", android.provider.AlarmClock.ACTION_SET_ALARM, started.last().action)
        see("call")
        screen.onNodeWithText(tr("mobile-assist-call")).performClick()
        pass(1000)
        assertEquals(android.content.Intent.ACTION_CALL, started.last().action)
        hear("Abre la cámara de seguridad")
        until("it is not found") { a.seen is Seen.Failed }
        see("fail")

        // A message: by what is asked once, and it goes only with a yes.
        hear("Escribe a Ana que llego tarde")
        until("by what") { a.seen is Seen.Asks }
        assertEquals("only what is here", listOf(tr("assist-via-whatsapp"), tr("assist-via-other")), (a.seen as Seen.Asks).ways.map { it.title })
        see("nobody")
        fun remembered() = runBlocking { withContext(app.calls) { app.folio.quillReach() } }
        fun messages() = org.robolectric.Shadows.shadowOf(Hands(app) { true }.texts()).lastSentMultipartTextMessageParams
        hear("Escribe al 600 000 000 que llego tarde")
        until("by what") { a.seen is Seen.Asks }
        see("by-what")
        val before = started.size
        screen.onNodeWithText(tr("assist-via-sms")).performClick()
        until("it is seen before it goes") { a.seen is Seen.Draft }
        assertEquals("Llego tarde", (a.seen as Seen.Draft).it.text)
        see("draft")
        until("it is kept") { remembered().size == 1 }
        assertEquals("nothing goes without a yes", null, messages())
        hear("Mejor dile que llego en diez minutos")
        assertEquals("it is changed by speaking", "Llego en diez minutos", (a.seen as Seen.Draft).it.text)
        assertEquals(null, messages())
        hear("Bueno, no sé")
        assertEquals("a doubt is not a yes", null, messages())
        see("draft-doubt")
        hear("Sí")
        assertNotNull("with a yes, it goes", messages())
        assertTrue(messages().parts.joinToString("").contains("diez minutos"))
        messages().sentIntents.forEach { it.send(android.app.Activity.RESULT_OK) }
        until("the phone says that it went") { done() != null }
        see("sent")
        hear("Escribe al 600 000 000 que ya he llegado")
        until("by what is not asked twice") { a.seen is Seen.Draft }
        screen.runOnUiThread { app.likes.bySaying(false) }
        hear("Sí")
        assertTrue("with «Lo pulso yo», a yes does not send it", a.seen is Seen.Draft)
        see("draft-press")
        screen.runOnUiThread { app.likes.bySaying(true) }
        assertEquals("nothing left the window", before, started.size)
        hear("Manda un WhatsApp al 600 000 000: ya he llegado")
        until("by what was said") { (a.seen as? Seen.Draft)?.it?.via == Via.WHATS_APP }
        hear("Sí")
        pass(1000)
        assertEquals("without the country of the number, WhatsApp asks to whom", "https://wa.me/?text=Ya%20he%20llegado", started.last().dataString)
        org.robolectric.Shadows.shadowOf(app.getSystemService(android.telephony.TelephonyManager::class.java)).setSimCountryIso("es")
        hear("Manda un WhatsApp al 600 000 000: ya he llegado")
        until("by what was said") { a.seen is Seen.Draft }
        screen.onNodeWithText(trOf("assist-open-via", "via" to "WhatsApp")).performClick()
        pass(1000)
        assertEquals("https://wa.me/34600000000?text=Ya%20he%20llegado", started.last().dataString)
        assertEquals("what was said this time is not what is remembered", Via.SMS, remembered().single().via)

        // Who has no number is not asked about twice either.
        hear("Escribe a Marta que llego tarde")
        until("by what") { a.seen is Seen.Asks }
        screen.onNodeWithText(tr("assist-via-whatsapp")).performClick()
        until("it is kept") { remembered().size == 2 }
        hear("No")
        hear("Escribe a Marta que ya voy")
        until("by what is not asked twice") { (a.seen as? Seen.Draft)?.it?.via == Via.WHATS_APP }
        hear("No")

        // The notebook.
        val open = phone.open.size
        hear("Recuérdame llamar al taller mañana a las diez")
        until("it asks") { (a.seen as? Seen.Asks)?.deeds?.size == 3 }
        see("task")
        screen.onNodeWithText(tr("mobile-assist-may-always")).performClick()
        until("it is written") { done()?.undo != null }
        until("the screens know") { phone.open.size == open + 1 }
        see("task-done")
        screen.onNodeWithText(tr("mobile-undo")).performClick()
        until("it is undone") { phone.open.size == open }
        hear("¿Dónde van las tomateras?")
        until("it answers") { a.talk.run { turns.isNotEmpty() && !busy } }
        see("answer")

        // Said aloud, the words are lit as they are said; with a pull it is all seen.
        fun model(m: String) { runBlocking { withContext(app.calls) { app.folio.quillUse("fake", null, m, null) } } }
        val long = "# Tres planes\n\nPara un fin de semana con frío, tres planes que encajan con lo que tienes apuntado.\n\nEl sábado por la mañana, el museo: guardaste la exposición en «Sitios pendientes» y acaba en enero.\n\n- Para comer, el sitio de cocidos. Conviene reservar.\n- El domingo, la ruta corta del embalse. Son siete kilómetros llanos y se tarda unas dos horas.\n\nSi llueve, cambia la ruta por el **cine**, que también tenías una película apuntada."
        model("fake-say:" + long.replace("\n", "\\n"))
        val voice = org.robolectric.Shadows.shadowOf(org.robolectric.shadows.ShadowTextToSpeech.getLastTextToSpeechInstance())
        org.robolectric.shadows.ShadowTextToSpeech.addLanguageAvailability(java.util.Locale.forLanguageTag(Assistant.tongueOf(app)))
        screen.runOnUiThread { voice.onInitListener.onInit(android.speech.tts.TextToSpeech.SUCCESS) }
        rest()
        assertEquals(true, a.mouth.can)
        hear("Dame ideas para el fin de semana", true)
        until("it answers") { a.turn?.text?.isNotEmpty() == true && !a.talk.busy }
        pass(1000)
        assertTrue("it is said aloud", voice.spokenTextList.joinToString("").contains("cocidos"))
        see("answer-long")

        // The phone locked.
        shut = true
        val turns = a.talk.turns.size
        hear("¿Qué hay antes de abril?")
        assertTrue("nothing of the notes on a locked phone", a.seen is Seen.Locked && a.body == null)
        assertEquals(turns, a.talk.turns.size)
        see("locked")
        hear("Escribe a Ana que llego tarde")
        assertTrue("nor of the people", a.seen is Seen.Locked)
        hear("Recuérdame comprar pan")
        until("but it is written down") { done()?.undo != null }
        shut = false
        screen.runOnUiThread { a.end() }
        rest()
        assertEquals("the notebook of the screens stays open", nb, app.shown())
        screen.runOnUiThread { screen.activity.setContent { FolioTheme(phone.likes) { MemoryScreen(phone) } } }
        rest(1200)
        screen.onNodeWithText("600 000 000", substring = true).assertExists()
        snap("assist-memory")
    }

    /** «Oye Quill» in the settings: each thing it lacks, and listening. */
    @Test
    fun assistant_oye() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val all = 26_539_304uL
        var m = WakeModel(true, all, 0uL, false, false, null)
        app.oye.reads = { m }
        val roles = org.robolectric.Shadows.shadowOf(app.getSystemService(android.app.role.RoleManager::class.java))
        roles.addAvailableRole(android.app.role.RoleManager.ROLE_ASSISTANT)
        org.robolectric.Shadows.shadowOf(app).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        org.robolectric.shadows.ShadowSettings.setCanDrawOverlays(false)
        fun look() { screen.runOnUiThread { screen.activity.setContent { androidx.compose.runtime.key(Any()) { FolioTheme(phone.likes) { AssistantSettings(phone) } } } }; rest(1200) }
        fun services() = generateSequence { org.robolectric.Shadows.shadowOf(app).nextStartedService }.count { it.component?.className == OyeService::class.java.name }
        services()
        assertFalse("it comes switched off", app.likes.oye)
        look()
        snap("assist-oye-off")
        app.likes.oye(true)
        m = WakeModel(true, all, all * 2uL / 5uL, false, true, null)
        look()
        assertEquals(Oye.Lack.Model, app.oye.lacks())
        screen.onNodeWithText(trOf("mobile-ear-coming", "part" to 39)).assertExists()
        snap("assist-oye-coming")
        m = WakeModel(true, all, all * 2uL / 5uL, false, false, "No hay conexión")
        look()
        screen.onNodeWithText(tr("mobile-retry")).assertExists()
        snap("assist-oye-failed")
        m = WakeModel(true, all, all, true, false, null)
        look()
        assertEquals(Oye.Lack.Role, app.oye.lacks())
        snap("assist-oye-role")
        roles.addHeldRole(android.app.role.RoleManager.ROLE_ASSISTANT)
        look()
        assertEquals(Oye.Lack.Window, app.oye.lacks())
        snap("assist-oye-window")
        assertEquals("nothing listens before all of it is there", 0, services())
        org.robolectric.shadows.ShadowSettings.setCanDrawOverlays(true)
        look()
        assertEquals(null, app.oye.lacks())
        assertTrue("now it does", services() > 0)
        app.oye.tell(Oye.At.Listening)
        rest()
        snap("assist-oye-on")
        app.likes.theme("light")
        org.robolectric.RuntimeEnvironment.setFontScale(1.7f)
        screen.runOnUiThread { screen.activity.onConfigurationChanged(android.content.res.Configuration(app.resources.configuration).apply { fontScale = 1.7f }) }
        app.oye.tell(Oye.At.Deaf)
        look()
        snap("assist-oye-deaf-large")
        app.likes.theme("dark")

        // The phone starts again: a notice, and nothing listens until it is touched.
        app.oye.tell(Oye.At.Off)
        rest()
        services()
        app.oye.remind()
        rest()
        val notices = org.robolectric.Shadows.shadowOf(app.getSystemService(android.app.NotificationManager::class.java))
        assertEquals(tr("assist-oye-asleep"), notices.getNotification(OyeService.ID).extras.getString(android.app.Notification.EXTRA_TITLE))
        assertEquals("not by itself", 0, services())
        screen.runOnUiThread { app.oye.turn(false) }
        rest()
        assertEquals(null, notices.getNotification(OyeService.ID))
    }

    /** The window itself, as Android opens it: with the button, and again with it open. */
    @Test
    fun assistant_window() {
        val app = screen.activity.application as FolioPhone
        app.likes.ownMic(false)
        app.likes.aloud("never")
        rest(1000)
        org.robolectric.shadows.ShadowSpeechRecognizer.setIsOnDeviceRecognitionAvailable(true)
        org.robolectric.Shadows.shadowOf(app).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        lateinit var w: org.robolectric.android.controller.ActivityController<AssistActivity>
        screen.runOnUiThread { w = org.robolectric.Robolectric.buildActivity(AssistActivity::class.java).setup() }
        fun said(): Seen {
            val f = AssistActivity::class.java.getDeclaredField("a").apply { isAccessible = true }
            return (f.get(w.get()) as Assistant).seen
        }
        fun until(what: String, f: () -> Boolean) { repeat(60) { if (f()) return; rest(100) }; throw AssertionError("$what: ${said()}") }
        until("it listens") { said() == Seen.Listening }
        assertTrue(app.helping)
        screen.runOnUiThread { w.newIntent(android.content.Intent(android.content.Intent.ACTION_ASSIST)) }
        until("it listens again") { said() == Seen.Listening }
        screen.runOnUiThread { w.pause().stop() }
        assertTrue("it goes away with something else in front", w.get().isFinishing)
        screen.runOnUiThread { w.destroy() }
        until("it lets go") { !app.helping }
    }

    /** The window with something in it: touches outside, pulls, how long the screen is kept on, and what happens when it goes off. */
    @Test
    fun assistant_stays() {
        val app = screen.activity.application as FolioPhone
        app.likes.ownMic(false)
        app.likes.aloud("never")
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it); app.folio.quillUse("fake", null, "fake", null); it.quillAllow() } } }
        screen.runOnUiThread { phone.opened(nb) }
        rest(1500)
        org.robolectric.shadows.ShadowSpeechRecognizer.setIsOnDeviceRecognitionAvailable(true)
        org.robolectric.Shadows.shadowOf(app).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        val power = org.robolectric.Shadows.shadowOf(app.getSystemService(android.os.PowerManager::class.java))
        val lock = org.robolectric.Shadows.shadowOf(app.getSystemService(android.app.KeyguardManager::class.java))
        lateinit var a: Assistant
        lateinit var view: android.view.View
        val life = Life()
        var closed = 0
        val stage = object : Stage {
            override val locked get() = false
            override fun start(i: android.content.Intent) = true
            override fun need(permission: String, then: (Boolean) -> Unit) = then(true)
            override fun unlock(then: () -> Unit) = then()
            override fun close() { closed++ }
        }
        fun pass(ms: Long) { screen.runOnUiThread { org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(ms)) }; rest(200) }
        /** Also the clock of what is drawn. */
        fun both(ms: Long) { screen.mainClock.advanceTimeBy(ms); pass(ms) }
        fun until(what: String, f: () -> Boolean) { repeat(80) { if (f()) return; pass(200) }; throw AssertionError("$what: ${a.seen}") }
        fun window() {
            screen.runOnUiThread {
                a = Assistant(app, kotlinx.coroutines.MainScope(), stage)
                screen.activity.setContent { FolioTheme(phone.likes) { androidx.compose.runtime.key(a) { view = androidx.compose.ui.platform.LocalView.current; AssistantWindow(a, life) } } }
            }
            rest()
        }
        fun outside() { screen.onRoot().performTouchInput { down(androidx.compose.ui.geometry.Offset(width / 2f, height * .2f)); up() }; rest(100) }
        fun pull(dp: Float) { screen.onRoot().performTouchInput { swipe(androidx.compose.ui.geometry.Offset(width / 2f, height - 45.dp.toPx()), androidx.compose.ui.geometry.Offset(width / 2f, height - 45.dp.toPx() + dp.dp.toPx()), 400) }; rest(300) }

        // Just opened, a touch was for what was there before; then, with nothing asked, one is enough.
        window()
        outside()
        assertEquals(0, closed)
        pass(1000)
        assertFalse("with nothing there, the phone decides", view.keepScreenOn)
        outside()
        assertEquals(1, closed)

        // An answer: the first touch moves it, and the second, if it is soon, closes it.
        screen.runOnUiThread { a.hear("¿Dónde van las tomateras?") }
        until("it answers") { a.turn?.text?.isNotEmpty() == true && !a.talk.busy }
        outside()
        assertEquals("not with the first", 1, closed)
        assertEquals(1, a.nudges)
        pass(2500)
        outside()
        assertEquals("nor with another much later", 1, closed)
        assertTrue("it is kept on to be read", view.keepScreenOn)
        outside()
        assertEquals("the second in a row", 2, closed)
        live(life, Mode.Rest)
        snap("assist-stays-answer")
        both(130_000)
        assertFalse("not for ever", view.keepScreenOn)
        // The one that is always there.
        screen.onNodeWithContentDescription(tr("mobile-close")).performClick()
        rest()
        assertEquals(3, closed)
        // A small move is not a goodbye.
        pull(70f)
        assertEquals(3, closed)
        screen.runOnUiThread { a.rest() }
        pass(500)
        pull(50f)
        assertEquals(3, closed)
        pull(150f)
        assertEquals("a long one is", 4, closed)
        closed = 3
        window()
        pass(1000)
        screen.runOnUiThread { a.listen() }
        rest()
        assertTrue("while it listens", view.keepScreenOn)
        live(life, Mode.Listen)
        snap("assist-stays-hear")
        screen.runOnUiThread { a.part("Qué tengo") }
        outside()
        assertEquals("something is being said", 3, closed)
        assertEquals(1, a.nudges)
        // With no movement, it is said by its state alone.
        android.provider.Settings.Global.putFloat(app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        window()
        pass(1000)
        screen.runOnUiThread { a.hear("Pon un temporizador de cinco minutos") }
        until("done") { a.seen is Seen.Done }
        rest()
        assertTrue(view.keepScreenOn)
        outside()
        assertEquals(3, closed)
        snap("assist-stays-done")
        both(21_000)
        assertFalse(view.keepScreenOn)
        android.provider.Settings.Global.putFloat(app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        screen.runOnUiThread { a.end() }

        // The window itself, and the screen goes off by itself.
        lateinit var w: org.robolectric.android.controller.ActivityController<AssistActivity>
        fun of() = AssistActivity::class.java.getDeclaredField("a").apply { isAccessible = true }.get(w.get()) as Assistant
        fun open() {
            screen.runOnUiThread { w = org.robolectric.Robolectric.buildActivity(AssistActivity::class.java).setup() }
            a = of()
            until("it listens") { a.seen == Seen.Listening }
            screen.runOnUiThread { a.hear("¿Dónde van las tomateras?") }
            until("it answers") { a.turn?.text?.isNotEmpty() == true && !a.talk.busy }
        }
        fun off() { power.turnScreenOn(false); screen.runOnUiThread { w.pause().stop() } }
        fun on() { power.turnScreenOn(true); screen.runOnUiThread { w.restart().start().resume() }; rest(200) }
        open()
        off()
        assertFalse("it waits", w.get().isFinishing)
        assertFalse("and «Oye Quill» has the microphone", app.oye.held)
        on()
        assertEquals("it is there", Seen.Answer, a.seen)
        assertTrue(app.oye.held)
        screen.runOnUiThread { a.listen(true) }
        rest(200)
        off()
        assertTrue("it hears no more", a.seen == Seen.Idle && a.body == Seen.Answer)
        // And on again, locked: nothing of the notes, until it is not.
        lock.setIsDeviceLocked(true)
        on()
        assertTrue("${a.seen}", a.seen is Seen.Locked && a.body == null)
        lock.setIsDeviceLocked(false)
        screen.runOnUiThread { w.get().onWindowFocusChanged(true) }
        assertEquals("unlocked, it is there", Seen.Answer, a.body)
        // Another day.
        off()
        org.robolectric.shadows.ShadowSystemClock.advanceBy(Duration.ofMinutes(11))
        on()
        assertTrue("it was of another moment", w.get().isFinishing)
        screen.runOnUiThread { w.pause().stop().destroy() }
        open()
        screen.runOnUiThread { w.pause().stop() }
        assertTrue("another app in front closes it", w.get().isFinishing)
        screen.runOnUiThread { w.destroy() }
        until("it lets go") { !app.helping }
        // With nothing asked there is nothing to wait for.
        screen.runOnUiThread { w = org.robolectric.Robolectric.buildActivity(AssistActivity::class.java).setup() }
        a = of()
        until("it listens") { a.seen == Seen.Listening }
        off()
        assertTrue(w.get().isFinishing)
        screen.runOnUiThread { w.destroy() }
        power.turnScreenOn(true)
        app.likes.aloud("spoken")
    }

    /** «Solo mi voz»: it learns it, and it can be skipped, learnt again and forgotten. */
    @Test
    fun assistant_voice() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        app.oye.reads = { WakeModel(true, 30_000_000uL, 30_000_000uL, true, false, null) }
        var learnt = false
        app.oye.readsVoice = { OyeVoice(learnt, true, 4_000_000uL) }
        val roles = org.robolectric.Shadows.shadowOf(app.getSystemService(android.app.role.RoleManager::class.java))
        roles.addAvailableRole(android.app.role.RoleManager.ROLE_ASSISTANT)
        roles.addHeldRole(android.app.role.RoleManager.ROLE_ASSISTANT)
        org.robolectric.Shadows.shadowOf(app).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        // Android keeps Folio up: it needs neither a service in front nor its notice.
        assertFalse(app.oye.up)
        assertTrue("chosen before it could: once the phone starts again", app.oye.late)
        android.provider.Settings.Secure.putString(app.contentResolver, "voice_interaction_service", "app.folio.nightly/app.folio.QuillService".replace("app.folio.nightly", app.packageName))
        assertTrue(app.oye.up)
        assertFalse(app.oye.late)
        org.robolectric.shadows.ShadowSettings.setCanDrawOverlays(false)
        val services = org.robolectric.Shadows.shadowOf(app)
        while (services.nextStartedService != null) Unit
        app.likes.oye(true)
        fun look() { screen.runOnUiThread { screen.activity.setContent { androidx.compose.runtime.key(Any()) { FolioTheme(phone.likes) { AssistantSettings(phone) } } } }; rest(1200) }
        look()
        assertEquals("nor to open over others", null, app.oye.lacks())
        assertEquals("no service", null, services.nextStartedService)
        assertTrue(screen.onAllNodesWithText(tr("assist-oye-notice")).fetchSemanticsNodes().isEmpty())
        snap("assist-voice-any")
        app.oye.remind()
        rest()
        assertEquals("nothing to touch", null, org.robolectric.Shadows.shadowOf(app.getSystemService(android.app.NotificationManager::class.java)).getNotification(OyeService.ID))
        screen.onNodeWithText(tr("assist-books-last")).performClick()
        rest()
        assertFalse(app.likes.allNotebooks)
        screen.onNodeWithText(tr("assist-books-all")).performClick()

        /** Said when it is told. */
        class Mic : Sound {
            @Volatile var say = false
            @Volatile var ended = false
            override fun read(b: ByteArray): Int { Thread.sleep(5); b.fill(if (say) 1 else 0); say = false; return b.size }
            override fun end() { ended = true }
        }
        var mic = Mic()
        app.oye.mic = { mic }
        var n = 0
        var why: String? = null
        var keeps = true
        val l = Learning(app) { Pair({ b: ByteArray -> if (b[0] == 1.toByte() && why == null) n++; LessonAt(n.toUInt(), 3u, .6f, why.also { why = null }) }, { check(keeps); learnt = true }) }
        var shut = 0
        val rig = Rig()
        fun lively() = screen.runOnUiThread { repeat(90) { rig.step(1 / 60f, .5f) } }
        val sheet = @androidx.compose.runtime.Composable { Sheet({ shut++ }) { Lesson(app, l, rig) { shut++ } } }
        fun until(what: String, f: () -> Boolean) { repeat(80) { if (f()) return; rest(100) }; throw AssertionError(what) }
        for (t in listOf("dark", "light")) {
            app.likes.theme(t)
            n = 0
            learnt = false
            mic = Mic()
            screen.runOnUiThread { screen.activity.setContent { androidx.compose.runtime.key(t) { FolioTheme(phone.likes) { AssistantSettings(phone); sheet() } } } }
            until("nobody else has the microphone") { app.oye.held }
            until("it listens") { l.of == 3 }
            mic.say = true
            until("one") { l.heard == 1 }
            why = tr("assist-mine-louder")
            until("it says why another does not count") { l.again != null }
            screen.onNodeWithText(tr("assist-mine-louder")).assertExists()
            lively()
            snap("assist-voice-learn-$t")
            mic.say = true
            until("two") { l.heard == 2 }
            assertEquals("what was said of the one before goes", null, l.again)
            mic.say = true
            until("three") { l.done }
            until("it lets go") { mic.ended && !app.oye.held }
            rest(300)
            lively()
            snap("assist-voice-done-$t")
        }
        screen.onNodeWithText(tr("mobile-done")).performClick()
        rest()
        assertEquals(1, shut)
        app.likes.theme("dark")
        look()
        screen.onNodeWithText(tr("assist-mine-again")).assertExists()
        snap("assist-voice-mine")
        learnt = false
        screen.onNodeWithText(tr("assist-mine-forget")).performClick()
        until("forgotten") { app.oye.voice?.learnt == false }
        // Heard, and not kept.
        keeps = false
        n = 2
        mic = Mic().apply { say = true }
        screen.runOnUiThread { screen.activity.setContent { FolioTheme(phone.likes) { sheet() } } }
        until("it is not kept") { l.failed && l.unkept }
        screen.onNodeWithText(tr("assist-mine-not-kept")).assertExists()
        // Without a microphone it says so.
        app.oye.mic = { null }
        org.robolectric.Shadows.shadowOf(app).denyPermissions(android.Manifest.permission.RECORD_AUDIO)
        screen.runOnUiThread { l.start() }
        until("it says it") { l.failed && !l.unkept && !app.oye.held }
        app.likes.oye(false)
    }

    /** All the notebooks: whose is what it found, and which ones it did not look at. */
    @Test
    fun assistant_books() {
        val app = screen.activity.application as FolioPhone
        app.likes.ownMic(false)
        app.likes.aloud("never")
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (nb, far) = runBlocking { withContext(app.calls) {
            val far = app.folio.createNotebook("Instituto").also { fill(it); it.quillAllow() }.id()
            app.folio.createNotebook("Casa").also { app.folio.quillUse("fake", null, "fake", null); it.quillAllow() } to far
        } }
        screen.runOnUiThread { phone.opened(nb) }
        rest(1500)
        val started = ArrayList<android.content.Intent>()
        val stage = object : Stage {
            override val locked = false
            override fun start(i: android.content.Intent) = started.add(i)
            override fun need(permission: String, then: (Boolean) -> Unit) = then(true)
            override fun unlock(then: () -> Unit) = then()
            override fun close() {}
        }
        lateinit var a: Assistant
        val life = Life()
        screen.runOnUiThread { a = Assistant(app, kotlinx.coroutines.MainScope(), stage); screen.activity.setContent { FolioTheme(phone.likes) { AssistantWindow(a, life) } } }
        fun pass(ms: Long) { screen.runOnUiThread { org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(ms)) }; rest(200) }
        fun until(what: String, f: () -> Boolean) { repeat(80) { if (f()) return; pass(200) }; throw AssertionError("$what: ${a.seen} ${a.turn}") }
        screen.runOnUiThread { a.hear("¿Dónde van las tomateras?") }
        until("it answers from the other") { !a.talk.busy && a.turn?.cites?.any { it.notebook?.id == far } == true }
        live(life, Mode.Rest)
        snap("assist-books")
        screen.onAllNodesWithText("Instituto").onFirst().performClick()
        rest()
        assertEquals("that notebook is the one that opens", far, started.single().getStringExtra(Reminders.NOTEBOOK))
        // Some that it could not look at.
        fun shut(name: String, why: ShutWhy) = QuillShut(far, name, why)
        val t = a.turn!!.copy(shut = listOf(shut("Diario", ShutWhy.PASSWORD), shut("Trabajo", ShutWhy.PROVIDER), shut("Vieja", ShutWhy.FAILED)))
        screen.runOnUiThread { a.talk.turns[a.talk.turns.lastIndex] = t }
        rest()
        live(life, Mode.Rest)
        snap("assist-books-shut")
        val before = a.talk.turns.size
        screen.onNodeWithText(tr("assist-allow")).performScrollTo().performClick()
        until("the same is asked again") { a.talk.turns.size == before + 1 && !a.talk.busy }
        assertEquals(t.question, a.turn?.question)
        // Only the open one.
        app.likes.allNotebooks(false)
        screen.runOnUiThread { a.hear("¿Y dónde van las tomateras?") }
        until("it answers") { a.talk.turns.size == before + 2 && !a.talk.busy }
        assertTrue(a.turn!!.cites.none { it.notebook != null })
        app.likes.allNotebooks(true)
        app.likes.aloud("spoken")
        screen.runOnUiThread { a.end() }
    }

    /** What is heard after «Oye Quill»: nothing goes to a cloud without a yes. */
    @Test
    fun assistant_unsure() {
        val app = screen.activity.application as FolioPhone
        app.likes.ownMic(false)
        app.likes.aloud("never")
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun use(who: String, model: String) = runBlocking { withContext(app.calls) { app.folio.quillUse(who, null, model, null) } }
        // It has no key: if something were sent, it would end there.
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it); app.folio.quillUse("mistral", null, "mistral-small-latest", null); it.quillAllow() } } }
        screen.runOnUiThread { phone.opened(nb) }
        rest(1500)
        org.robolectric.shadows.ShadowSpeechRecognizer.setIsOnDeviceRecognitionAvailable(true)
        val started = ArrayList<android.content.Intent>()
        var closed = 0
        val stage = object : Stage {
            override val locked = false
            override fun start(i: android.content.Intent) = started.add(i)
            override fun need(permission: String, then: (Boolean) -> Unit) = then(true)
            override fun unlock(then: () -> Unit) = then()
            override fun close() { closed++ }
        }
        fun pass(ms: Long) { screen.runOnUiThread { org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(ms)) }; rest(200) }
        lateinit var a: Assistant
        val life = Life()
        fun until(what: String, f: () -> Boolean) { repeat(60) { if (f()) return; pass(100) }; throw AssertionError("$what: ${a.seen}") }
        val quiet = object : Sound { override fun read(b: ByteArray) = -1; override fun end() {} }
        fun window() {
            screen.runOnUiThread {
                a = Assistant(app, kotlinx.coroutines.MainScope(), stage)
                screen.activity.setContent { FolioTheme(phone.likes) { androidx.compose.runtime.key(a) { androidx.compose.foundation.layout.Box(androidx.compose.ui.Modifier.fillMaxSize().background(androidx.compose.ui.graphics.Brush.linearGradient(listOf(androidx.compose.ui.graphics.Color(0xFF22324A), androidx.compose.ui.graphics.Color(0xFF6D6A54))))) { AssistantWindow(a, life) } } } }
            }
            rest()
        }
        /** The phrase, and [said] after it. */
        fun called(said: String, first: Boolean = true) {
            if (first) app.likes.oyeSends(false)
            window()
            screen.runOnUiThread { a.called(quiet) }
            until("it listens") { a.seen == Seen.Listening }
            screen.runOnUiThread { a.said(said) }
        }
        val asks = trOf("assist-oye-send", "who" to "Mistral")
        fun card() = (a.seen as? Seen.Asks) ?: (a.body as? Seen.Asks)
        fun carded(you: String) { until("it asks") { card()?.says == asks }; assertEquals(you, card()?.you); assertEquals("nothing was sent nor written", null, a.talk.chat) }
        fun over() = screen.runOnUiThread { a.end() }
        val q = "¿Dónde van las tomateras?"

        for (theme in listOf("light", "dark")) {
            app.likes.theme(theme)
            called(q)
            carded(q)
            rest(300)
            live(life, Mode.Rest)
            snap("assist-unsure-$theme")
            // By its button.
            screen.onNodeWithText(tr("assist-oye-send-yes")).performClick()
            until("it goes") { a.talk.turns.size == 1 && !a.talk.busy }
            assertEquals(q, a.talk.turns[0].question)
            // And from then on it is not asked.
            screen.runOnUiThread { a.hear("¿Y los pimientos?", true) }
            until("the next one goes") { a.talk.turns.size == 2 && !a.talk.busy }
            assertEquals(0, closed)
            over()
            // Nor the next time it is called.
            assertTrue(app.likes.oyeSends)
            called(q, false)
            until("it goes by itself") { a.talk.turns.size == 1 && !a.talk.busy }
            over()
            started.clear()
            called("Busca en internet el tiempo en Lugo", false)
            pass(1000)
            assertEquals("www.google.com", started.single().data?.host)
            over()
            closed = 0
        }

        // Said: yes, and no.
        called(q)
        carded(q)
        until("it listens for the answer") { a.seen == Seen.Listening }
        assertEquals("the question stays over it", asks, card()?.says)
        screen.runOnUiThread { a.said("Sí") }
        until("it goes") { a.talk.turns.size == 1 && !a.talk.busy }
        over()
        called(q)
        carded(q)
        screen.runOnUiThread { a.hear("No", true) }
        assertEquals(1, closed)
        assertFalse("a no is not kept", app.likes.oyeSends)
        assertEquals("the words are nowhere", "" to null, a.words to a.talk.chat)
        over()
        called(q)
        carded(q)
        screen.onNodeWithText(tr("assist-not-now")).performClick()
        rest()
        assertEquals(2, closed)
        over()

        // Nobody answers.
        called(q)
        carded(q)
        pass(5000)
        assertEquals("not yet", 2, closed)
        pass(4000)
        until("it goes as it came") { closed == 3 }
        assertEquals("" to null, a.words to a.talk.chat)
        pass(9000)
        assertEquals("once", 3, closed)
        over()

        // Others go on talking: it is asked once more, and no more.
        called(q)
        carded(q)
        screen.runOnUiThread { a.hear("¿Qué hay hoy en la tele?", true) }
        carded("¿Qué hay hoy en la tele?")
        screen.runOnUiThread { a.hear("Pues no lo sé, mira tú", true) }
        until("it leaves") { closed == 4 }
        assertEquals(null, a.talk.chat)
        over()

        // What the phone does by itself is done; the rest of the sentence is asked.
        val lens = org.robolectric.shadows.ShadowCameraCharacteristics.newCameraCharacteristics()
        org.robolectric.Shadows.shadowOf(lens).set(android.hardware.camera2.CameraCharacteristics.FLASH_INFO_AVAILABLE, true)
        org.robolectric.Shadows.shadowOf(app.getSystemService(android.hardware.camera2.CameraManager::class.java)).addCamera("0", lens)
        called("Pon un temporizador de cinco minutos")
        until("at once") { (a.seen as? Seen.Done)?.title == "5:00" }
        over()
        called("Enciende la linterna y dime qué tengo mañana")
        until("the torch, at once") { (a.seen as? Seen.Done)?.title == tr("mobile-assist-torch-on") }
        carded("Dime qué tengo mañana")
        over()

        // The browser is out of the phone too.
        started.clear()
        called("Busca en internet el tiempo en Lugo")
        until("it asks") { card()?.says == trOf("assist-oye-send", "who" to "Google") }
        assertTrue(started.isEmpty())
        screen.runOnUiThread { a.hear("Sí", true) }
        pass(1000)
        assertEquals("www.google.com", started.single().data?.host)
        over()

        // By the button, or once touched, as always.
        window()
        screen.runOnUiThread { a.listen(); a.said(q) }
        until("it goes") { a.talk.turns.size == 1 && !a.talk.busy }
        over()
        window()
        screen.runOnUiThread { a.called(quiet); a.touched(); a.hear(q) }
        until("it goes") { a.talk.turns.size == 1 && !a.talk.busy }
        over()

        // What answers in the phone answers, and asks before it goes to the internet, though it is allowed.
        use("fake", "fake")
        called(q)
        until("it answers") { a.seen == Seen.Answer && a.talk.turns.size == 1 && !a.talk.busy && a.turn?.trouble == null }
        over()
        runBlocking { withContext(app.calls) { app.folio.setQuillWeb(true, "basic", "", null); app.folio.setQuillCity("") } }
        assertEquals("basic", runBlocking { withContext(app.calls) { app.folio.quillWeb().engine } })
        use("fake", "fake-tool:web_search:{\"query\":\"horario biblioteca\"}")
        called("¿A qué hora cierra la biblioteca?")
        until("it asks before it looks") { card()?.says == tr("quillcore-web-ask") }
        rest(300)
        live(life, Mode.Rest)
        snap("assist-unsure-web")
        screen.onNodeWithText(tr("assist-not-now")).performClick()
        until("it answers without it") { a.seen == Seen.Answer && !a.talk.busy }
        assertFalse(a.turn!!.steps.any { it.look.name == "DONE" })
        val before = closed
        screen.runOnUiThread { a.hear("¿Y a qué hora abre?", true) }
        until("it asks again") { card()?.says == tr("quillcore-web-ask") }
        pass(9000)
        until("nobody answers") { closed == before + 1 }
        over()
        // Allowed, the internet is as in the settings.
        app.likes.oyeSends(true)
        called("¿A qué hora cierra la biblioteca?", false)
        until("it looks for it") { a.seen == Seen.Answer && a.talk.turns.size == 1 && !a.talk.busy }
        assertEquals(null, card())
        over()
        assertEquals("what was chosen stays", "basic" to true, runBlocking { withContext(app.calls) { app.folio.quillWeb().run { engine to on } } })
        app.likes.aloud("spoken")
    }

    /** The assistant as it speaks, thinks and asks to look on the internet: in both themes, with large letters, on a tablet and still. */
    @Test
    fun assistant_looks() {
        val app = screen.activity.application as FolioPhone
        // Here a microphone never waits, and its pipe is a file: listening with it would fill the disk and keep the screen busy.
        app.likes.ownMic(false)
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it); app.folio.quillUse("fake", null, "fake", null); it.quillAllow() } } }
        screen.runOnUiThread { phone.opened(nb) }
        rest(1500)
        val stage = object : Stage {
            override val locked = false
            override fun start(i: android.content.Intent) = true
            override fun need(permission: String, then: (Boolean) -> Unit) = then(permission != android.Manifest.permission.ACCESS_COARSE_LOCATION)
            override fun unlock(then: () -> Unit) = then()
            override fun close() {}
        }
        fun pass(ms: Long) { screen.runOnUiThread { org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(Duration.ofMillis(ms)) }; rest(200) }
        fun until(what: String, f: () -> Boolean) { repeat(80) { if (f()) return; pass(200) }; throw AssertionError(what) }
        fun size(w: Int, h: Int, letters: Float) {
            org.robolectric.RuntimeEnvironment.setQualifiers("+w${w}dp-h${h}dp")
            org.robolectric.RuntimeEnvironment.setFontScale(letters)
            screen.runOnUiThread {
                val a = screen.activity
                val c = android.content.res.Configuration(a.application.resources.configuration).apply { fontScale = letters }
                @Suppress("DEPRECATION") a.resources.updateConfiguration(c, a.application.resources.displayMetrics)
                a.onConfigurationChanged(c)
                val d = a.window.decorView
                d.dispatchConfigurationChanged(c)
                val k = a.resources.displayMetrics.density
                val (x, y) = (w * k).toInt() to (h * k).toInt()
                d.measure(android.view.View.MeasureSpec.makeMeasureSpec(x, android.view.View.MeasureSpec.EXACTLY), android.view.View.MeasureSpec.makeMeasureSpec(y, android.view.View.MeasureSpec.EXACTLY))
                d.layout(0, 0, x, y)
            }
            rest(600)
        }
        /** What a voice or a slow model would do: here there is none. */
        fun set(of: Any, name: String, to: Any, type: Class<*>) = screen.runOnUiThread { of.javaClass.getDeclaredMethod(name, type).apply { isAccessible = true }.invoke(of, to) }
        fun at(kind: String, mode: Mode, life: Life) { rest(300); live(life, mode); snap("assist-$kind") }
        fun round(name: String) {
            lateinit var a: Assistant
            val life = Life()
            runBlocking { withContext(app.calls) { app.folio.quillUse("fake", null, "fake", null) } }
            screen.runOnUiThread {
                a = Assistant(app, kotlinx.coroutines.MainScope(), stage)
                screen.activity.setContent { FolioTheme(phone.likes) { androidx.compose.runtime.key(name) { androidx.compose.foundation.layout.Box(androidx.compose.ui.Modifier.fillMaxSize().background(androidx.compose.ui.graphics.Brush.linearGradient(listOf(androidx.compose.ui.graphics.Color(0xFF7A93A8), androidx.compose.ui.graphics.Color(0xFFB9B49A))))) { AssistantWindow(a, life) } } } }
                a.listen()
                a.part("¿Qué hay antes de abril?")
                a.loud(.5f)
            }
            at("$name-hear", Mode.Listen, life)
            screen.runOnUiThread { a.hear("¿Dónde van las tomateras?", true) }
            until("it answers") { a.turn?.text?.isNotEmpty() == true && !a.talk.busy }
            assertTrue("it is being said", a.mouth.on)
            set(a.mouth, "setSaid", 24, Int::class.javaPrimitiveType!!)
            at("$name-speak", Mode.Speak, life)
            screen.onNodeWithText(tr("assist-tap-hush")).performClick()
            rest()
            assertFalse("a tap hushes it", a.mouth.on)
            screen.onNodeWithText(tr("assist-ask-else")).assertExists()
            set(a, "setSeen", Seen.Thinking(null, Prop.Book), Seen::class.java)
            at("$name-think", Mode.Think, life)
            runBlocking { withContext(app.calls) { app.folio.quillUse("fake", null, "fake-tool:web_search:{\"query\":\"horario biblioteca\",\"needs_place\":true}", null) } }
            screen.runOnUiThread { a.hear("¿A qué hora cierra hoy la biblioteca?", true) }
            until("it asks before it looks") { (a.seen as? Seen.Asks)?.deeds?.size == 2 }
            at("$name-web", Mode.Rest, life)
            if (name == "large") {
                screen.onNodeWithText(tr("assist-not-now")).performClick()
                until("it answers without looking") { a.seen == Seen.Answer && !a.talk.busy }
                assertFalse("not now is not never", runBlocking { withContext(app.calls) { app.folio.quillWeb().run { on || asked } } })
                screen.runOnUiThread { a.hear("¿A qué hora cierra hoy la biblioteca?", true) }
                until("so it asks again") { (a.seen as? Seen.Asks)?.deeds?.size == 2 }
            }
            // Nobody has said where they are: a yes is not enough.
            screen.runOnUiThread { a.hear("Sí", true) }
            until("where") { (a.seen as? Seen.Asks)?.ways?.any { it.title == tr("assist-here") } == true }
            at("$name-where", Mode.Rest, life)
            if (name == "light") {
                screen.onNodeWithText(tr("assist-here")).performClick()
                pass(500)
                assertFalse("without leave, it is not kept", app.likes.whereabouts == "here")
                screen.onNodeWithText(tr("assist-other-city")).performClick()
                rest()
                screen.runOnUiThread { a.words = "zarago" }
                until("its cities") { screen.onAllNodesWithText("Zaragoza").fetchSemanticsNodes().isNotEmpty() }
                at("$name-towns", Mode.Rest, life)
                screen.onAllNodesWithText("Zaragoza").onFirst().performClick()
                until("back to the question") { (a.seen as? Seen.Asks)?.ways?.any { it.title == "Zaragoza" } == true }
                assertEquals("city:Zaragoza", app.likes.whereabouts)
                screen.onNodeWithText(tr("assist-allow")).performClick()
                until("it is kept on") { runBlocking { withContext(app.calls) { app.folio.quillWeb().on } } }
                assertEquals("only the name of the city goes on", "Zaragoza", runBlocking { withContext(app.calls) { app.folio.quillCity() } })
                until("it looks and answers") { a.seen == Seen.Answer && !a.talk.busy && a.turn?.steps?.any { it.kind == "web-search" } == true }
                at("$name-found", Mode.Rest, life)
                runBlocking { withContext(app.calls) { app.folio.setQuillWeb(true, null, "", null) } }
                screen.runOnUiThread { a.hear("¿Y mañana?") }
                until("it is not asked again") { a.seen == Seen.Answer && !a.talk.busy && a.turn?.question == "¿Y mañana?" }
                assertEquals(null, a.turn?.card)
                app.likes.whereabouts("weather")
            }
            set(a, "setSeen", Seen.Several(listOf(Seen.Done("zap", tr("mobile-assist-torch-on"), undo = Undo(tr("assist-torch-off")) {}), Seen.Done("timer", "10:00", tr("assist-a-timer"), Prop.Timer))), Seen::class.java)
            at("$name-several", Mode.Rest, life)
            screen.runOnUiThread { a.end() }
            rest()
        }
        fun settings(name: String) { screen.runOnUiThread { screen.activity.setContent { FolioTheme(phone.likes) { AssistantSettings(phone) } } }; rest(1000); snap("assist-$name-settings") }
        app.likes.theme("dark")
        size(411, 891, 1.7f)
        round("large")
        settings("large")
        size(1280, 800, 1f)
        round("tablet")
        size(411, 891, 1f)
        fun moves(v: Float) = android.provider.Settings.Global.putFloat(app.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, v)
        moves(0f)
        round("still")
        moves(1f)
        app.likes.theme("light")
        round("light")
        settings("light")
        app.likes.theme("system")
    }

    /** A notebook with a password: made, shut while the phone was away, and open again. */
    @Test
    fun locked() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        screen.runOnUiThread { phone.go(Place.Notebooks) }
        rest()
        fun write(id: String, what: String) = screen.onNodeWithContentDescription(tr(id)).performTextInput(what)
        fun tap(id: String) = screen.onAllNodesWithText(tr(id)).onLast().performClick()
        fun until(what: String, f: () -> Boolean) { repeat(100) { if (f()) return; rest(200) }; throw AssertionError(what) }
        val password = UUID.randomUUID().toString()
        tap("mobile-notebook-new")
        rest()
        write("mobile-notebook-name", "Diario")
        press("mobile-notebook-locks")
        rest()
        write("mobile-notebook-password", password)
        write("mobile-password-again", password.take(5) + "no")
        snap("locked-new")
        screen.onNodeWithContentDescription(tr("mobile-password-again")).performTextClearance()
        write("mobile-password-again", password)
        rest()
        tap("mobile-welcome-new")
        until("it is made") { screen.onAllNodesWithText(tr("mobile-key-saved")).fetchSemanticsNodes().isNotEmpty() }
        snap("locked-key")
        tap("mobile-key-saved")
        until("it opens") { phone.notebook != null }
        assertEquals(true, phone.secret)
        screen.runOnUiThread { phone.go(Place.Settings) }
        rest()
        // A while in the pocket.
        screen.runOnUiThread { phone.left() }
        rest()
        ShadowSystemClock.advanceBy(Duration.ofMinutes(14))
        screen.runOnUiThread { phone.back() }
        rest()
        assertEquals(true, phone.notebook != null)
        screen.runOnUiThread { phone.left() }
        rest()
        ShadowSystemClock.advanceBy(Duration.ofMinutes(15))
        screen.runOnUiThread { phone.back() }
        until("it shuts") { phone.notebook == null && phone.notebooks.isNotEmpty() }
        rest()
        snap("locked-list")
        screen.onNodeWithText("Diario").performClick()
        until("it asks") { screen.onAllNodesWithText(tr("mobile-open")).fetchSemanticsNodes().isNotEmpty() }
        write("mobile-notebook-password", password.reversed())
        tap("mobile-open")
        rest(1500)
        assertEquals(null, phone.notebook)
        snap("locked-wrong")
        screen.onNodeWithContentDescription(tr("mobile-notebook-password")).performTextClearance()
        write("mobile-notebook-password", password)
        tap("mobile-open")
        until("it opens again") { phone.notebook != null }
        assertEquals("Diario", phone.notebook!!.name())
    }

    /** A meeting, with what the microphone would give and the words a stand-in hears (`ears.txt`). */
    @Test
    fun meetings() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun until(what: String, f: () -> Boolean) { repeat(100) { if (f()) return; rest(200) }; throw AssertionError(what) }
        val words = app.filesDir.resolve("ears.txt")
        words.writeText("Vale, entonces las tomateras van al fondo, donde da el sol.\nSí, pero falta decidir quién riega en agosto.\nLo apunto como tarea para el lunes.\n")
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        org.robolectric.Shadows.shadowOf(app).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        screen.runOnUiThread { phone.opened(nb); phone.section = 3 }
        rest(1500)
        snap("meet-empty")
        fun loud(ms: Int, by: Int) = ByteArray(ms * 32).also { b -> for (i in 0 until ms * 16) { val v = (kotlin.math.sin(i * .17) * by * (.4 + .6 * kotlin.math.abs(kotlin.math.sin(i / 2600.0)))).toInt(); b[i * 2] = v.toByte(); b[i * 2 + 1] = (v shr 8).toByte() } }
        screen.onAllNodesWithText(tr("mobile-record")).onFirst().performClick()
        rest()
        screen.onNodeWithContentDescription(tr("mobile-meet-name")).performTextReplacement("El huerto en agosto")
        rest()
        snap("meet-new")
        // With Quill Cloud, it is chosen who hears it.
        val far = MeetCloud(false, "Una hora gasta unas 210 gotas. Quedan 1.412.", listOf(QuillWho("Mistral AI", "Unión Europea · no guarda nada")))
        screen.runOnUiThread { phone.quill.hears = far }
        rest(900)
        snap("meet-new-cloud")
        screen.onNodeWithText("Quill Cloud").performClick()
        rest(900)
        snap("meet-new-cloud-on")
        screen.onNodeWithText(tr("mobile-far-here")).performClick()
        rest()
        screen.onNodeWithText(tr("mobile-meet-start")).performClick()
        until("it records") { phone.place == Place.Recording && phone.meets.going != null }
        val r = phone.meets.going!!
        for (i in 0 until 2) { r.feed(loud(1600, 12000)); r.feed(loud(900, 0)); rest(500) }
        repeat(30) { r.feed(loud(100, 2000 + it % 7 * 3500)); Thread.sleep(60); screen.waitForIdle() }
        until("it hears") { phone.meets.lines.size >= 2 }
        press("mobile-record-mark")
        snap("meet-recording")
        screen.onNodeWithContentDescription(tr("mobile-record-mark")).performTouchInput { longClick() }
        rest()
        snap("meet-mark")
        screen.onNodeWithText(tr("mobile-mark-decision")).performClick()
        rest()
        screen.onNodeWithText(tr("mobile-record-hide")).performClick()
        rest()
        snap("meet-pill")
        screen.onAllNodesWithText(tr("mobile-recording")).onLast().performClick()
        rest()
        press("mobile-record-pause")
        rest()
        assertEquals(RecordLook.PAUSED, phone.meets.now?.look)
        // Android's own notice of it. (Not before: this Android's microphone gives everything at once.)
        val service = org.robolectric.Robolectric.buildService(Recorder::class.java).create().startCommand(0, 1)
        val told = org.robolectric.Shadows.shadowOf(service.get()).lastForegroundNotification
        assertEquals(tr("mobile-record-paused"), told.extras.getString(android.app.Notification.EXTRA_TITLE))
        assertEquals(2, told.actions.size)
        screen.runOnUiThread { phone.nameRecording("El huerto") }
        until("it has another name") { phone.meets.now?.title == "El huerto" }
        press("mobile-record-stop")
        until("its page opens") { phone.place is Place.Meeting }
        until("it is in the list") { phone.meetings.size == 1 }
        rest(1500)
        snap("meet-heard")
        screen.runOnUiThread { phone.quill.hears = far }
        rest()
        press("mobile-more")
        rest()
        screen.onNodeWithText(tr("mobile-meet-again")).performClick()
        rest(900)
        snap("meet-again-cloud")
        screen.onAllNodes(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(androidx.compose.ui.semantics.SemanticsActions.Dismiss)).onLast().performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.Dismiss)
        rest(900)
        screen.runOnUiThread { phone.quill.asked = Asked("Quill Cloud", far.who, tr("quillset-cloud-sent-audio")) {} }
        rest(900)
        snap("meet-cloud-consent")
        screen.onNodeWithText(tr("mobile-far-not-now")).performClick()
        rest(900)
        assertEquals(null, phone.meets.now)
        val at = phone.place as Place.Meeting
        screen.onAllNodesWithText("Vale, entonces las tomateras van al fondo, donde da el sol.").onFirst().performTouchInput { longClick() }
        rest()
        snap("meet-edit")
        screen.onNodeWithContentDescription(tr("mobile-meet-edit")).performTextReplacement("Las tomateras, al fondo.")
        screen.onNodeWithText(tr("common-save")).performClick()
        until("it is corrected") { runBlocking { withContext(app.calls) { nb.meeting(at.page, at.block).turns[0].text } } == "Las tomateras, al fondo." }
        val said = "{\"summary\":\"Se ha repartido el huerto: las tomateras van al fondo. Queda por decidir quién riega en agosto.\",\"points\":[\"Donde da el sol hasta las seis\",\"En agosto no hay nadie en casa\"],\"decisions\":[{\"text\":\"Tomateras al fondo\",\"time\":\"0:01\"}],\"actions\":[{\"title\":\"Buscar quien riegue\",\"assignee\":\"Marta\"}]}"
        runBlocking { withContext(app.calls) { app.folio.quillUse("fake", null, "fake-say:$said", null) } }
        screen.runOnUiThread { phone.quill.look() }
        rest()
        screen.onNodeWithText(tr("mobile-meet-sum")).performClick()
        until("it is summed up") { phone.meetings[0].look == MeetingLook.SUMMED }
        rest()
        snap("meet-summary")
        screen.onNodeWithText(tr("mobile-meet-make-task")).performClick()
        until("it is a task") { phone.open.any { it.text == "Buscar quien riegue" } }
        press("mobile-meet-page")
        rest(1200)
        snap("meet-card")
        screen.runOnUiThread { phone.home(); phone.section = 3 }
        rest(1200)
        snap("meet-list")
        assertEquals("El huerto", phone.meetings[0].title)
        // Thrown away while it is recorded: nothing is left of it.
        screen.runOnUiThread { phone.record("", null) }
        until("another one") { phone.meets.going != null && phone.place == Place.Recording }
        press("mobile-more")
        rest()
        snap("meet-recording-more")
        screen.onNodeWithText(tr("mobile-record-drop")).performClick()
        rest()
        snap("meet-drop")
        screen.onNodeWithText(tr("mobile-meet-forget")).performClick()
        until("it is gone") { phone.meets.now == null && phone.meetings.size == 1 && phone.lost.isEmpty() }
        rest(1200)
        // And one that was kept, from the list.
        press("mobile-more")
        rest()
        snap("meet-more")
        screen.onNodeWithText(tr("mobile-meet-delete")).performClick()
        rest()
        snap("meet-delete")
        screen.onNodeWithText(tr("mobile-delete")).performClick()
        until("it is deleted") { phone.meetings.isEmpty() }
        screen.runOnUiThread { phone.home(); phone.section = 3; phone.quill.hears = far; phone.lost = listOf(Lost("x", "Reunión con el arquitecto", System.currentTimeMillis() - 7200000, 5400000, true)) }
        rest(1200)
        snap("meet-lost-cloud")
        screen.runOnUiThread { phone.lost = emptyList(); phone.go(Place.Ears) }
        rest(1200)
        snap("meet-ears")
        service.destroy()
    }

    /** What Quill helps with while it is recorded, and what is done with it afterwards. */
    @Test
    fun meetingMore() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun until(what: String, f: () -> Boolean) { repeat(100) { if (f()) return; rest(200) }; throw AssertionError(what) }
        fun close() = screen.onAllNodes(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(androidx.compose.ui.semantics.SemanticsActions.Dismiss)).onLast().performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.Dismiss)
        app.filesDir.resolve("ears.txt").writeText("Las tomateras van al fondo, donde da el sol.\nFalta decidir quién riega en agosto.\nPues que Luis busque a alguien para el lunes.\n¿Y el mantillo?\n")
        val said = "{\"suggestions\":[\"¿Quién riega en agosto?\",\"Nadie ha dicho cuánto cuesta el mantillo\"],\"actions\":[{\"title\":\"Buscar quien riegue\",\"owner\":\"Marta\"}]}"
        val point = UUID.randomUUID().toString()
        val (nb, page) = runBlocking { withContext(app.calls) {
            val nb = app.folio.createNotebook("Casa")
            val page = nb.createPage(null, "El huerto")
            nb.add(page, null, "h2", "Orden del día", null, UUID.randomUUID().toString())
            nb.add(page, nb.page(page).rows.last().id, "bullet", "Qué va dónde", null, point)
            nb.add(page, point, "bullet", "Quién riega", null, UUID.randomUUID().toString())
            app.folio.quillUse("fake", null, "fake-say:$said", null)
            nb to page
        } }
        org.robolectric.Shadows.shadowOf(app).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        screen.runOnUiThread { phone.opened(nb); phone.record("El huerto en agosto", page) }
        until("it records") { phone.place == Place.Recording && phone.meets.going != null }
        val r = phone.meets.going!!
        fun loud(ms: Int, by: Int) = ByteArray(ms * 32).also { b -> for (i in 0 until ms * 16) { val v = (kotlin.math.sin(i * .17) * by).toInt(); b[i * 2] = v.toByte(); b[i * 2 + 1] = (v shr 8).toByte() } }
        for (i in 0 until 4) { r.feed(loud(1800, 12000)); r.feed(loud(if (i == 1) 9000 else 900, 0)); rest(400) }
        until("it hears") { phone.meets.lines.size >= 4 }
        screen.onNodeWithContentDescription(tr("mobile-mark-note")).performTextInput("Mirar el riego por goteo")
        screen.onNodeWithContentDescription(tr("mobile-mark-note")).performImeAction()
        until("the note is there") { phone.meets.now?.marks == 1u }
        snap("meet-note")
        press("meet-page-help")
        rest(900)
        snap("meet-help")
        screen.onNodeWithText(tr("meet-page-help-ask")).performClick()
        until("it helps") { r.help().commitments.size == 1 }
        rest(900)
        screen.onNodeWithText(tr("mobile-meet-make-task")).performClick()
        until("it is a task") { r.help().commitments[0].made }
        screen.onNodeWithText("Qué va dónde").performClick()
        until("it is done") { r.help().agenda[0].done }
        rest(900)
        snap("meet-helped")
        close()
        rest(900)
        press("mobile-record-stop")
        until("its page opens") { phone.place is Place.Meeting }
        val at = phone.place as Place.Meeting
        val names = "{\"summary\":\"Las tomateras van al fondo.\",\"points\":[],\"decisions\":[],\"actions\":[],\"speakers\":[{\"label\":\"Hablante 2\",\"name\":\"Luis\",\"reason\":\"Marta le llama así\"}]}"
        runBlocking { withContext(app.calls) {
            listOf("Marta", "Hablante 2", "Marta", "Hablante 2").forEachIndexed { i, w -> nb.meetingSaidBy(at.page, at.block, i.toUInt(), w) }
            app.folio.quillUse("fake", null, "fake-say:$names", null)
        } }
        screen.runOnUiThread { phone.quill.look(); phone.goBack() }
        rest(900)
        screen.runOnUiThread { phone.go(at) }
        rest(1200)
        snap("meet-quiet")
        screen.onNodeWithText(tr("mobile-meet-sum")).performClick()
        until("there is a guess") { runBlocking { withContext(app.calls) { nb.meetingHints(at.page, at.block).size == 1 } } }
        rest(1500)
        snap("meet-talk")
        screen.onNode(androidx.compose.ui.test.hasScrollToIndexAction()).performScrollToNode(androidx.compose.ui.test.hasText(tr("meet-page-accept")))
        rest()
        snap("meet-hint")
        screen.onNodeWithText(tr("meet-page-accept")).performClick()
        until("it is Luis") { runBlocking { withContext(app.calls) { nb.meetingTalk(at.page, at.block).any { it.speaker == "Luis" } } } }
        press("meet-page-ph-search")
        rest()
        screen.onAllNodesWithContentDescription(tr("meet-page-ph-search")).onLast().performTextInput("QUIEN")
        rest()
        snap("meet-search")
        screen.onNodeWithText("Falta decidir quién riega en agosto.").performTouchInput { longClick() }
        rest(900)
        snap("meet-turn")
        close()
        rest(900)
        press("meet-page-ph-search")
        rest(900)
        press("mobile-more")
        rest()
        snap("meet-menu")
        screen.onNodeWithText(tr("meet-page-export")).performClick()
        rest(900)
        snap("meet-export")
        close()
        rest(900)
        press("mobile-more")
        rest()
        screen.onNodeWithText(tr("meet-page-trim-menu")).performClick()
        rest(900)
        snap("meet-cut")
        close()
        rest(900)
        screen.onNode(androidx.compose.ui.test.hasScrollToIndexAction()).performScrollToIndex(0)
        rest()
        screen.onNodeWithText(tr("meet-page-add-marker")).performClick()
        rest(900)
        snap("meet-marker")
        screen.onNodeWithText(tr("common-save")).performClick()
        until("one more") { runBlocking { withContext(app.calls) { nb.meeting(at.page, at.block).marks.size == 2 } } }
        screen.runOnUiThread { phone.home(); phone.section = 3 }
        rest(1200)
        snap("meet-filters")
        screen.onNodeWithText(tr("meet-hub-person")).performClick()
        rest(900)
        snap("meet-person")
        screen.onNodeWithText("Luis").performClick()
        rest(900)
        assertEquals(1, screen.onAllNodesWithText("El huerto en agosto").fetchSemanticsNodes().size)
        screen.onNode(androidx.compose.ui.test.hasSetTextAction()).performTextInput("tejado"); screen.mainClock.advanceTimeBy(400)
        until("none has it") { screen.onAllNodesWithText(tr("meet-page-no-hits")).fetchSemanticsNodes().size == 1 }
        screen.runOnUiThread { phone.go(Place.Ears) }
        rest(1200)
        snap("meet-keep")
    }

    /** Where the others are in the text, with and without its marks. */
    @Test
    fun cursors() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        assertEquals(listOf(0, 2, 2, 3, 4, 4, 5, 6), listOf(0, 2, 4, 5, 6, 8, 9, 11).map { shownOffset("a **bc** é", "a bc é", it) })
        val (nb, p) = runBlocking { withContext(app.calls) {
            val nb = app.folio.createNotebook("Casa")
            val p = nb.createPage(null, "Compra")
            nb.add(p, null, "paragraph", "Leche, **pan de pueblo** y café para toda la semana", null, java.util.UUID.randomUUID().toString())
            nb to p
        } }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(p)) }
        rest(1500)
        val l = phone.page!!.lines.first { it.text.startsWith("Leche") }
        phone.people.faces = listOf(Face("Leo", 1u, p, l.id, 12u), Face("Nora", 2u, p, l.id, 52u))
        rest(400)
        snap("cursors")
        screen.runOnUiThread { phone.page!!.focus = l.id }
        rest(400)
        snap("cursors-write")
    }

    /** Colour, size, what others wrote, and what is kept when Folio fails. */
    @Test
    fun about() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun close() = screen.onAllNodes(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(androidx.compose.ui.semantics.SemanticsActions.Dismiss)).onLast().performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.Dismiss)
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { fill(it) } } }
        fell(app.filesDir.path, system(), android.util.Log.getStackTraceString(IllegalStateException("prueba")))
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Settings) }
        rest(1500)
        screen.onNodeWithContentDescription(tr("data-prefs-accent-own")).performScrollTo()
        snap("look")
        screen.onNodeWithContentDescription(tr("data-prefs-accent-own")).performClick()
        rest(900)
        snap("look-own")
        close()
        rest(900)
        screen.runOnUiThread { phone.likes.accent("#c2410c"); phone.go(Place.About) }
        rest(1200)
        snap("about")
        screen.onNodeWithText(tr("data-crash-latest")).performClick()
        rest(900)
        snap("about-fall")
        assertEquals(true, runBlocking { withContext(app.calls) { app.folio.falls().last!!.text } }.contains("IllegalStateException"))
        close()
        rest(900)
        screen.onNodeWithText(tr("shell-about-licenses")).performClick()
        rest(2500)
        snap("licenses")
        screen.onNode(androidx.compose.ui.test.hasSetTextAction()).performTextInput("sqlcipher")
        rest()
        screen.onAllNodesWithText("SQLCipher").onFirst().performClick()
        rest(1500)
        snap("license")
        close()
        rest(900)
        // Everything larger, screens made again.
        phone.likes.size("large")
        screen.activityRule.scenario.recreate()
        rest(1500)
        snap("large")
    }

    /** A web, a file, and what is taken from the canvas and put again. */
    @Test
    fun boardCards() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val block = UUID.randomUUID().toString()
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { nb -> nb to nb.createPage(null, "Bocetos").also { nb.add(it, null, "canvas", "", null, block) } } } }
        val paper = java.io.File(app.cacheDir, "Presupuesto.pdf").apply { writeBytes(ByteArray(48_000)) }
        runBlocking { withContext(app.calls) {
            nb.canvasDo(page, block, CanvasAct.AddLink("web", "https://ejemplo.org/reformas", -160f, -140f))
            nb.canvasFile(page, block, "paper", paper.path, 160f, -140f)
            nb.canvasDo(page, block, CanvasAct.Add("note", "text", "Pedir **dos** presupuestos", 0f, 90f, null))
        } }
        fun cards() = runBlocking { withContext(app.calls) { nb.canvas(page, block).nodes } }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Canvas(page, block, true)) }
        rest(1500)
        fun board(v: android.view.View): BoardView? = v as? BoardView ?: (v as? android.view.ViewGroup)?.let { g -> (0 until g.childCount).firstNotNullOfOrNull { board(g.getChildAt(it)) } }
        val view = board(screen.activity.window.decorView)!!
        press("mobile-canvas-pick"); rest(300)
        screen.runOnUiThread { view.fit() }; rest(600)
        snap("canvas-cards")
        screen.runOnUiThread { view.onChoose(setOf("paper", "note")) }; rest(400)
        press("mobile-copy"); rest(600)
        press("mobile-done"); rest(300)
        press("mobile-canvas-add"); rest(500)
        snap("canvas-add-more")
        screen.onNodeWithText(tr("common-paste")).performClick(); rest(800)
        assertEquals(5, cards().size)
        press("common-cut"); rest(800)
        assertEquals(3, cards().size)
        press("mobile-canvas-add"); rest(500)
        screen.onNodeWithText(tr("views-canvas-kind-link")).performClick(); rest(600)
        snap("canvas-link")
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
        // A card, chosen as soon as it is there: taken by the middle, moved; pulled by its corner, made larger.
        fun look() = runBlocking { withContext(app.calls) { nb.canvas(page, block) } }
        press("mobile-canvas-add"); rest(900); snap("canvas-add")
        screen.onNodeWithText(tr("mobile-canvas-ellipse")).performClick()
        rest(1200)
        val v = board(screen.activity.window.decorView)!!
        val (cx, cy) = v.width / 2f to v.height / 2f
        val was = look().nodes.single()
        touch(MotionEvent.TOOL_TYPE_FINGER) { Triple(cx + 200 * it, cy + 260 * it, 1f) }
        val moved = look().nodes.single()
        assertEquals(true, moved.x > was.x + 20 && moved.y > was.y + 20 && moved.width == was.width)
        snap("canvas-chosen")
        val half = v.width / 2f to v.height / 2f
        val k = 200 / (moved.x - was.x)
        val corner = half.first + 200 + moved.width * k / 2 to half.second + 260 + moved.height * k / 2
        touch(MotionEvent.TOOL_TYPE_FINGER) { Triple(corner.first + 120 * it, corner.second + 60 * it, 1f) }
        look().nodes.single().let { assertEquals(true, it.width > moved.width + 10 && it.height > moved.height + 5 && kotlin.math.abs(it.x - moved.x) < .1) }
        press("mobile-canvas-colors"); rest(900); snap("canvas-colors")
        screen.onNodeWithText(tr("mobile-canvas-custom")).performClick(); rest(700); snap("canvas-custom")
        screen.onNodeWithText(tr("mobile-done")).performClick()
        rest(1200)
        assertEquals(false, look().nodes.single().dark == null)
        press("mobile-canvas-full"); rest(900); snap("canvas-full")
        press("mobile-canvas-full-exit"); rest(600)
        press("mobile-canvas-remove"); rest(900)
        assertEquals(0, look().nodes.size)
        // Everything, with a rectangle around it.
        press("mobile-canvas-pick"); rest()
        touch(MotionEvent.TOOL_TYPE_FINGER) { Triple(5 + (v.width - 10) * it, 5 + (v.height - 10) * it, 1f) }
        press("mobile-canvas-remove"); rest(900)
        assertEquals(0, look().inks.size)
        press("mobile-undo"); rest(900)
        assertEquals(4, look().inks.size)
        screen.runOnUiThread { phone.goBack(); phone.go(Place.Page(page)) }
        rest(1500)
        snap("drawing-page")
        // Opened again, all of it is seen.
        screen.runOnUiThread { phone.go(Place.Canvas(page, block, true)) }
        rest(1500)
        snap("drawing-again")
    }

    /** The cards of a canvas: turned with the finger, together, locked, with an arrow and from a template. */
    @Test
    fun cards() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val block = UUID.randomUUID().toString()
        val (nb, page) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").let { nb -> nb to nb.createPage(null, "Bocetos").also { nb.add(it, null, "canvas", "", null, block) } } } }
        fun look() = runBlocking { withContext(app.calls) { nb.canvas(page, block) } }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Canvas(page, block, true)) }
        rest(1500)
        fun board(v: android.view.View): BoardView? = v as? BoardView ?: (v as? android.view.ViewGroup)?.let { g -> (0 until g.childCount).firstNotNullOfOrNull { board(g.getChildAt(it)) } }
        val v = board(screen.activity.window.decorView)!!
        val at = IntArray(2).also { v.getLocationInWindow(it) }
        fun finger(way: (Float) -> Pair<Float, Float>) {
            val t0 = android.os.SystemClock.uptimeMillis()
            for (i in 0..21) {
                val (x, y) = way(minOf(i / 20f, 1f))
                screen.runOnUiThread { screen.activity.dispatchTouchEvent(MotionEvent.obtain(t0, t0 + i * 16, if (i == 0) 0 else if (i == 21) 1 else 2, at[0] + x, at[1] + y, 0)) }
            }
            rest(900)
        }
        press("mobile-canvas-add"); rest(900)
        screen.onNodeWithText(tr("mobile-canvas-ellipse")).performClick()
        rest(1200)
        // Its scale, from how far it goes with the finger.
        val (cx, cy) = v.width / 2f to v.height / 2f
        val was = look().nodes.single()
        finger { cx + 100 * it to cy }
        val n = look().nodes.single()
        val k = 100 / (n.x - was.x)
        val dp = v.resources.displayMetrics.density
        val up = n.height * k / 2 + 30 * dp
        snap("cards-one")
        finger { t -> (t * 1.5708f).let { cx + 100 + up * kotlin.math.sin(it) to cy - up * kotlin.math.cos(it) } }
        assertEquals(90f, look().nodes.single().turned, 3f)
        press("mobile-canvas-turn"); rest(900)
        assertEquals(135f, look().nodes.single().turned, 3f)
        snap("cards-turned")
        screen.onAllNodesWithContentDescription(tr("views-canvas-lock")).onFirst().performScrollTo().performClick(); rest(900)
        assertEquals(true, look().nodes.single().locked)
        screen.onAllNodesWithContentDescription(tr("views-canvas-unlock")).onFirst().performScrollTo().performClick(); rest(900)
        press("mobile-canvas-remove"); rest(900)
        press("mobile-canvas-add"); rest(900)
        screen.onNodeWithText(tr("views-canvas-templates")).performClick(); rest(900)
        snap("cards-templates")
        screen.onNodeWithText(tr("views-canvas-tpl-flowchart")).performClick(); rest(1500)
        assertEquals(true, look().nodes.size > 2 && look().lines.isNotEmpty())
        press("views-canvas-group"); rest(900)
        assertEquals(1, look().nodes.map { it.group }.distinct().size)
        snap("cards-group")
        press("views-canvas-ungroup"); rest(900)
        assertEquals(true, look().nodes.all { it.group == null })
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

    /** What a page has besides words: files, tables, databases and what is drawn from a source. */
    @Test
    fun things() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun until(what: String, f: () -> Boolean) { repeat(100) { if (f()) return; rest(200) }; throw AssertionError(what) }
        val nb = with { app.folio.createNotebook("Casa").also { fill(it) } }
        val page = with { nb.createPage(null, "Riego") }
        val plan = java.io.File(app.cacheDir, "Plano del huerto.pdf").apply { writeText("%PDF-1.7") }
        with {
            fun add(kind: String, id: String) = nb.add(page, nb.page(page).rows.last().id, kind, "", null, id)
            nb.addFile(page, null, plan.path, "file")
            add("table", "grid")
            listOf("Bancal", "Litros", "Tomates", "2,5", "Calabacines al fondo", "4").forEachIndexed { i, t -> if (i / 2 < nb.grid(page, "grid").rows.size) nb.gridWrite(page, "grid", (i / 2).toUInt(), (i % 2).toUInt(), "", t) }
            add("equation", "sum")
            nb.writeText(page, "sum", "", "V = \\sum_{i=1}^{n} \\frac{a_i \\cdot h}{2}")
            add("mermaid", "flow")
            nb.writeText(page, "flow", "", "graph LR; Pozo-->Bomba; Bomba-->Tomates; Bomba-->Calabacines")
            add("database", "data")
            for ((t, st) in listOf("Comprar goteros" to "Hecho", "Montar la bomba" to "En curso", "Probar la presión" to "Pendiente")) nb.dataAct(page, "data", DataAct.AddRow(t, "p_status", st, null))
        }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)) }
        rest(4000)
        snap("things-page")
        // A cell, the next one, and a row more.
        screen.onNodeWithText("Tomates").performClick()
        rest()
        screen.onAllNodes(androidx.compose.ui.test.isFocused()).onFirst().performTextInput(" cherry")
        screen.onAllNodesWithText(tr("mobile-grid-row")).onFirst().performClick()
        rest(1500)
        assertEquals(listOf("Tomates cherry", ""), with { nb.grid(page, "grid") }.rows.let { r -> listOf(r[1][0], r[2][0]) })
        snap("things-cell")
        screen.runOnUiThread { phone.page!!.inside = false; phone.go(Place.Data(page, "data", true)) }
        rest(1500)
        snap("things-table")
        screen.onNodeWithText("Tablero").performClick()
        rest(1500)
        snap("things-board")
        screen.onNodeWithText("Montar la bomba").performClick()
        rest(1500)
        snap("things-row")
        screen.onAllNodesWithText("Hecho").onLast().performClick()
        until("it is done") { with { nb.data(page, "data", null, "") }.rows.first { it.title == "Montar la bomba" }.cells[1].raw == "Hecho" }
        screen.runOnUiThread { phone.goBack(); phone.page!!.asked = "sum" }
        rest(2500)
        snap("things-source")
    }

    /** Two databases that point at each other, a map, a form, and the page of a row. */
    @Test
    fun related() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun close() = screen.onAllNodes(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(androidx.compose.ui.semantics.SemanticsActions.Dismiss)).onLast().performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.Dismiss)
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with { nb.createPage(null, "Trabajo") }
        fun act(b: String, a: DataAct) = with { nb.dataAct(page, b, a) }
        fun data(b: String) = with { nb.data(page, b, null, "") }
        fun prop(b: String, name: String) = data(b).props.first { it.name == name }.id
        for (b in listOf("clients", "tasks")) with { nb.add(page, nb.page(page).rows.last().id, "database", "", null, b) }
        act("clients", DataAct.Name("Clientes")); act("tasks", DataAct.Name("Tareas"))
        for (n in listOf("Panadería Sol", "Taller Ríos")) act("clients", DataAct.AddRow(n, null, "", null))
        for ((n, k) in listOf("Cliente" to "relation", "Quién" to "person", "Sitio" to "place", "Cuándo" to "date", "Horas" to "number")) act("tasks", DataAct.AddProp(n, k))
        val client = prop("tasks", "Cliente")
        val clients = with { nb.dataTables(page, "tasks") }.first { it.name.contains("Clientes") }
        with { nb.dataRelate(page, "tasks", client, clients.id); nb.dataBoth(page, "tasks", client, true) }
        val at = with { nb.dataRelated(page, "tasks", client) }
        assertEquals(listOf("Panadería Sol", "Taller Ríos"), at.map { it.name })
        listOf(Triple("Pintar la fachada", "Valencia", "Ana Prado"), Triple("Pedir presupuesto", "Madrid", "Luis Gil"), Triple("Revisar contrato", "Lisboa", "Ana Prado")).forEachIndexed { i, (n, city, who) ->
            act("tasks", DataAct.AddRow(n, null, "", null))
            val row = data("tasks").rows.last().id
            act("tasks", DataAct.Many(row, client, listOf(at[i % 2].id)))
            act("tasks", DataAct.Many(row, prop("tasks", "Quién"), listOf(who)))
            act("tasks", DataAct.Text(row, prop("tasks", "Sitio"), dataPlaces(city)[1].id))
            act("tasks", DataAct.Text(row, prop("tasks", "Cuándo"), dataWhenRaw(DataWhen("2027-03-0${i + 1}", "09:30", "2027-03-0${i + 3}", "14:00"))))
            act("tasks", DataAct.Text(row, prop("tasks", "Horas"), "${i + 2}"))
        }
        // The other side says it too, and what they add up to.
        val back = data("clients").props.last { it.kind == "relation" }.id
        assertEquals(2, data("clients").rows[0].cells.first { it.links.isNotEmpty() }.links.size)
        act("clients", DataAct.AddProp("En total", "rollup"))
        act("clients", DataAct.Sums(prop("clients", "En total"), back, prop("tasks", "Horas"), "sum"))
        assertEquals("6", data("clients").rows[0].cells.last().text)
        val row = data("tasks").rows[0].id
        val own = with { nb.dataPage(page, "tasks", row) }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)) }
        rest(3000)
        snap("related-page")
        screen.runOnUiThread { phone.go(Place.Page(own)) }
        rest(3000)
        snap("related-row")
        screen.onNodeWithText("Panadería Sol").assertExists()
        act("tasks", DataAct.AddView("form"))
        act("tasks", DataAct.AddView("map"))
        screen.runOnUiThread { phone.go(Place.Data(page, "tasks", true)) }
        rest(3000)
        snap("related-map")
        assertEquals(3, data("tasks").pins.size)
        screen.onNodeWithText(data("tasks").views.first { it.kind == "form" }.name).performScrollTo().performClick()
        rest(2000)
        snap("related-form")
        screen.onNodeWithText(tr("editor-db-ui-form-edit")).performScrollTo().performClick()
        rest(1500)
        snap("related-form-edit")
        val table = data("tasks").views.first { it.kind == "table" }
        screen.onNodeWithText(table.name).performScrollTo().performClick()
        rest(1500)
        snap("related-table")
        screen.onNodeWithText("Pedir presupuesto").performClick()
        rest(1500)
        snap("related-sheet")
        close()
    }

    /** A chart: in its page, whole, touched, and set up in other ways. */
    @Test
    fun chart() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun until(what: String, f: () -> Boolean) { repeat(100) { if (f()) return; rest(200) }; throw AssertionError(what) }
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with { nb.createPage(null, "Cuentas de casa") }
        with { nb.add(page, nb.page(page).rows.last().id, "chart", "", null, "data") }
        fun act(a: DataAct) = with { nb.dataAct(page, "data", a) }
        fun data() = with { nb.data(page, "data", null, "") }
        val (_, tag, amount) = data().props.map { it.id }
        act(DataAct.Unit(amount, "€"))
        for ((t, k, n) in listOf(Triple("Alquiler", "Casa", "620"), Triple("Supermercado", "Comida", "214,5"), Triple("Luz y agua", "Casa", "96,2"), Triple("Cena", "Ocio", "48"), Triple("Abono de tren", "Transporte", "40"))) {
            act(DataAct.AddRow(t, null, "", null))
            val row = data().rows.last().id
            act(DataAct.Text(row, tag, k))
            act(DataAct.Text(row, amount, n))
        }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)) }
        rest(4000)
        snap("chart-page")
        val shown = androidx.compose.ui.test.hasContentDescription("Casa", substring = true)
        screen.onNode(shown).performClick()
        rest(2500)
        snap("chart-whole")
        // The biggest one is on the right of the top.
        screen.onNode(shown).performTouchInput { click(androidx.compose.ui.geometry.Offset(centerX + 70.dp.toPx(), centerY)) }
        rest(1500)
        snap("chart-rows")
        screen.onNodeWithText("Alquiler").assertExists()
        screen.onNodeWithText("Alquiler").performClick()
        rest(1500)
        screen.onAllNodesWithText("620", substring = true).onFirst().assertExists()
        screen.runOnUiThread { phone.goBack(); phone.go(Place.Data(page, "data", true)) }
        rest(2000)
        screen.onNodeWithText(tr("editor-db-ui-chart-options")).performClick()
        rest(1500)
        snap("chart-options")
        screen.onNodeWithText(tr("editor-db-chart-column")).performClick()
        val ring = data().view
        until("it is of columns") { with { nb.dataChartOptions(page, "data", ring, 0xFF5E7A2Eu, false) }.options.first { it.what == "kind" }.now == "column" }
        rest(1500)
        snap("chart-column")
    }

    /** A database seen in every way, filtered, put in order, and with a file and a formula. */
    @Test
    fun database() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        fun until(what: String, f: () -> Boolean) { repeat(100) { if (f()) return; rest(200) }; throw AssertionError(what) }
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with { nb.createPage(null, "Riego") }
        val today = java.time.LocalDate.now()
        fun act(a: DataAct) = with { nb.dataAct(page, "data", a) }
        fun close() = screen.onAllNodes(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(androidx.compose.ui.semantics.SemanticsActions.Dismiss)).onLast().performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.Dismiss)
        fun data() = with { nb.data(page, "data", null, "") }
        with { nb.add(page, nb.page(page).rows.last().id, "database", "", null, "data") }
        act(DataAct.AddProp("Acaba", "date"))
        act(DataAct.AddProp("Fotos", "files"))
        act(DataAct.AddProp("En grande", "formula"))
        val ids = data().props.associate { it.name to it.id }
        val date = data().props.first { it.kind == "date" }.id
        act(DataAct.Formula(ids["En grande"]!!, "upper(Nombre)"))
        listOf(Triple("Comprar goteros", 0L, 2L), Triple("Montar la bomba", 1L, 6L), Triple("Probar la presión", 6L, 6L), Triple("Regar", -1L, -1L)).forEachIndexed { i, (t, a, b) ->
            act(DataAct.AddRow(t, "p_status", listOf("Hecho", "En curso", "Pendiente", "Pendiente")[i], null))
            val row = data().rows.last().id
            if (t != "Regar") { act(DataAct.Text(row, date, "${today.plusDays(a)}")); act(DataAct.Text(row, ids["Acaba"]!!, "${today.plusDays(b)}")) }
        }
        val shot = java.io.File(app.cacheDir, "Bomba.png").apply { android.graphics.Bitmap.createBitmap(300, 200, android.graphics.Bitmap.Config.ARGB_8888).also { it.eraseColor(0xFF6E8F5A.toInt()); outputStream().use { o -> it.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, o) } } }
        with { nb.dataFile(page, "data", nb.data(page, "data", null, "").rows[1].id, ids["Fotos"]!!, shot.path) }
        assertEquals("Bomba.png", data().rows[1].cells.first { it.files.isNotEmpty() }.files[0].name)
        for (k in listOf("gallery", "timeline")) act(DataAct.AddView(k))
        act(DataAct.Look(data().view, DataPart.END, ids["Acaba"]))
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)); phone.go(Place.Data(page, "data", true)) }
        rest(3000)
        snap("data-timeline")
        screen.onNodeWithText(tr("editor-db-ui-view")).performClick()
        rest(1500)
        snap("data-view")
        screen.onAllNodesWithText(tr("editor-db-zoom-day")).onLast().performScrollTo().performClick()
        until("the scale is that of the days") { data().look.zoom == "day" }
        close()
        rest(1500)
        snap("data-days")
        screen.onNodeWithText("Calendario").performClick()
        rest(1500)
        snap("data-calendar")
        screen.onNodeWithText("Galería").performScrollTo().performClick()
        rest(2000)
        snap("data-gallery")
        screen.onNodeWithText("Montar la bomba").performClick()
        rest(1500)
        snap("data-row")
        close()
        rest(1000)
        // Those to be done, and nothing else.
        screen.onNodeWithText(tr("editor-db-ui-filter")).performClick()
        rest(1000)
        screen.onNodeWithText(tr("editor-db-ui-add-filter")).performClick()
        rest(1000)
        screen.onAllNodesWithText("Nombre").onLast().performClick()
        rest(1000)
        screen.onAllNodesWithText("Estado").onLast().performClick()
        rest(1000)
        screen.onAllNodesWithText("Pendiente").onLast().performClick()
        val gallery = data().views.first { it.kind == "gallery" }.id
        until("the filter is there") { with { nb.data(page, "data", gallery, "") }.rows.size == 2 }
        rest(1000)
        snap("data-filter")
        close()
        rest(1000)
        screen.onNodeWithText(tr("editor-db-ui-properties"), substring = true).performClick()
        rest(1000)
        snap("data-props")
        screen.onAllNodesWithText("En grande").onLast().performClick()
        rest(1500)
        snap("data-formula")
        close()
        rest(1000)
        screen.onNodeWithText("Tabla").performScrollTo().performClick()
        rest(1500)
        snap("data-table")
        // By their state, one group folded, and how many there are.
        val table = data().views.first { it.kind == "table" }.id
        act(DataAct.Look(table, DataPart.ROWS, "p_status"))
        act(DataAct.Total(table, data().props[0].id, "count"))
        act(DataAct.Look(gallery, DataPart.ROWS, "p_status"))
        act(DataAct.Card(gallery, "large"))
        act(DataAct.Name("Riego de verano"))
        val all = with { nb.data(page, "data", table, "") }
        assertEquals(listOf("Riego de verano", all.rows.size.toString()), listOf(all.title, all.totals.single().value))
        act(DataAct.Fold(table, all.groups.first { it.rows.isNotEmpty() }.key))
        assertTrue(with { nb.data(page, "data", table, "") }.groups.any { it.folded })
        screen.runOnUiThread { phone.goBack(); phone.go(Place.Data(page, "data", true)) }
        rest(2000)
        screen.onNodeWithText("Tabla").performScrollTo().performClick()
        rest(1500)
        snap("data-groups")
        screen.onNodeWithText(tr("editor-db-ui-view")).performClick()
        rest(1500)
        snap("data-groups-view")
        close()
        rest(1000)
        screen.onNodeWithText("Galería").performScrollTo().performClick()
        rest(1500)
        snap("data-gallery-groups")
        screen.runOnUiThread { phone.goBack() }
        rest(2000)
        snap("data-in-page")
        // A panel, with one more view, and one of them wider.
        act(DataAct.AddView("dashboard"))
        assertEquals("dashboard", data().kind)
        act(DataAct.AddTile(data().view, "gallery"))
        assertEquals(4, data().tiles.sumOf { it.all.size })
        val ring = data().tiles[0].all[1].view.id
        act(DataAct.Widen(ring, 6u))
        assertEquals(6u, with { nb.data(page, "data", ring, "") }.wide)
        rest(2000)
        snap("data-panel-in-page")
        screen.runOnUiThread { phone.go(Place.Data(page, "data", true)) }
        rest(2500)
        snap("data-panel")
        screen.onAllNodesWithText(with { nb.data(page, "data", ring, "") }.name).onLast().performClick()
        rest(2000)
        snap("data-panel-one")
        screen.onNodeWithText(tr("editor-db-ui-view")).performClick()
        rest(1500)
        snap("data-panel-one-view")
    }

    /** What is under a callout is in its box, and what is written after it too, until an empty line. */
    @Test
    fun callouts() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with { nb.createPage(null, "Avisos") }
        with {
            var last: String? = null
            for ((i, b) in listOf(Triple("callout", "Antes de empezar", 0), Triple("paragraph", "Hay que cortar el agua.", 1), Triple("bullet", "La llave de paso", 1), Triple("bullet", "El programador", 1), Triple("callout", "Un aviso dentro", 1), Triple("paragraph", "Más adentro.", 2), Triple("paragraph", "Fuera otra vez.", 0), Triple("callout", "Uno solo", 0), Triple("paragraph", "El final.", 0)).withIndex()) {
                nb.add(page, last, b.first, b.second, null, "k$i")
                if (b.third > 0) nb.indent(page, "k$i", b.third)
                last = "k$i"
            }
        }
        screen.runOnUiThread { phone.opened(nb); phone.goTo(nb.id(), page) }
        rest(2000)
        for (t in listOf("light", "dark")) {
            theme = "$t-"
            screen.runOnUiThread { phone.likes.theme(t) }
            rest(1000)
            snap("callouts")
        }
        theme = ""
        assertEquals(listOf(0, 1, 1, 1, 1, 2, 0), with { nb.page(page) }.rows.filter { it.id.startsWith("k") }.take(7).map { it.depth.toInt() })
    }

    /** How a page was: seen, compared, named and restored; and what joins it to the others. */
    @Test
    fun past() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with { nb.createPage(null, "Riego del huerto") }
        with {
            val first = nb.page(page).rows.last()
            nb.writeText(page, first.id, first.text, "Regar por la mañana, cada tres días.")
            nb.add(page, null, "bullet", "Comprar goteros", null, "a")
            nb.add(page, null, "bullet", "Montar la bomba", null, "b")
            nb.add(page, null, "bullet", "Pedir presupuesto", null, "c")
            nb.saveVersion(page, "Antes de la visita")
            nb.writeText(page, "a", "Comprar goteros", "Comprar doce goteros")
            nb.deleteBlock(page, "c")
            nb.add(page, "b", "bullet", "Probar la presión", null, "d")
            val other = nb.createPage(null, "Compras")
            nb.add(other, null, "paragraph", "Lo de [@x](folio://open/$page) va primero", null, "l")
            val third = nb.createPage(null, "Diario")
            nb.add(third, null, "paragraph", "Hoy he pensado en el riego del huerto otra vez", null, "m")
            nb.add(page, null, "paragraph", "Está en [@Compras](folio://open/$other) y en [@Nada](folio://open/${UUID.randomUUID()})", null, "n")
        }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)) }
        rest(3000)
        screen.runOnUiThread { phone.page!!.panel = true }
        rest(1200)
        screen.onNodeWithContentDescription(tr("mobile-links")).performClick()
        rest(1500)
        snap("past-links")
        screen.onNodeWithText(tr("views-links-link")).performClick()
        rest(1500)
        assertEquals(2, with { nb.ties(page) }.here.size)
        screen.onNodeWithContentDescription(tr("mobile-history")).performClick()
        rest(1500)
        snap("past-list")
        screen.onNodeWithText("Antes de la visita", substring = true).performClick()
        rest(1500)
        snap("past-version")
        screen.onNodeWithText(tr("mobile-history-to-now")).performClick()
        rest(1500)
        screen.onNodeWithContentDescription(tr("views-history-next-change")).performClick()
        rest(1200)
        snap("past-changes")
        screen.onNodeWithText(tr("mobile-history-restore")).performClick()
        rest(2000)
        assertEquals("Pedir presupuesto", with { nb.page(page) }.rows.first { it.id == "c" }.text)
    }

    /** Columns and the template button: written in their sheet, and pressed. */
    @Test
    fun inner() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        val nb = with { app.folio.createNotebook("Casa") }
        val page = with { nb.createPage(null, "Decidir el riego") }
        fun act(b: String, a: InnerAct) = nb.innerAct(page, b, a)
        with {
            nb.add(page, null, "column_list", "", null, "cols")
            for ((i, t) in listOf("A favor" to "Ahorra agua", "En contra" to "Cuesta montarlo").withIndex()) {
                val b = nb.inside(page, "cols").lists[i][0].id
                act("cols", InnerAct.Write(i.toUInt(), b, "", t.first)); act("cols", InnerAct.Kind(i.toUInt(), b, "h3"))
                act("cols", InnerAct.Add(i.toUInt(), b, "x$i", "bullet")); act("cols", InnerAct.Write(i.toUInt(), "x$i", "", t.second))
            }
            nb.add(page, null, "template_button", "", null, "tpl")
            act("tpl", InnerAct.Label("Visita al huerto"))
            nb.add(page, null, "paragraph", "Final", null, "end")
        }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)) }
        rest(3500)
        screen.onNodeWithText("Visita al huerto").performClick()
        rest(1500)
        assertEquals(listOf("template_button", "paragraph", "paragraph"), with { nb.page(page) }.rows.map { it.kind }.takeLast(3))
        snap("inner-page")
        screen.onNodeWithText("Ahorra agua").performClick()
        rest(2000)
        // An Enter goes on with the list.
        screen.onNode(androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.hasText("Ahorra agua")).performTextReplacement("Ahorra agua\nY tiempo")
        rest(2500)
        snap("inner-sheet")
        assertEquals(listOf("A favor", "Ahorra agua", "Y tiempo"), with { nb.inside(page, "cols") }.lists[0].map { it.text })
        // Any block goes in a column, and it is asked for from its sheet.
        screen.onNodeWithText(tr("mobile-insert")).performClick()
        rest(1500)
        screen.onAllNodesWithText(tr("shell-ext-cmd-chart-label")).onFirst().performClick()
        repeat(60) { if (with { nb.inside(page, "cols") }.lists[0].last().kind == "database") return@repeat; rest(200) }
        assertEquals("database", with { nb.inside(page, "cols") }.lists[0].last().kind)
        screen.runOnUiThread { phone.goBack() }
        rest(2500)
        snap("inner-chart")
    }

    /** What joins the pages of a notebook. */
    @Test
    fun graph() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        val nb = with { app.folio.createNotebook("Casa") }
        val ids = with {
            fun link(a: String, b: String) = nb.add(a, null, "paragraph", "ver [@x](folio://open/$b)", null, UUID.randomUUID().toString())
            val tops = listOf("Huerto", "Cocina", "Viajes").map { nb.createPage(null, it) }
            val under = listOf("Riego", "Semillas", "Compost", "Calendario de siembra", "Pan de masa madre", "Conservas", "Caldos", "Lisboa", "Maletas").mapIndexed { i, t -> nb.createPage(tops[if (i < 4) 0 else if (i < 7) 1 else 2], t) }
            for ((a, b) in listOf(0 to 1, 0 to 3, 1 to 3, 2 to 0, 2 to 1, 4 to 5, 5 to 6, 5 to 1, 7 to 8, 3 to 7)) link(under[a], under[b])
            nb.createPage(null, "Suelta")
            under
        }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(ids[0])) }
        rest(3000)
        screen.runOnUiThread { phone.go(Place.Graph) }
        rest(3000)
        snap("graph-all")
        // Touched where it is drawn: its page, with a card.
        val look = with { nb.graph(null, 0u, true, false, 1f) }
        assertEquals(false, look.spots.any { it.title == "Suelta" })
        // The one of the left edge, whose name is in the drawing: found by trying where it can be.
        press("mobile-graph-look")
        rest(1200)
        press("views-graph-include-orphans")
        rest(1500)
        snap("graph-look")
        screen.onAllNodes(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(androidx.compose.ui.semantics.SemanticsActions.Dismiss)).onLast().performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.Dismiss)
        rest(1000)
        screen.onNodeWithText("Viajes").performClick()
        screen.onNodeWithContentDescription(tr("mobile-search")).performClick()
        rest(800)
        screen.onNode(androidx.compose.ui.test.hasSetTextAction()).performTextReplacement("CON")
        rest(2000)
        screen.onNodeWithText(trOf("views-graph-matches", mapOf("count" to "1"))).assertExists()
        snap("graph-find")
    }

    /** The board of a page: a card held down goes to another column, a column is changed, and all a task has. */
    @Test
    fun kanban() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun <T> with(f: () -> T): T = runBlocking { withContext(app.calls) { f() } }
        val nb = with { app.folio.createNotebook("Casa").also { fill(it) } }
        val page = with { nb.createPage(null, "Riego") }
        val day = LocalDate.now().toString()
        fun act(a: KanbanAct) = nb.kanbanAct(page, "board", day, a)
        fun look() = with { nb.kanban(page, "board", day) }
        with {
            nb.add(page, null, "kanban", "", null, "board")
            for (t in listOf("Comprar goteros", "Medir el bancal", "Pintar la caseta")) act(KanbanAct.Add("todo", t))
            act(KanbanAct.Add("in_progress", "Montar la bomba"))
            val c = nb.kanban(page, "board", day).lanes[0].cards[0].block
            nb.planTask(page, c, day)
            nb.setPriority(page, c, "high")
            for (a in listOf(TaskAct.AddTag("huerto"), TaskAct.AddStep("Mirar precios"), TaskAct.AddStep("Pedirlos"), TaskAct.TickStep(0u, "Mirar precios"), TaskAct.Assign("Ana"))) nb.taskAct(page, c, a)
        }
        screen.runOnUiThread { phone.opened(nb); phone.go(Place.Page(page)) }
        rest(3500)
        snap("kanban-page")
        screen.runOnUiThread { phone.go(Place.Kanban(page, "board", true)) }
        rest(2000)
        snap("kanban-board")
        // Held down and taken to the next column, below its only card.
        val from = screen.onNodeWithText("Pintar la caseta")
        val to = screen.onNodeWithText("Montar la bomba")
        val by = to.fetchSemanticsNode().boundsInRoot.let { t -> from.fetchSemanticsNode().boundsInRoot.let { f -> androidx.compose.ui.geometry.Offset(t.center.x - f.center.x, t.bottom + 40 - f.center.y) } }
        from.performTouchInput { down(center); advanceEventTime(800); repeat(10) { moveBy(by / 10f) } }
        rest(700)
        snap("kanban-held")
        from.performTouchInput { up() }
        rest(1500)
        assertEquals(listOf("Montar la bomba", "Pintar la caseta"), look().lanes[1].cards.map { it.title })
        screen.onNodeWithText(look().lanes[0].name).performClick()
        rest(1500)
        snap("kanban-column")
        press("mobile-kanban-more")
        rest(1500)
        assertEquals(1u, look().lanes[0].limit)
        screen.runOnUiThread { phone.goBack(); phone.go(Place.Kanban(page, "board", true)) }
        rest(2000)
        screen.onNodeWithText("Comprar goteros").performClick()
        rest(2500)
        snap("kanban-tapped")
        // Its steps are there: it is the sheet of the task.
        screen.onNodeWithText("Pedirlos").assertExists()
        snap("kanban-task")
        // What it is about, with blocks.
        screen.onNodeWithContentDescription(tr("mobile-format")).performScrollTo().performClick()
        rest(1500)
        screen.onNodeWithText(tr("editor-blocks-comp-add-block")).assertExists()
        val fields = screen.onAllNodes(androidx.compose.ui.test.hasSetTextAction())
        fields[fields.fetchSemanticsNodes().size - 1].performTextInput("De los de 4 litros por hora.")
        rest(1500)
        snap("kanban-about")
    }

    /** The six widgets: each one as it was asked to be, what is ticked in them, and nothing of a notebook with a password. */
    @Test
    fun widget() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val today = LocalDate.now()
        fun <T> core(f: suspend () -> T): T = runBlocking { withContext(app.calls) { f() } }
        lateinit var list: String
        lateinit var board: String
        lateinit var work: Notebook
        core {
            work = app.folio.createNotebook("Trabajo")
            work.catchTask("Enviar el informe trimestral hoy a las 17:00", "$today", null)
            work.catchTask("Preparar la demo mañana", "$today", null)
            val p = work.createPage(null, "Lanzamiento")
            board = UUID.randomUUID().toString().also { work.add(p, null, "kanban", "", null, it) }
            for (t in listOf("Diseñar el icono", "Escribir las notas")) work.add(p, null, "task", t, null, UUID.randomUUID().toString())
        }
        val diary = core { app.folio.createLocked("Diario", UUID.randomUUID().toString()).notebook.also { it.catchTask("Un secreto hoy", "$today", null) } }
        val home = core { app.folio.createNotebook("Casa").also { fill(it) } }
        core {
            list = home.createPage(null, "Lista de la compra")
            for ((k, t) in listOf("h2" to "Mercado", "todo" to "Tomates", "todo" to "Pan de **centeno**", "todo" to "Café", "paragraph" to "Para el sábado, y lo que falte de la cena con Marta y Luis.")) home.add(list, home.page(list).rows.lastOrNull()?.id, k, t, null, UUID.randomUUID().toString())
            val own = home.calendars().firstOrNull { it.own }?.id ?: home.putCalendar(null, "Familia", "info").let { home.calendars().first { it.own }.id }
            home.addEvent(EventDraft(own, "Comida con los abuelos", "", "", "$today", 840u, "$today", 960u, false, null, emptyList()))
            home.addEvent(EventDraft(own, "Revisión del coche", "", "", "${today.plusDays(1)}", 600u, "${today.plusDays(1)}", 660u, false, null, emptyList()))
        }
        val system = android.appwidget.AppWidgetManager.getInstance(app)
        val widgets = org.robolectric.Shadows.shadowOf(system)
        fun texts(v: android.view.View): List<String> = if (v.visibility != android.view.View.VISIBLE) emptyList() else if (v is android.widget.TextView) listOf("${v.text}") else (v as? android.view.ViewGroup)?.let { g -> (0 until g.childCount).flatMap { texts(g.getChildAt(it)) } }.orEmpty()
        fun saw(id: Int) = texts(widgets.getViewFor(id))
        fun draw(id: Int, name: String, w: Int, h: Int) {
            val d = app.resources.displayMetrics.density
            screen.runOnUiThread {
                val v = widgets.getViewFor(id)
                v.findViewById<android.view.View>(R.id.rows)?.forceLayout()
                v.forceLayout()
                v.measure(android.view.View.MeasureSpec.makeMeasureSpec((w * d).toInt(), android.view.View.MeasureSpec.EXACTLY), android.view.View.MeasureSpec.makeMeasureSpec((h * d).toInt(), android.view.View.MeasureSpec.EXACTLY))
                v.layout(0, 0, v.measuredWidth, v.measuredHeight)
                val m = (12 * d).toInt()
                val b = Bitmap.createBitmap(v.width + 2 * m, v.height + 2 * m, Bitmap.Config.ARGB_8888)
                // As over a photograph.
                val c = Canvas(b)
                c.drawPaint(android.graphics.Paint().apply { shader = android.graphics.LinearGradient(0f, 0f, b.width.toFloat(), b.height.toFloat(), 0xFF6E8FA8.toInt(), 0xFFC79A6B.toInt(), android.graphics.Shader.TileMode.CLAMP) })
                c.translate(m.toFloat(), m.toFloat())
                v.draw(c)
                File(System.getProperty("folio.pictures")!!).apply { mkdirs() }.resolve("$name.png").outputStream().use { b.compress(Bitmap.CompressFormat.PNG, 100, it) }
            }
        }
        fun size(id: Int, w: Int, h: Int) = system.updateAppWidgetOptions(id, android.os.Bundle().apply { putInt(android.appwidget.AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, w); putInt(android.appwidget.AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, h) })
        fun put(k: Kind, layout: Int, w: Int, h: Int) = widgets.createWidget(k.of, layout).also { size(it, w, h) }
        fun wish(id: Int, w: Wish) { app.widgets.wish(id, w); core { app.widgets.fill() }; rest() }
        fun file(n: Notebook) = File(app.noBackupFilesDir, "widgets/${n.id()}.json")
        // Robolectric does not carry the touch of a widget to its `PendingIntent`: it is sent as the row has it.
        fun tick(n: Notebook, page: String, words: String, done: Boolean = true) {
            val row = core { n.page(page).rows.first { it.text.startsWith(words) } }
            Ticked(n.id(), page, row.id, row.kind == "task", done).into(app).send()
            rest(3000)
        }

        // One from before they could be chosen: the open notebook, today and what is late.
        screen.runOnUiThread { phone.opened(home) }
        val tasks = put(Kind.Tasks, R.layout.today, 372, 290)
        rest(2500)
        assertEquals(true, saw(tasks).containsAll(listOf("Hoy", "Casa", "Enviar el informe", "Regar las macetas", "Llamar al dentista", "23:50")))
        assertEquals(false, "Reservar el tren" in saw(tasks) || file(work).exists())
        draw(tasks, "widget-tasks", 372, 290)
        // Of the open one: the screens know it too.
        val t = phone.open.first { it.text == "Regar las macetas" }
        tick(home, t.page, "Regar las macetas")
        repeat(40) { if (phone.done.none { it.block == t.block }) rest(200) }
        assertEquals(false, "Regar las macetas" in saw(tasks))
        assertEquals(true, phone.done.any { it.block == t.block })
        // It is told of the notebook with a password only how many, wherever it is.
        core { app.widgets.write(diary) }
        wish(tasks, Wish(Wish.ALL, "week", look = "light"))
        core { app.widgets.write(diary) }
        rest()
        assertEquals(true, saw(tasks).containsAll(listOf("Próximos días", "Todas las libretas", "Enviar el informe trimestral", "Trabajo", "Casa", "Reservar el tren")))
        assertEquals(true, "$today" in file(diary).readText() && "secreto" !in file(diary).readText())
        size(tasks, 372, 420); app.widgets.draw(); rest()
        assertEquals("${saw(tasks)}", true, "Diario · 1 tarea" in saw(tasks) && saw(tasks).none { "secreto" in it })
        draw(tasks, "widget-tasks-all-light", 372, 420)
        // Ticked in one that is not the open one: it is kept there, and the open one goes on being the open one.
        tick(work, core { work.tasks(false, "$today").first { it.text == "Enviar el informe trimestral" }.page }, "Enviar el informe trimestral")
        assertEquals(listOf("Preparar la demo"), core { app.folio.aside(work.id())!!.use { n -> n.tasks(false, "$today").filter { it.due != null }.map { it.text } } })
        assertEquals("Casa" to "Casa", phone.notebook!!.name() to core { app.folio.notebooksHere().first().name })
        assertEquals(false, "Enviar el informe trimestral" in saw(tasks))
        // A board, and the notebook alone with a password.
        wish(tasks, Wish(work.id(), "board", core { work.boards().first().page }, board, "clear"))
        assertEquals("${saw(tasks)}", true, saw(tasks).containsAll(listOf("Lanzamiento", "Trabajo", "Diseñar el icono")))
        draw(tasks, "widget-board-clear", 372, 290)
        wish(tasks, Wish(diary.id()))
        core { app.widgets.write(diary) }
        assertEquals(true, "1 tarea" in saw(tasks))
        // What no widget uses is not left written.
        assertEquals(false, file(work).exists() || file(home).exists())

        val page = put(Kind.Page, R.layout.w_page, 372, 290)
        wish(page, Wish(home.id(), page = list))
        assertEquals("${saw(page)}", true, saw(page).containsAll(listOf("Lista de la compra", "Mercado", "Tomates", "Pan de centeno")))
        tick(home, list, "Tomates")
        assertEquals(listOf("Tomates"), core { home.page(list).rows.filter { it.done }.map { it.text } })
        draw(page, "widget-page", 372, 290)
        tick(home, list, "Tomates", false)
        assertEquals(0, core { home.page(list).rows.count { it.done } })
        wish(page, Wish(home.id(), page = list, look = "light"))
        draw(page, "widget-page-light", 372, 290)

        val agenda = put(Kind.Agenda, R.layout.today, 372, 330)
        wish(agenda, Wish())
        assertEquals("${saw(agenda)}", true, saw(agenda).containsAll(listOf("Comida con los abuelos", "14:00", "Mañana", "Revisión del coche", "1 evento · 2 tareas")))
        draw(agenda, "widget-agenda", 372, 330)
        wish(agenda, Wish(Wish.ALL, look = "light"))
        draw(agenda, "widget-agenda-light", 372, 330)

        val full = put(Kind.Full, R.layout.w_full, 380, 640)
        for (l in listOf("dark", "light")) {
            wish(full, Wish(look = l))
            draw(full, "widget-full-$l", 380, 640)
            for ((k, layout, name) in listOf(Triple(Kind.Quill, R.layout.w_quill, "quill"), Triple(Kind.Make, R.layout.w_make, "make"))) {
                val id = put(k, layout, 372, 92)
                wish(id, Wish(look = l))
                draw(id, "widget-$name-$l", 372, 92)
            }
        }
        assertEquals("${saw(full)}", true, saw(full).containsAll(listOf("Hoy tienes 2 tareas y 1 evento.", "Agenda", "Comida con los abuelos", "Pregunta a Quill…", "Dictar")))
        size(full, 380, 340); app.widgets.draw(); rest()
        draw(full, "widget-full-small", 380, 340)
        size(tasks, 200, 110); wish(tasks, Wish())
        draw(tasks, "widget-tasks-small", 200, 110)
        // Taken away with their notebook, and what was asked of them with them.
        core { app.widgets.forget(home.id()) }
        assertEquals(false, file(home).exists())
        app.widgets.dropped(intArrayOf(page))
        assertEquals(Wish(), app.widgets.wish(page))
    }

    /** What the widgets open. */
    @Test
    fun doors() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val (work, home) = runBlocking { withContext(app.calls) { app.folio.createNotebook("Trabajo") to app.folio.createNotebook("Casa").also { fill(it) } } }
        screen.runOnUiThread { phone.opened(home) }
        rest(1500)
        fun ask(what: String, into: String? = null) { screen.runOnUiThread { phone.ask(what, null, into) }; rest(1500) }
        ask(MainActivity.TASK)
        assertEquals(true, phone.catching)
        screen.runOnUiThread { phone.catching = false }
        ask(MainActivity.RECORD)
        assertEquals(true, phone.meeting != null)
        screen.runOnUiThread { phone.meeting = null }
        ask(MainActivity.EVENT)
        assertEquals(false to 2, phone.making to phone.section)
        snap("door-event")
        screen.runOnUiThread { phone.goBack() }
        ask(MainActivity.DICTATE)
        // No voice here: it is written.
        snap("door-dictate")
        screen.onAllNodesWithContentDescription(tr("mobile-widget-dictated")).onFirst().performTextInput("Comprar pilas")
        rest()
        press("mobile-done")
        rest()
        assertEquals("Comprar pilas", phone.sent?.text)
        snap("door-dictate-where")
        screen.runOnUiThread { phone.sent = null }
        ask(MainActivity.ASK)
        assertEquals(true, phone.quill.open)
        val photo = java.io.ByteArrayOutputStream().also { Bitmap.createBitmap(3000, 2000, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF7D9A72.toInt()) }.compress(Bitmap.CompressFormat.JPEG, 90, it) }.toByteArray()
        assertEquals(1536, smaller(photo)!!.let { android.graphics.BitmapFactory.decodeByteArray(it, 0, it.size).width })
        screen.runOnUiThread { phone.quill.hide() }
        rest()
        // Asked of another notebook, that is the one that is opened.
        ask(MainActivity.TASK, work.id())
        repeat(40) { if (!phone.catching) rest(200) }
        assertEquals("Trabajo" to true, phone.notebook?.name() to phone.catching)
    }

    /** «Página de Folio»: the three steps, and what Android is asked for. */
    @Test
    fun folioPage() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val home = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa") } }
        val system = org.robolectric.Shadows.shadowOf(android.appwidget.AppWidgetManager.getInstance(app))
        screen.runOnUiThread { phone.opened(home); phone.go(Place.Settings) }
        for (can in listOf(false, true)) {
            system.setRequestPinAppWidgetSupported(can)
            rest(1000)
            screen.onAllNodesWithText(tr("mobile-folio-page")).onFirst().performScrollTo().performClick()
            rest(1500)
            snap(if (can) "folio-page" else "folio-page-hand")
            screen.onAllNodesWithText(tr("mobile-folio-page-add")).assertCountEquals(if (can) 1 else 0)
            if (!can) { screen.runOnUiThread { phone.goBack() }; rest(); screen.runOnUiThread { phone.go(Place.Settings) } }
        }
        screen.onNodeWithText(tr("mobile-folio-page-add")).performClick()
        rest(1500)
        screen.onAllNodesWithText(tr("mobile-folio-page-add")).assertCountEquals(0)
    }

    /** How a widget is, chosen in its window. */
    @Test
    fun wishes() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val home = runBlocking { withContext(app.calls) {
            app.folio.createNotebook("Trabajo").let { n -> n.add(n.createPage(null, "Lanzamiento"), null, "kanban", "", null, UUID.randomUUID().toString()) }
            app.folio.createLocked("Diario", UUID.randomUUID().toString())
            app.folio.createNotebook("Casa").also { fill(it) }
        } }
        screen.runOnUiThread { phone.opened(home) }
        rest(1000)
        val widgets = org.robolectric.Shadows.shadowOf(android.appwidget.AppWidgetManager.getInstance(app))
        fun shown(k: Kind, layout: Int, name: String, f: () -> Unit): Int {
            val id = widgets.createWidget(k.of, layout)
            androidx.test.core.app.ActivityScenario.launchActivityForResult<WidgetActivity>(android.content.Intent(app, WidgetActivity::class.java).putExtra(android.appwidget.AppWidgetManager.EXTRA_APPWIDGET_ID, id)).use {
                rest(2000)
                f()
                snap(name)
                screen.onAllNodesWithText(tr("mobile-done")).onLast().performClick()
                rest(1500)
                assertEquals(android.app.Activity.RESULT_OK, it.result.resultCode)
            }
            return id
        }
        fun tap(what: String) {
            repeat(40) { if (screen.onAllNodesWithText(what).fetchSemanticsNodes(false).isEmpty()) rest(200) }
            screen.onAllNodesWithText(what).onLast().performClick()
            rest()
        }
        val a = shown(Kind.Tasks, R.layout.today, "wishes-tasks") { tap(tr("mobile-widget-all")); tap(tr("mobile-widget-seven")); tap(tr("mobile-theme-light")) }
        assertEquals(Wish(Wish.ALL, "week", look = "light"), app.widgets.wish(a))
        val b = shown(Kind.Tasks, R.layout.today, "wishes-board") { tap("Trabajo"); tap(tr("mobile-widget-a-board")); tap("Lanzamiento") }
        assertEquals("board", app.widgets.wish(b).what)
        assertEquals(true, app.widgets.wish(b).block.isNotEmpty())
        val c = shown(Kind.Page, R.layout.w_page, "wishes-page") { screen.onAllNodesWithText("Diario").assertCountEquals(0); tap("Huerto") }
        assertEquals(home.id(), app.widgets.wish(c).notebook)
        assertEquals(Wish(), app.widgets.wish(widgets.createWidget(Kind.Agenda.of, R.layout.today)))
        theme = "light-"
        screen.runOnUiThread { app.likes.theme("light") }
        shown(Kind.Full, R.layout.w_full, "wishes-full") { tap("Diario") }
    }

    /** The calendar with everything it does, and where a task goes. */
    @Test
    fun calendar() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        val day = LocalDate.now()
        val nb = runBlocking { withContext(app.calls) {
            app.folio.createNotebook("Casa").also { n ->
                fill(n)
                val (a, b) = n.calendars().map { it.id }
                fun put(c: String, title: String, from: Int, to: Int, on: LocalDate = day, notes: String = "", place: String = "", all: Boolean = false, rule: String? = null, last: LocalDate = on) =
                    n.addEvent(EventDraft(c, title, place, notes, "$on", from.toUInt(), "$last", to.toUInt(), all, rule, listOf(10u)))
                put(a, "Cumpleaños de Lucía", 0, 0, all = true)
                put(a, "Mercado de San Fernando", 600, 690, place = "Con Álex")
                put(b, "Revisión del trimestre", 630, 750, notes = "Temas: cuentas y calendario.\nhttps://teams.microsoft.com/l/meetup-join/abc")
                put(b, "Reunión de equipo", 990, 1035, rule = "FREQ=WEEKLY")
                put(a, "Escapada", 0, 0, day.plusDays(9), all = true, last = day.plusDays(11))
            }
        } }
        screen.runOnUiThread { phone.opened(nb) }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest() }
        fun texts(t: String) = screen.onAllNodesWithText(t)
        fun on(d: LocalDate) = phone.events.filter { it.day == "$d" }.map { it.title }
        rest(1500)
        for (t in listOf("dark", "light")) {
            theme = "$t-"
            ui { phone.likes.theme(t); phone.section = 0 }
            snap("20-next")
            ui { phone.section = 2; phone.see(day) }
            rest(1200)
            snap("21-day")
        }
        theme = "dark-"
        ui { phone.likes.theme("dark") }
        press("mobile-event-new")
        rest()
        val title = androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.hasContentDescription(tr("cal-sheet-title-placeholder"))
        screen.onNode(title).performTextInput("Dentista")
        snap("22-new")
        texts(tr("mobile-event-keep")).onFirst().performClick()
        rest(1500)
        // (at eleven at night it is tomorrow's)
        assertEquals(1, (on(day) + on(day.plusDays(1))).count { it == "Dentista" })
        assertEquals(true, phone.events.first { it.title == "Dentista" }.let { LocalDate.parse(it.day).atTime(it.minute.toInt() / 60, 0) }.isAfter(java.time.LocalDateTime.now()))
        ui { phone.see(day) }
        rest(1200)
        // One late at night does not stay under the edge.
        val late = EventDraft(phone.calendars.first().id, "Tren nocturno", "", "", "$day", 1380u, "$day", 1430u, false, null, emptyList())
        ui { phone.kept = late; phone.change { addEvent(late) } }
        rest(1200)
        texts("Tren nocturno").onFirst().assertIsDisplayed()
        ui { phone.kept = late.copy(minute = 600u) }
        rest(800)
        texts("Revisión del trimestre").onFirst().performTouchInput { click(androidx.compose.ui.geometry.Offset(60f, 25f)) }
        snap("23-event")
        texts(tr("mobile-edit")).onFirst().performClick()
        rest()
        texts(tr("cal-sheet-rep-none")).onFirst().performClick()
        snap("24-edit")
        texts(tr("mobile-cancel")).onFirst().performClick()
        rest()
        // One of those that repeat.
        ui { phone.see(day.plusDays(7)) }
        rest(1200)
        texts("Reunión de equipo").onFirst().performClick()
        rest()
        texts(tr("mobile-delete")).onFirst().performClick()
        snap("25-reach")
        texts(tr("mobile-reach-one")).onFirst().performClick()
        rest(1500)
        assertEquals(0, on(day.plusDays(7)).size)
        assertEquals(1, on(day.plusDays(14)).size)
        ui { phone.see(day.plusDays(9)) }
        screen.onNode(androidx.compose.ui.test.SemanticsMatcher("month") { n -> n.config.getOrNull(androidx.compose.ui.semantics.SemanticsActions.OnClick)?.label == tr("mobile-cal-month") }).performClick()
        rest()
        snap("26-month")
        press("mobile-calendars")
        snap("27-calendars")
        texts("Trabajo").onFirst().performClick()
        snap("28-calendar")
        texts(tr("mobile-cancel")).onFirst().performClick()
        rest()
        ui { phone.change { showCalendar(calendars()[1].id, false) } }
        rest(1200)
        assertEquals(false, "Reunión de equipo" in on(day))
        // Held down, it goes to another time.
        ui { phone.see(day) }
        rest(1200)
        // (at night the day opens far above it)
        texts("Mercado de San Fernando").onFirst().performScrollTo()
        rest(600)
        texts("Mercado de San Fernando").onFirst().performTouchInput { down(center); advanceEventTime(900); repeat(8) { moveBy(androidx.compose.ui.geometry.Offset(0f, 20f)); advanceEventTime(16) }; up() }
        rest(1500)
        val moved = runBlocking { withContext(app.calls) { nb.events("$day", "${day.plusDays(1)}").first { it.title == "Mercado de San Fernando" } } }
        assertEquals("${moved.minute}", true, moved.minute > 600u && moved.endMinute - moved.minute == 90u)
        // A task goes where it is said, and the next one too.
        ui { phone.section = 1; phone.catching = true }
        rest()
        texts(tr("mobile-inbox")).onLast().performClick()
        rest()
        texts("Viaje a Lisboa").onLast().performClick()
        screen.onNode(androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.hasContentDescription(tr("mobile-new-task"))).performTextInput("Cambiar dinero hoy")
        snap("29-into")
        texts(tr("mobile-keep-task")).onFirst().performClick()
        rest(1500)
        assertEquals("Viaje a Lisboa", phone.open.first { it.text == "Cambiar dinero" }.pageTitle)
    }

    /** The phone's own calendars, as its other apps give them. */
    class Agendas : android.content.ContentProvider() {
        override fun onCreate() = true
        override fun query(uri: android.net.Uri, what: Array<String>?, sel: String?, args: Array<String>?, order: String?) = android.database.MatrixCursor(what).apply {
            when (uri.pathSegments.first()) {
                "calendars" -> { addRow(arrayOf<Any?>("1", "Peña", "vera@ejemplo.es", 0xFFFF2968.toInt())); addRow(arrayOf<Any?>("2", "Festivos", "Festivos", 0xFF63DA38.toInt())) }
                "attendees" -> if (args!![0] == "1") addRow(arrayOf<Any?>(7L, "Ada", null))
                "instances" -> if (args!![0] == "1") {
                    val now = LocalDate.now().atTime(21, 0).atZone(java.time.ZoneId.systemDefault()).toInstant().toEpochMilli()
                    for (i in 0..2) addRow(arrayOf<Any?>(7L, now + i * 7 * 86_400_000L, now + i * 7 * 86_400_000L + 5_400_000, "Cena de la peña", "", "Bar Sol", 0, 1))
                    addRow(arrayOf<Any?>(8L, now, now, "Anulada", "", "", 0, 2))
                }
            }
        }
        override fun getType(uri: android.net.Uri) = null
        override fun insert(uri: android.net.Uri, v: android.content.ContentValues?) = null
        override fun delete(uri: android.net.Uri, s: String?, a: Array<String>?) = 0
        override fun update(uri: android.net.Uri, v: android.content.ContentValues?, s: String?, a: Array<String>?) = 0
    }

    @Test
    fun diary() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        org.robolectric.Robolectric.buildContentProvider(Agendas::class.java).create("com.android.calendar")
        org.robolectric.Shadows.shadowOf(app).grantPermissions(Diary.MAY)
        rest(2000)
        val day = LocalDate.now()
        val nb = runBlocking { withContext(app.calls) {
            app.folio.createNotebook("Casa").also { n ->
                fill(n)
                val (a, b) = n.calendars().map { it.id }
                fun put(c: String, title: String, from: Int, to: Int, on: LocalDate, all: Boolean = false, last: LocalDate = on) = n.addEvent(EventDraft(c, title, "", "", "$on", from.toUInt(), "$last", to.toUInt(), all, null, emptyList()))
                put(a, "Mercado de San Fernando", 600, 690, day)
                put(b, "Reunión de equipo", 990, 1035, day.plusDays(1))
                put(a, "Escapada", 0, 0, day.plusDays(9), true, day.plusDays(11))
            }
        } }
        screen.runOnUiThread { phone.opened(nb) }
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest() }
        fun texts(t: String) = screen.onAllNodesWithText(t)
        rest(1500)
        ui { phone.likes.theme("dark"); phone.section = 2 }
        rest(1000)
        press("mobile-calendars")
        texts(tr("mobile-cal-system")).onLast().performClick()
        rest(1000)
        screen.onAllNodesWithContentDescription("Peña").onLast().performClick()
        rest(1200)
        snap("90-device")
        assertEquals(3, runBlocking { withContext(app.calls) { nb.events("$day", "${day.plusDays(30)}").count { it.title == "Cena de la peña" } } })
        assertEquals(false, phone.events.any { it.title == "Anulada" })
        repeat(2) { screen.onAllNodes(androidx.compose.ui.test.SemanticsMatcher.keyIsDefined(androidx.compose.ui.semantics.SemanticsActions.Dismiss)).onLast().performSemanticsAction(androidx.compose.ui.semantics.SemanticsActions.Dismiss); rest(800) }
        press("cal-view-agenda")
        rest(800)
        for (t in listOf("dark", "light")) { theme = "$t-"; ui { phone.likes.theme(t) }; snap("91-agenda") }
        theme = "dark-"
        ui { phone.likes.theme("dark") }
        press("mobile-event-new")
        rest()
        texts(tr("cal-sheet-rep-none")).onFirst().performClick()
        rest()
        texts(tr("cal-sheet-custom")).onFirst().performClick()
        rest()
        texts(tr("cal-sheet-unit-month-one").replaceFirstChar(Char::uppercase)).onLast().performClick()
        rest()
        screen.onAllNodesWithContentDescription(tr("cal-sheet-every") + " +").onLast().performClick()
        texts(tr("cal-sheet-end-after")).onLast().performClick()
        rest()
        snap("92-repeat")
        texts(tr("mobile-done")).onLast().performClick()
        rest()
        snap("93-repeated")
        texts(tr("mobile-cancel")).onFirst().performClick()
        rest()
        ui { phone.palette = true }
        rest()
        screen.onNode(androidx.compose.ui.test.hasSetTextAction() and androidx.compose.ui.test.hasContentDescription(tr("mobile-search"))).performTextInput("peña")
        screen.mainClock.advanceTimeBy(400)
        rest(1500)
        snap("94-found")
        assertEquals(1, runBlocking { withContext(app.calls) { nb.findEvents("peña").size } })
        // (in the agenda behind, and in what was found)
        assertEquals(true, texts(tr("shell-home-legend-events")).fetchSemanticsNodes().size == 2)
        texts("Cena de la peña").onLast().performClick()
        rest(1000)
        assertEquals(false, phone.palette)
        assertEquals(2, phone.section)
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
            ui { phone.palette = false; phone.catching = true }
            snap("06-catch")
            ui { phone.catching = false; phone.go(Place.Page(trip)) }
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

    /** A tablet, a foldable and a window of DeX: the window grows and shrinks, and the page and its cursor are still there. */
    @Test
    fun wide() {
        val app = screen.activity.application as FolioPhone
        val phone = ViewModelProvider(screen.activity)[Phone::class.java]
        rest(2000)
        fun ui(f: () -> Unit) { screen.runOnUiThread(f); rest() }
        fun until(what: String, f: () -> Boolean) { repeat(60) { if (f()) return; rest(200) }; throw AssertionError(what) }
        fun window(w: Int, h: Int) {
            org.robolectric.RuntimeEnvironment.setQualifiers("+w${w}dp-h${h}dp-keysexposed-qwerty")
            screen.runOnUiThread {
                val a = screen.activity
                val c = android.content.res.Configuration(a.application.resources.configuration)
                @Suppress("DEPRECATION") a.resources.updateConfiguration(c, a.application.resources.displayMetrics)
                a.onConfigurationChanged(c)
                val d = a.window.decorView
                d.dispatchConfigurationChanged(c)
                val k = a.resources.displayMetrics.density
                val (x, y) = (w * k).toInt() to (h * k).toInt()
                d.measure(android.view.View.MeasureSpec.makeMeasureSpec(x, android.view.View.MeasureSpec.EXACTLY), android.view.View.MeasureSpec.makeMeasureSpec(y, android.view.View.MeasureSpec.EXACTLY))
                d.layout(0, 0, x, y)
            }
            rest(900)
        }
        lateinit var garden: String
        lateinit var trip: String
        val nb = runBlocking { withContext(app.calls) { app.folio.createNotebook("Casa").also { n -> fill(n).let { garden = it.first; trip = it.second } } } }
        ui { phone.opened(nb) }
        rest(1500)
        assertEquals(Shape.Phone, phone.shape)
        window(1280, 800)
        assertEquals(Shape.Side, phone.shape)
        snap("wide-home")
        // The columns, side by side.
        val aside = runBlocking { withContext(app.calls) {
            nb.createPage(null, "Gastos del huerto").also { p ->
                nb.add(p, null, "column_list", "", null, "cols")
                val b = nb.inside(p, "cols").lists[0][0].id
                nb.innerAct(p, "cols", InnerAct.Write(0u, b, "", "Lo que falta por comprar antes de la primavera"))
                nb.innerAct(p, "cols", InnerAct.Widths(listOf(.35f, .65f)))
                nb.add(p, "cols", "table", "", null, "grid"); nb.intoColumn(p, "cols", 1u, "grid")
                nb.add(p, "cols", "paragraph", "Debajo de las columnas", null, "after")
            }
        } }
        ui { phone.go(Place.Page(aside)) }
        rest(3000)
        snap("wide-columns")
        ui { phone.shutTab(aside) }
        rest(1500)
        ui { phone.section = 1 }
        snap("wide-tasks")
        ui { phone.section = 2 }
        snap("wide-calendar")
        ui { phone.section = 3 }
        snap("wide-meetings")
        ui { phone.go(Place.Page(trip)); phone.elsewhere = true; phone.go(Place.Page(garden)) }
        until("its text") { phone.page?.lines?.isNotEmpty() == true }
        assertEquals(listOf(trip, garden), phone.tabs.toList())
        snap("wide-page")
        press("mobile-outline")
        rest(900)
        assertTrue(phone.likes.panel)
        snap("wide-panel")

        // Another app lets words go between two blocks, and then a page of the tree.
        val state = phone.page!!
        val root = (screen.onAllNodes(isRoot()).fetchSemanticsNodes().first().root as ViewRootForTest).view
        fun drop(x: Float, y: Float, clip: android.content.ClipData, local: Any?) {
            for (a in listOf(android.view.DragEvent.ACTION_DRAG_STARTED, android.view.DragEvent.ACTION_DRAG_ENTERED, android.view.DragEvent.ACTION_DRAG_LOCATION, android.view.DragEvent.ACTION_DROP, android.view.DragEvent.ACTION_DRAG_ENDED)) {
                screen.runOnUiThread { root.dispatchDragEvent(org.robolectric.shadows.DragEventBuilder.newBuilder().setAction(a).setX(x).setY(y).setClipDescription(clip.description).setClipData(clip).setLocalState(local).setResult(true).build()) }
                if (a == android.view.DragEvent.ACTION_DRAG_LOCATION) snap("wide-drop")
            }
            rest(1200)
        }
        val at = screen.onAllNodesWithText("Calabacines").onFirst().fetchSemanticsNode().boundsInRoot
        drop(at.left + 40, at.bottom - 4, android.content.ClipData.newPlainText("", "Pimientos del *Bierzo*"), null)
        fun after(t: String) = state.lines.indexOfFirst { it.text == t }.let { state.lines[it + 1].text }
        until("what was dropped") { state.lines.any { it.text.startsWith("Pimientos") } }
        assertEquals("Pimientos del *Bierzo*", after("Calabacines"))
        drop(at.left + 40, at.bottom - 4, android.content.ClipData.newPlainText("", "x"), Carried(phone.tree.first { it.id == trip }))
        until("the link") { after("Calabacines").contains("folio://open/$trip") }
        // Blocks of the page, to another place of it.
        val herb = state.lines.first { it.text.startsWith("Albahaca") }.id
        drop(at.left + 40, at.bottom - 4, android.content.ClipData.newPlainText("", "x"), Carried(null, garden, listOf(herb)))
        until("the block moved") { after("Calabacines").startsWith("Albahaca") }
        // Taken from the tree, with the mouse or held: it is on its way, so its menu does not open.
        val row = { screen.onAllNodesWithText("Lecturas").onFirst() }
        row().performMouseInput { press(); moveBy(androidx.compose.ui.geometry.Offset(90f, 30f)); moveBy(androidx.compose.ui.geometry.Offset(90f, 30f)); release() }
        rest()
        row().performTouchInput { down(center); advanceEventTime(900); moveBy(androidx.compose.ui.geometry.Offset(0f, 2f)); moveBy(androidx.compose.ui.geometry.Offset(90f, 90f)); up() }
        rest()
        assertTrue(screen.onAllNodesWithText(tr("mobile-duplicate")).fetchSemanticsNodes().isEmpty())
        // Held and let go, its menu.
        row().performTouchInput { down(center); advanceEventTime(900); moveBy(androidx.compose.ui.geometry.Offset(0f, 2f)); up() }
        rest()
        assertTrue(screen.onAllNodesWithText(tr("mobile-duplicate")).fetchSemanticsNodes().isNotEmpty())
        screen.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).fetchSemanticsNodes().lastOrNull()?.let { n -> screen.runOnUiThread { n.config[SemanticsActions.Dismiss].action?.invoke() } }
        rest(900)
        // Outside the page, it is asked where it goes.
        drop(60f, 1500f, android.content.ClipData.newPlainText("", "Comprar semillas"), null)
        assertEquals("Comprar semillas", phone.sent?.text)
        ui { phone.sent = null }

        ui { phone.quill.show() }
        rest(900)
        snap("wide-quill")
        // Folded and opened again while it is being written.
        ui { phone.quill.hide() }
        val line = state.lines.first { it.text.startsWith("Calabacines") }
        ui { state.focus = line.id; line.field = line.field.copy(selection = androidx.compose.ui.text.TextRange(4)) }
        snap("wide-writing")
        for ((w, h) in listOf(832 to 748, 411 to 891, 1340 to 786)) {
            window(w, h)
            assertTrue(phone.page === state && state.focus == line.id && line.field.selection.start == 4)
            assertEquals("Calabacines", state.lines.first { it.id == line.id }.text)
        }
        ui { state.focus = null }
        ui { phone.palette = true }
        snap("wide-palette")
        ui { phone.palette = false }
        press("mobile-menu")
        rest()
        snap("wide-menu")
        screen.onAllNodesWithText(tr("mobile-settings")).onLast().performClick()
        rest()
        assertEquals(Place.Settings, phone.place)
        screen.onAllNodesWithText(tr("mobile-look")).onFirst().performClick()
        snap("wide-settings")
        ui { phone.go(Place.Graph) }
        snap("wide-graph")

        // Upright, or a foldable open: the icons, with the tree over the page.
        window(800, 1280)
        assertEquals(Shape.Rail, phone.shape)
        ui { phone.home() }
        ui { phone.section = 0 }
        snap("rail-home")
        ui { phone.go(Place.Page(garden)) }
        until("the page") { phone.page?.lines?.isNotEmpty() == true }
        snap("rail-page")
        press("mobile-history")
        rest(900)
        snap("rail-panel")
        ui { phone.page!!.panel = false; phone.showTree() }
        rest(900)
        snap("rail-tree")
        ui { phone.treeOpen = false; phone.quill.show() }
        rest(900)
        snap("rail-quill")
        ui { phone.quill.hide() }
        // The bar can be put away on a wide one too.
        ui { phone.likes.side(false) }
        window(1100, 700)
        snap("wide-narrow-side")
        ui { phone.likes.side(true); phone.likes.theme("light") }
        ui { phone.go(Place.Home) }
        snap("wide-light")
        ui { phone.go(Place.Page(garden)) }
        // Closing the tab that is seen shows the one beside.
        val here = (phone.place as Place.Page).id
        val other = phone.tabs.first { it != here }
        ui { phone.shutTab(here) }
        assertEquals(Place.Page(other), phone.place)
        ui { phone.shutTab(other) }
        assertEquals(Place.Home, phone.place)
        assertTrue(phone.tabs.isEmpty())
    }
}
