package app.folio.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.PersistableBundle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.folio.Lent
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.Said
import app.folio.core.Board
import app.folio.core.BoardLine
import app.folio.core.BoardNode
import app.folio.core.CanvasAct
import app.folio.core.Problem
import app.folio.core.canvasAddress
import app.folio.core.canvasTaken
import app.folio.core.canvasTemplates
import app.folio.core.tr
import app.folio.said
import java.io.File
import java.util.UUID
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val BLACK = "#000000"
/** Where the clipboard keeps what was taken from a canvas. */
private const val CLIP = "app.folio.canvas"
private val PICTURES = setOf("png", "jpg", "jpeg", "gif", "webp", "bmp")
private val MARKS = listOf("#FFEB3B", "#A5D6A7", "#90CAF9", "#F48FB1", "#FFCC80")
private val FILLS = listOf("#FFF9C4", "#C8E6C9", "#BBDEFB", "#E1BEE7", "#FFCCBC", "#FFFFFF")
private val THICK = listOf(1.5f, 2.5f, 5f)

/** The inks of the desktop: those of the theme (`ink_swatches` in `crates/app/src/canvas_ui.rs`). */
@Composable
private fun theme(): List<String> {
    val dark = colors.content.red < .5f
    return listOf(colors.accent, colors.danger, colors.info, Color(if (dark) 0xFFA9C06A else 0xFF5F7A2E), colors.warning, Color(if (dark) 0xFFB9A5E6 else 0xFF6B53B5)).map { hex(it.toArgb()) }
}

@Composable
private fun inks() = colors.let { c -> Inks(c.content.toArgb(), c.line.toArgb(), c.surface.toArgb(), c.lineStrong.toArgb(), c.muted.toArgb(), c.text.toArgb(), c.accent.toArgb(), c.content.red < .5f) }

/** The pictures of a canvas, as they come. */
@Composable
private fun pictures(phone: Phone, board: Board?): (String) -> Bitmap? {
    val had = remember { mutableStateMapOf<String, Bitmap>() }
    LaunchedEffect(board, phone.files) {
        for (h in (board?.nodes.orEmpty() + board?.frames.orEmpty()).mapNotNull { it.picture }.distinct()) if (h !in had) {
            withContext(phone.calls) { runCatching { phone.notebook?.picture(h) }.getOrNull()?.let(::decode) }?.let { had[h] = it.asAndroidBitmap() }
        }
    }
    // Read here, so that one that arrives is drawn.
    val now = had.toMap()
    return { now[it] }
}

/** A canvas in its page: seen whole, and opened when it is touched. */
@Composable
fun BoardCard(phone: Phone, page: PageState, block: String) {
    var board by remember { mutableStateOf<Board?>(null) }
    LaunchedEffect(block, page.edited, phone.files) { board = withContext(phone.calls) { runCatching { phone.notebook?.canvas(page.id, block) }.getOrNull() } ?: board }
    val shape = RoundedCornerShape(12.dp)
    val paints = inks()
    val pics = pictures(phone, board)
    val say = tr("mobile-canvas-open")
    Box(Modifier.padding(vertical = 6.dp).fillMaxWidth().height(210.dp).clip(shape).border(1.dp, colors.line, shape)) {
        AndroidView({ BoardView(it, true) }, Modifier.fillMaxSize()) { v -> v.paints = paints; v.picture = pics; board?.let(v::show) }
        if (board?.around?.isEmpty() == true) Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
            Glyph("pencil", null, size = 20.dp, tint = colors.faint)
            Text(tr("mobile-canvas-empty"), Modifier.padding(top = 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        }
        Box(Modifier.fillMaxSize().clickable(role = Role.Button) { phone.go(Place.Canvas(page.id, block, page.writable)) }.semantics { contentDescription = say })
    }
}

/** What is open over the canvas. */
private enum class On { Add, Page, Link, Words, Color, Thick, Line, Templates, More }

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun BoardScreen(phone: Phone, at: Place.Canvas) {
    val nb = phone.notebook ?: return
    val scope = rememberCoroutineScope()
    val likes = phone.likes
    var board by remember { mutableStateOf<Board?>(null) }
    var view by remember { mutableStateOf<BoardView?>(null) }
    var hold by rememberSaveable { mutableStateOf(if (at.writable) Hold.Pen else Hold.Hand) }
    var pen by rememberSaveable { mutableStateOf(BLACK) }
    var mark by rememberSaveable { mutableStateOf(MARKS[0]) }
    var thick by rememberSaveable { mutableFloatStateOf(THICK[1]) }
    var wide by rememberSaveable { mutableFloatStateOf(16f) }
    var full by rememberSaveable { mutableStateOf(false) }
    var on by remember { mutableStateOf<On?>(null) }
    var chosen by remember { mutableStateOf(emptySet<String>()) }
    // A card is waiting for the one it is joined to.
    var joining by remember { mutableStateOf<String?>(null) }
    var writing by remember { mutableStateOf<BoardNode?>(null) }
    // What was done here, and undone: nothing else of the page is undone from the canvas.
    var done by remember { mutableIntStateOf(0) }
    var undone by remember { mutableIntStateOf(0) }
    var going by remember { mutableIntStateOf(0) }

    suspend fun read() {
        val b = try { withContext(phone.calls) { nb.canvas(at.page, at.block) } } catch (e: Problem) { phone.notice = e.said; return phone.goBack() }
        // With something of ours still on its way, what was read is already old.
        if (going > 0) return
        board = b
        val there = (b.nodes + b.frames).map { it.id } + b.inks.map { it.id } + b.lines.map { it.id }
        chosen = chosen.filter { it in there }.toSet()
    }
    fun act(f: () -> Unit) {
        going++
        scope.launch {
            try { withContext(phone.calls) { f() } } catch (e: Problem) { phone.notice = e.said } finally { going-- }
            if (going == 0) read()
        }
    }
    fun step(f: () -> Unit) { done++; undone = 0; act(f) }
    fun make(a: CanvasAct) = step { nb.canvasDo(at.page, at.block, a).let { ids -> scope.launch { if (a !is CanvasAct.Join) chosen = ids.toSet() } } }
    fun middle() = view?.middle() ?: (0f to 0f)
    fun put(kind: String, text: String = "") {
        val (x, y) = middle()
        hold = Hold.Pick
        make(CanvasAct.Add(UUID.randomUUID().toString(), kind, text, x, y, null))
    }
    fun undo() { done--; undone++; act { nb.undo(at.page) } }
    fun redo() { undone--; done++; act { nb.redo(at.page) } }
    fun card(id: String?) = board?.let { b -> (b.nodes + b.frames).firstOrNull { it.id == id } }
    val say0 = tr("mobile-canvas-join-hint")
    fun picture(bytes: ByteArray, name: String) {
        val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
        val k = 320f / maxOf(o.outWidth, o.outHeight, 1)
        val (x, y) = middle()
        val id = UUID.randomUUID().toString()
        hold = Hold.Pick
        step { nb.canvasPicture(at.page, at.block, id, bytes, name, x, y, maxOf(o.outWidth * k, 40f), maxOf(o.outHeight * k, 40f)); scope.launch { chosen = setOf(id) } }
    }
    val c = LocalContext.current
    val clips = remember { c.getSystemService(ClipboardManager::class.java) }
    val file = file(phone) { f ->
        // A picture is seen; the rest is a card that opens it.
        if (f.extension.lowercase() in PICTURES) picture(f.readBytes(), f.name)
        else {
            val (x, y) = middle()
            val id = UUID.randomUUID().toString()
            hold = Hold.Pick
            step { nb.canvasFile(at.page, at.block, id, f.path, x, y); scope.launch { chosen = setOf(id) } }
        }
    }
    val unseen = tr("views-canvas-err-preview")
    fun ask(id: String) = scope.launch {
        val said = withContext(phone.calls) { runCatching { nb.canvasLink(at.page, at.block, id) }.getOrDefault(false) }
        if (said) read() else phone.notice = unseen
    }
    fun link(url: String) {
        val (x, y) = middle()
        val id = UUID.randomUUID().toString()
        hold = Hold.Pick
        step { nb.canvasDo(at.page, at.block, CanvasAct.AddLink(id, url, x, y)); scope.launch { chosen = setOf(id); ask(id) } }
    }
    fun take(cut: Boolean) {
        val ids = chosen.toList()
        scope.launch {
            val t = withContext(phone.calls) { runCatching { nb.canvasTake(at.page, at.block, ids) }.getOrNull() } ?: return@launch
            // Outside of Folio it reads as text; here it comes back as it was.
            clips.setPrimaryClip(ClipData("Folio", arrayOf("text/plain"), ClipData.Item(t.text)).apply { description.extras = PersistableBundle().apply { putString(CLIP, t.clip) } })
            phone.notice = if (cut) tr("views-canvas-flash-cut") else trOf("views-canvas-flash-copied", "count" to ids.size)
            if (cut) { chosen = emptySet(); make(CanvasAct.Remove(ids)) }
        }
    }
    fun paste() {
        val was = clips.primaryClip
        val text = was?.getItemAt(0)?.coerceToText(c)?.toString().orEmpty()
        val clip = was?.description?.extras?.getString(CLIP) ?: text.takeIf(::canvasTaken)
        val (x, y) = middle()
        hold = Hold.Pick
        if (clip != null) step { nb.canvasPut(at.page, at.block, clip, x, y).let { ids -> scope.launch { chosen = ids.toSet() } } }
        else if (text.isBlank()) phone.notice = tr("views-canvas-flash-nothing-paste")
        else canvasAddress(text)?.let(::link) ?: put("text", text)
    }
    fun out(svg: Boolean) = phone.call(f = { nb.canvasOut(at.page, at.block, svg, Lent.out(c, "x").parentFile!!.path) }, then = { f -> phone.notice = if (f == null) tr("views-canvas-export-empty") else if (Lent.show(c, File(f), true)) null else tr("mobile-file-no-app") })
    val pick = photo(::picture)
    val shoot = camera(phone, ::picture)

    LaunchedEffect(at) {
        read()
        phone.getApplication<app.folio.FolioPhone>().said.collect { if (it is Said.Changed && (at.page in it.pages || it.pages.isEmpty()) && going == 0) read() }
    }
    LaunchedEffect(hold) { if (hold != Hold.Pick) { chosen = emptySet(); joining = null } }
    BackHandler(chosen.isNotEmpty()) { chosen = emptySet(); joining = null }
    BackHandler(full) { full = false }
    Whole(full)

    val paints = inks()
    val pics = pictures(phone, board)
    val color = if (hold == Hold.Marker) mark else pen
    val bars: @Composable () -> Unit = {
        Tray(
            hold, { hold = it }, color, { if (hold == Hold.Marker) mark = it else pen = it }, thick, { thick = it }, likes.inks,
            { on = On.Add }, { on = On.Color }, { on = On.Thick },
            if (chosen.isEmpty()) null else {
                {
                    val one = card(chosen.singleOrNull())
                    val cards = board?.let { b -> (b.nodes + b.frames).filter { it.id in chosen } }.orEmpty()
                    val ids = { chosen.toList() }
                    Chosen(
                        one, cards, board?.lines?.firstOrNull { setOf(it.id) == chosen }?.let { { on = On.Line } },
                        { by -> make(CanvasAct.Turn(ids(), by)) }, { v -> make(CanvasAct.Group(ids(), v)) }, { v -> make(CanvasAct.Lock(ids(), v)) }, { chosen = emptySet(); joining = null }, { writing = one; on = On.Words }, { make(CanvasAct.Copy(chosen.toList())) }, ::take,
                        { joining = one?.id; phone.notice = say0 }, { f -> make(CanvasAct.Layer(chosen.toList(), f)) },
                        { val ids = chosen.toList(); chosen = emptySet(); make(CanvasAct.Remove(ids)) }, { on = On.Color }, { c -> make(CanvasAct.Paint(chosen.toList(), c)) },
                    )
                }
            },
        )
    }
    Column(Modifier.fillMaxSize().background(colors.content).then(if (full) Modifier else Modifier.statusBarsPadding())) {
        AnimatedVisibility(!full, enter = expandVertically(), exit = shrinkVertically()) {
            Column {
                Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    IconBtn("arrow-left", tr("mobile-back")) { phone.goBack() }
                    Text(tr("mobile-kind-canvas"), Modifier.weight(1f).padding(start = 4.dp), colors.strong, maxLines = 1, style = MaterialTheme.typography.titleMedium)
                    if (at.writable) {
                        IconBtn("undo-2", tr("mobile-undo"), enabled = done > 0, onClick = ::undo)
                        IconBtn("redo-2", tr("mobile-redo"), enabled = undone > 0, onClick = ::redo)
                    }
                    IconBtn("maximize", tr("mobile-canvas-full")) { full = true }
                    IconBtn("ellipsis", tr("mobile-more")) { on = On.More }
                }
                HorizontalDivider(color = colors.line)
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth().clipToBounds()) {
            val say = tr("mobile-kind-canvas")
            AndroidView({ c -> BoardView(c, false).also { view = it } }, Modifier.fillMaxSize().semantics { contentDescription = say }) { v ->
                v.paints = paints
                v.picture = pics
                v.hold = hold
                v.color = color
                v.thick = thick
                v.wide = wide
                v.chosen = chosen
                v.fingers = likes.fingers && at.writable
                v.onPen = { if (likes.fingers && !likes.penSeen) likes.pen() }
                v.onInk = { i, p -> step { nb.draw(at.page, at.block, i.id, i.points, p, i.color, if (i.marker) i.widths[0] else thick, i.marker) } }
                v.onRub = { ids -> step { nb.rubOut(at.page, at.block, ids) } }
                v.onChoose = { ids ->
                    val a = joining
                    val b = card(ids.singleOrNull())
                    joining = null
                    if (a != null && b != null && b.id != a) make(CanvasAct.Join(a, b.id)) else chosen = ids
                }
                v.onMove = { ids, x, y -> make(CanvasAct.Move(ids.toList(), x, y)) }
                v.onSize = { id, w, h -> make(CanvasAct.Size(id, w, h)) }
                v.onTurn = { id, by -> make(CanvasAct.Turn(listOf(id), by)) }
                v.onOpen = { n ->
                    val page = n.page
                    val url = n.url
                    val f = n.file
                    if (page != null) phone.go(Place.Page(page))
                    else if (f != null) { val late = tr("mobile-picture-coming"); phone.call(f = { if (nb.file(f)?.here == true) Lent.out(c, n.name).also { nb.fileOut(f, it.path) } else null }, then = { to -> if (to == null) phone.notice = late else if (!Lent.show(c, to, false)) phone.notice = tr("mobile-file-no-app") }) }
                    else if (url != null) open(phone, url)
                    else if (at.writable && hold == Hold.Pick && n.words != null) { chosen = setOf(n.id); writing = n; on = On.Words }
                }
                board?.takeIf { going == 0 }?.let(v::show)
            }
            if (full) Row(Modifier.align(Alignment.TopEnd).displayCutoutPadding().padding(10.dp).clip(RoundedCornerShape(24.dp)).background(colors.raised.copy(alpha = .92f)).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                if (at.writable) {
                    IconBtn("undo-2", tr("mobile-undo"), enabled = done > 0, onClick = ::undo)
                    IconBtn("redo-2", tr("mobile-redo"), enabled = undone > 0, onClick = ::redo)
                }
                IconBtn("minimize", tr("mobile-canvas-full-exit")) { full = false }
            }
            if (full && at.writable) Box(Modifier.align(Alignment.BottomCenter).padding(10.dp).clip(RoundedCornerShape(26.dp)).background(colors.raised.copy(alpha = .94f))) { bars() }
        }
        if (at.writable && !full) {
            HorizontalDivider(color = colors.lineStrong)
            Box(Modifier.fillMaxWidth().background(colors.raised).navigationBarsPadding()) { bars() }
        }
    }

    val close = { on = null }
    when (on) {
        On.Add -> Sheet(close) {
            Heading(tr("mobile-canvas-add"))
            FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp), maxItemsInEachRow = 3) {
                @Composable fun one(icon: String, name: String, f: () -> Unit) {
                    val text = tr(name)
                    Column(Modifier.weight(1f).clip(RoundedCornerShape(14.dp)).background(colors.surface).clickable(role = Role.Button) { on = null; f() }.padding(vertical = 14.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Glyph(icon, null, size = 22.dp, tint = colors.accentText)
                        Text(text, Modifier.padding(top = 7.dp), colors.second, maxLines = 1, style = MaterialTheme.typography.labelMedium)
                    }
                }
                one("type", "mobile-canvas-text") { writing = null; on = On.Words }
                one("file-text", "mobile-new-page") { on = On.Page }
                one("image", "mobile-canvas-picture", pick)
                one("square", "mobile-canvas-rectangle") { put("rectangle") }
                one("circle", "mobile-canvas-ellipse") { put("ellipse") }
                one("camera", "mobile-canvas-photo", shoot)
                one("diamond", "mobile-canvas-diamond") { put("diamond") }
                one("triangle", "mobile-canvas-triangle") { put("triangle") }
                one("frame", "mobile-canvas-frame") { put("frame") }
            }
            Spacer(Modifier.height(8.dp))
            Item(tr("views-canvas-kind-link"), onClick = { on = On.Link }, lead = { Lead("globe") })
            Item(tr("views-canvas-kind-file"), onClick = { on = null; file() }, lead = { Lead("paperclip") })
            Item(tr("common-paste"), onClick = { on = null; paste() }, lead = { Lead("clipboard-paste") })
            Item(tr("views-canvas-templates"), onClick = { on = On.Templates }, lead = { Lead("square-stack") })
        }
        On.Templates -> Sheet(close) {
            Heading(tr("views-canvas-templates"))
            for (k in canvasTemplates()) Item(tr("views-canvas-tpl-$k"), onClick = {
                on = null
                val (x, y) = middle()
                hold = Hold.Pick
                val was = board
                make(CanvasAct.Template(k, x, y))
                // Read, and given to the view in the next frame.
                scope.launch { snapshotFlow { board }.first { it !== was }; repeat(2) { withFrameNanos {} }; view?.fit() }
            }, lead = { Lead("square-stack") })
        }
        On.Line -> board?.lines?.firstOrNull { it.id in chosen }?.let { l -> LineSheet(l, close, { t -> make(CanvasAct.Write(l.id, t)) }) { style, a, b -> make(CanvasAct.Line(l.id, style, a, b)) } }
        On.Page -> PagePick(phone, tr("mobile-new-page"), at.page, close) { p ->
            val (x, y) = middle()
            hold = Hold.Pick
            make(CanvasAct.AddPage(UUID.randomUUID().toString(), p.id, p.title, x, y))
        }
        On.Link -> WebSheet(close) { on = null; link(it) }
        On.Words -> Words(writing?.words.orEmpty(), close) { t ->
            val n = writing
            if (n != null) make(CanvasAct.Write(n.id, t)) else if (t.isNotBlank()) put("text", t)
        }
        On.Color -> ColorSheet(if (chosen.isEmpty()) color else BLACK, likes.inks, close) { c ->
            likes.ink(c)
            if (chosen.isNotEmpty()) make(CanvasAct.Paint(chosen.toList(), c)) else if (hold == Hold.Marker) mark = c else pen = c
        }
        On.Thick -> Sheet(close) {
            Heading(tr("mobile-canvas-width"))
            val marker = hold == Hold.Marker
            val v = if (marker) wide else thick
            Box(Modifier.fillMaxWidth().height(72.dp), Alignment.Center) { Box(Modifier.width(180.dp).height(v.dp).clip(CircleShape).background(seen(color).copy(alpha = if (marker) .4f else 1f))) }
            Slider(v, { if (marker) wide = it else thick = it }, Modifier.semantics { contentDescription = tr("mobile-canvas-width") }, valueRange = if (marker) 6f..48f else .5f..24f)
        }
        On.More -> Sheet(close) {
            val whole = board?.whole == true
            Item(tr("mobile-canvas-fit"), onClick = { on = null; view?.fit() }, lead = { Lead("maximize-2") })
            Item(tr("views-canvas-export-png"), tr("views-canvas-export-note"), { on = null; out(false) }, lead = { Lead("image") })
            Item(tr("views-canvas-export-svg"), onClick = { on = null; out(true) }, lead = { Lead("share-2") })
            if (at.writable) {
                Item(tr("mobile-canvas-whole"), lead = { Lead("file-text") }) { Toggle(whole, tr("mobile-canvas-whole")) { v -> act { nb.canvasWhole(at.page, at.block, v) } } }
                Item(tr("mobile-canvas-finger"), lead = { Lead("hand") }) { Toggle(likes.fingers, tr("mobile-canvas-finger"), likes::fingers) }
            }
        }
        null -> {}
    }
}

/** Nothing of the phone's while it is [on]: its bars come back for a moment from the edge. */
@Composable
private fun Whole(on: Boolean) {
    val view = LocalView.current
    val window = LocalActivity.current?.window ?: return
    DisposableEffect(on) {
        val bars = WindowCompat.getInsetsController(window, view)
        if (on) {
            bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            bars.hide(WindowInsetsCompat.Type.systemBars())
        }
        onDispose { if (on) bars.show(WindowInsetsCompat.Type.systemBars()) }
    }
}

/** Black is the colour of the text on a dark canvas. */
@Composable
private fun seen(hex: String): Color = if (hex.equals(BLACK, true)) colors.strong else paint(hex) ?: colors.strong

@Composable
private fun Swatch(hex: String, name: String, on: Boolean, onPick: () -> Unit) {
    val ring by animateColorAsState(if (on) colors.accent else colors.accent.copy(alpha = 0f), label = "ring")
    Box(Modifier.size(40.dp).clip(CircleShape).clickable(role = Role.RadioButton, onClick = onPick).semantics { contentDescription = name }.padding(5.dp).border(2.dp, ring, CircleShape), Alignment.Center) {
        Box(Modifier.size(20.dp).clip(CircleShape).background(seen(hex)).border(1.dp, colors.lineStrong, CircleShape))
    }
}

@Composable
private fun Tray(
    hold: Hold, onHold: (Hold) -> Unit, color: String, onColor: (String) -> Unit, thick: Float, onThick: (Float) -> Unit, last: List<String>,
    onAdd: () -> Unit, onMore: () -> Unit, onWidth: () -> Unit, chosen: (@Composable RowScope.() -> Unit)?,
) {
    Row(Modifier.height(60.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp), Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
        if (chosen != null) return@Row chosen()
        IconBtn("pencil", tr("mobile-canvas-pen"), on = hold == Hold.Pen) { onHold(Hold.Pen) }
        IconBtn("highlighter", tr("mobile-canvas-marker"), on = hold == Hold.Marker) { onHold(Hold.Marker) }
        IconBtn("eraser", tr("mobile-canvas-eraser"), on = hold == Hold.Eraser) { onHold(Hold.Eraser) }
        IconBtn("mouse-pointer-2", tr("mobile-canvas-pick"), on = hold == Hold.Pick) { onHold(Hold.Pick) }
        IconBtn("hand", tr("mobile-canvas-hand"), on = hold == Hold.Hand) { onHold(Hold.Hand) }
        IconBtn("plus", tr("mobile-canvas-add"), onClick = onAdd)
        AnimatedVisibility(hold == Hold.Pen || hold == Hold.Marker, enter = expandHorizontally(), exit = shrinkHorizontally()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Line0()
                val base = if (hold == Hold.Marker) MARKS else listOf(BLACK) + theme()
                IconBtn("palette", tr("mobile-canvas-colors"), onClick = onMore)
                for ((i, c) in (base + last.filter { l -> base.none { it.equals(l, true) } }).withIndex()) Swatch(c, tr("mobile-canvas-color") + " ${i + 1}", c.equals(color, true)) { onColor(c) }
                Line0()
                if (hold == Hold.Pen) for ((w, name) in THICK.zip(listOf("mobile-canvas-thin", "mobile-canvas-medium", "mobile-canvas-thick"))) {
                    val back by animateColorAsState(if (w == thick) colors.accentSoft else colors.accentSoft.copy(alpha = 0f), label = "thick")
                    val say = tr(name)
                    Box(Modifier.size(40.dp).clip(CircleShape).background(back).clickable(role = Role.RadioButton) { onThick(w) }.semantics { contentDescription = say }, Alignment.Center) { Box(Modifier.size((3 + w * 2).dp).clip(CircleShape).background(if (w == thick) colors.accentText else colors.second)) }
                }
                IconBtn("sliders-horizontal", tr("mobile-canvas-width"), onClick = onWidth)
            }
        }
    }
}

/** What can be done to what is chosen. [one]: the only card, if it is one. */
@Composable
private fun RowScope.Chosen(
    one: BoardNode?, cards: List<BoardNode>, onLine: (() -> Unit)?, onTurn: (Float) -> Unit, onGroup: (Boolean) -> Unit, onLock: (Boolean) -> Unit,
     onDone: () -> Unit, onWrite: () -> Unit, onCopy: () -> Unit, onTake: (Boolean) -> Unit, onJoin: () -> Unit, onLayer: (Boolean) -> Unit, onRemove: () -> Unit, onMore: () -> Unit, onColor: (String?) -> Unit,
) {
    IconBtn("x", tr("mobile-done"), onClick = onDone)
    if (one?.words != null) IconBtn("type", tr("mobile-canvas-write"), onClick = onWrite)
    IconBtn("palette", tr("mobile-canvas-colors"), onClick = onMore)
    IconBtn("copy", tr("mobile-duplicate"), onClick = onCopy)
    IconBtn("clipboard-paste", tr("mobile-copy")) { onTake(false) }
    IconBtn("scissors", tr("common-cut")) { onTake(true) }
    if (one != null) IconBtn("spline", tr("mobile-canvas-join"), onClick = onJoin)
    onLine?.let { IconBtn("spline", tr("views-canvas-edge-arrow"), onClick = it) }
    IconBtn("trash-2", tr("mobile-canvas-remove"), onClick = onRemove)
    if (cards.any { !it.locked && it.kind != "frame" }) IconBtn("rotate-cw", tr("mobile-canvas-turn")) { onTurn(45f) }
    val held = cards.size > 1 && cards.all { it.group != null && it.group == cards[0].group }
    if (cards.size > 1) IconBtn(if (held) "ungroup" else "group", tr(if (held) "views-canvas-ungroup" else "views-canvas-group")) { onGroup(!held) }
    if (cards.isNotEmpty()) cards.all { it.locked }.let { l -> IconBtn(if (l) "lock" else "lock-open", tr(if (l) "views-canvas-unlock" else "views-canvas-lock"), on = l) { onLock(!l) } }
    IconBtn("arrow-up", tr("mobile-canvas-front")) { onLayer(true) }
    IconBtn("arrow-down", tr("mobile-canvas-back")) { onLayer(false) }
    Line0()
    val auto = tr("mobile-canvas-auto")
    Box(Modifier.size(40.dp).clip(CircleShape).clickable(role = Role.RadioButton) { onColor(null) }.semantics { contentDescription = auto }, Alignment.Center) { Glyph("circle", null, size = 21.dp, tint = colors.muted) }
    for ((i, c) in (theme() + FILLS).withIndex()) Swatch(c, tr("mobile-canvas-color") + " ${i + 1}", false) { onColor(c) }
}

/** What an arrow is like. */
@Composable
private fun LineSheet(l: BoardLine, onClose: () -> Unit, onName: (String) -> Unit, onChange: (String, Boolean, Boolean) -> Unit) {
    val styles = listOf("straight", "curve", "arrow", "bezier")
    var name by remember(l.id) { mutableStateOf(l.label) }
    fun shut() { if (name.trim() != l.label) onName(name); onClose() }
    Sheet(::shut) {
        Heading(tr("views-canvas-edge-arrow"))
        Choose(styles.map { tr("views-canvas-edge-$it") }, styles.indexOf(l.style)) { onChange(styles[it], l.fromArrow, l.toArrow) }
        Item(tr("mobile-canvas-tip-from"), lead = { Lead("arrow-left") }) { Toggle(l.fromArrow, tr("mobile-canvas-tip-from")) { onChange(l.style, it, l.toArrow) } }
        Item(tr("mobile-canvas-tip-to"), lead = { Lead("arrow-right") }) { Toggle(l.toArrow, tr("mobile-canvas-tip-to")) { onChange(l.style, l.fromArrow, it) } }
        Field(name, tr("views-canvas-edge-label"), Modifier.padding(top = 8.dp), onDone = ::shut) { name = it }
        Btn(tr("mobile-done"), Modifier.fillMaxWidth().padding(top = 14.dp), onClick = ::shut)
    }
}

/** The address of a web. */
@Composable
private fun WebSheet(onClose: () -> Unit, onKeep: (String) -> Unit) {
    var text by remember { mutableStateOf("") }
    var wrong by remember { mutableStateOf(false) }
    fun keep() { canvasAddress(text)?.let(onKeep) ?: run { wrong = true } }
    Sheet(onClose) {
        Heading(tr("views-canvas-kind-link"))
        Field(text, tr("mobile-canvas-link"), focus = true, onDone = ::keep) { text = it; wrong = false }
        Failed(if (wrong) tr("views-canvas-err-url") else null)
        Btn(tr("mobile-done"), Modifier.fillMaxWidth().padding(top = 14.dp), enabled = text.isNotBlank()) { keep() }
    }
}

/** Words of a card. */
@Composable
private fun Words(first: String, onClose: () -> Unit, onKeep: (String) -> Unit) {
    val text = remember { TextFieldState(first) }
    val r = remember { FocusRequester() }
    LaunchedEffect(Unit) { r.requestFocus() }
    val say = tr("mobile-canvas-text")
    Sheet(onClose) {
        val shape = RoundedCornerShape(12.dp)
        BasicTextField(
            text, Modifier.fillMaxWidth().heightIn(min = 120.dp, max = 260.dp).clip(shape).background(colors.sunken).border(1.dp, colors.accent, shape).padding(14.dp).focusRequester(r).semantics { contentDescription = say },
            textStyle = MaterialTheme.typography.bodyLarge.copy(color = colors.strong), cursorBrush = SolidColor(colors.accent), keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
        )
        Row(Modifier.padding(top = 14.dp), Arrangement.spacedBy(10.dp)) {
            Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false, onClick = onClose)
            Btn(tr("mobile-done"), Modifier.weight(1.3f)) { onKeep(text.text.toString()); onClose() }
        }
    }
}

@Composable
private fun Line0() = Box(Modifier.padding(horizontal = 6.dp).size(1.dp, 24.dp).background(colors.lineStrong))
