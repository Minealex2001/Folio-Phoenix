package app.folio.ui

import android.graphics.Bitmap
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.Said
import app.folio.core.Board
import app.folio.core.Problem
import app.folio.core.tr
import app.folio.said
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The inks of the desktop. */
private val PENS = listOf("#000000", "#E53935", "#1E88E5", "#43A047", "#FB8C00")
private val MARKS = listOf("#FFEB3B", "#A5D6A7", "#90CAF9", "#F48FB1", "#FFCC80")
private val THICK = listOf(1.5f, 2.5f, 5f)

@Composable
private fun inks() = colors.let { c -> Inks(c.content.toArgb(), c.line.toArgb(), c.surface.toArgb(), c.lineStrong.toArgb(), c.muted.toArgb(), c.text.toArgb(), c.content.red < .5f) }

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

@Composable
fun BoardScreen(phone: Phone, at: Place.Canvas) {
    val nb = phone.notebook ?: return
    val scope = rememberCoroutineScope()
    val likes = phone.likes
    var board by remember { mutableStateOf<Board?>(null) }
    var view by remember { mutableStateOf<BoardView?>(null) }
    var hold by rememberSaveable { mutableStateOf(if (at.writable) Hold.Pen else Hold.Hand) }
    var pen by rememberSaveable { mutableStateOf(PENS[0]) }
    var mark by rememberSaveable { mutableStateOf(MARKS[0]) }
    var thick by rememberSaveable { mutableFloatStateOf(THICK[1]) }
    // What was done here, and undone: nothing else of the page is undone from the canvas.
    var done by remember { mutableIntStateOf(0) }
    var undone by remember { mutableIntStateOf(0) }
    var going by remember { mutableIntStateOf(0) }

    suspend fun read() {
        val b = try { withContext(phone.calls) { nb.canvas(at.page, at.block) } } catch (e: Problem) { phone.notice = e.said; return phone.goBack() }
        // With something of ours still on its way, what was read is already old.
        if (going == 0) board = b
    }
    fun act(f: () -> Unit) {
        going++
        scope.launch {
            try { withContext(phone.calls) { f() } } catch (e: Problem) { phone.notice = e.said } finally { going-- }
            if (going == 0) read()
        }
    }
    fun step(f: () -> Unit) { done++; undone = 0; act(f) }

    LaunchedEffect(at) {
        read()
        phone.getApplication<app.folio.FolioPhone>().said.collect { if (it is Said.Changed && (at.page in it.pages || it.pages.isEmpty()) && going == 0) read() }
    }
    val paints = inks()
    val pics = pictures(phone, board)
    Column(Modifier.fillMaxSize().background(colors.content).statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("arrow-left", tr("mobile-back")) { phone.goBack() }
            Text(tr("mobile-kind-canvas"), Modifier.weight(1f).padding(start = 4.dp), colors.strong, maxLines = 1, style = MaterialTheme.typography.titleMedium)
            if (at.writable) {
                IconBtn("undo-2", tr("mobile-undo"), enabled = done > 0) { done--; undone++; act { nb.undo(at.page) } }
                IconBtn("redo-2", tr("mobile-redo"), enabled = undone > 0) { undone--; done++; act { nb.redo(at.page) } }
            }
            IconBtn("maximize-2", tr("mobile-canvas-fit")) { view?.fit() }
        }
        HorizontalDivider(color = colors.line)
        Box(Modifier.weight(1f).fillMaxWidth().clipToBounds()) {
            val say = tr("mobile-kind-canvas")
            AndroidView({ c -> BoardView(c, false).also { view = it } }, Modifier.fillMaxSize().semantics { contentDescription = say }) { v ->
                v.paints = paints
                v.picture = pics
                v.hold = hold
                v.color = if (hold == Hold.Marker) mark else pen
                v.thick = thick
                v.fingers = likes.fingers && at.writable
                v.onPen = { if (likes.fingers && !likes.penSeen) likes.pen() }
                v.onInk = { i, p -> step { nb.draw(at.page, at.block, i.id, i.points, p, i.color, if (i.marker) i.widths[0] else thick, i.marker) } }
                v.onRub = { ids -> step { nb.rubOut(at.page, at.block, ids) } }
                board?.takeIf { going == 0 }?.let(v::show)
            }
        }
        if (at.writable) Tray(hold, { hold = it }, if (hold == Hold.Marker) mark else pen, { if (hold == Hold.Marker) mark = it else pen = it }, thick, { thick = it }, likes.fingers, likes::fingers)
    }
}

@Composable
private fun Tray(hold: Hold, onHold: (Hold) -> Unit, color: String, onColor: (String) -> Unit, thick: Float, onThick: (Float) -> Unit, fingers: Boolean, onFingers: (Boolean) -> Unit) {
    HorizontalDivider(color = colors.lineStrong)
    Row(Modifier.fillMaxWidth().background(colors.raised).navigationBarsPadding().height(60.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp), Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
        IconBtn("pencil", tr("mobile-canvas-pen"), on = hold == Hold.Pen) { onHold(Hold.Pen) }
        IconBtn("highlighter", tr("mobile-canvas-marker"), on = hold == Hold.Marker) { onHold(Hold.Marker) }
        IconBtn("eraser", tr("mobile-canvas-eraser"), on = hold == Hold.Eraser) { onHold(Hold.Eraser) }
        IconBtn("hand", tr("mobile-canvas-hand"), on = hold == Hold.Hand) { onHold(Hold.Hand) }
        AnimatedVisibility(hold == Hold.Pen || hold == Hold.Marker, enter = expandHorizontally(), exit = shrinkHorizontally()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Line0()
                for ((i, c) in (if (hold == Hold.Marker) MARKS else PENS).withIndex()) {
                    val ring by animateColorAsState(if (c == color) colors.accent else colors.accent.copy(alpha = 0f), label = "ring")
                    val say = tr("mobile-canvas-color") + " ${i + 1}"
                    val drawn = if (c == "#000000") colors.strong else Color(android.graphics.Color.parseColor(c))
                    Box(Modifier.size(40.dp).clip(CircleShape).clickable(role = Role.RadioButton) { onColor(c) }.semantics { contentDescription = say }.padding(5.dp).border(2.dp, ring, CircleShape), Alignment.Center) { Box(Modifier.size(20.dp).clip(CircleShape).background(drawn)) }
                }
                if (hold == Hold.Pen) {
                    Line0()
                    for ((w, name) in THICK.zip(listOf("mobile-canvas-thin", "mobile-canvas-medium", "mobile-canvas-thick"))) {
                        val back by animateColorAsState(if (w == thick) colors.accentSoft else colors.accentSoft.copy(alpha = 0f), label = "thick")
                        val say = tr(name)
                        Box(Modifier.size(40.dp).clip(CircleShape).background(back).clickable(role = Role.RadioButton) { onThick(w) }.semantics { contentDescription = say }, Alignment.Center) { Box(Modifier.size((3 + w * 2).dp).clip(CircleShape).background(if (w == thick) colors.accentText else colors.second)) }
                    }
                }
            }
        }
        Line0()
        Chip(tr("mobile-canvas-finger"), on = fingers) { onFingers(!fingers) }
        Spacer(Modifier.width(4.dp))
    }
}

@Composable
private fun Line0() = Box(Modifier.padding(horizontal = 6.dp).size(1.dp, 24.dp).background(colors.lineStrong))
