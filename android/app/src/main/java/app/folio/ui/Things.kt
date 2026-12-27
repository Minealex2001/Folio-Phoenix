package app.folio.ui

import android.graphics.BitmapFactory
import android.media.MediaPlayer
import android.text.format.Formatter
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Lent
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.BlockRow
import app.folio.core.Embedded
import app.folio.core.FileLook
import app.folio.core.Grid
import app.folio.core.GridAct
import app.folio.core.Inks
import app.folio.core.Problem
import app.folio.core.drawSource
import app.folio.core.musicAddress
import app.folio.core.tr
import app.folio.said
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What a block that is only shown says of itself, without its kind. */
private val BlockRow.name get() = label.substringAfter(" · ", "").ifBlank { label }

@Composable
private fun Modifier.box() = RoundedCornerShape(14.dp).let { s -> fillMaxWidth().padding(vertical = 6.dp).clip(s).background(colors.surface).border(1.dp, colors.line, s) }

@Composable
private fun Face(icon: String) = Box(Modifier.size(38.dp).clip(RoundedCornerShape(11.dp)).background(colors.accentSoft), Alignment.Center) { Glyph(icon, null, size = 18.dp, tint = colors.accentText) }

// -- files

/** A file: touched, it opens in the app the person has for it; a sound plays here. */
@Composable
fun FileCard(phone: Phone, r: BlockRow) {
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    val look by produceState<FileLook?>(null, r.file, phone.files) { value = r.file?.let { h -> withContext(phone.calls) { runCatching { phone.notebook?.file(h) }.getOrNull() } } }
    var busy by remember { mutableStateOf(false) }
    var sound by remember { mutableStateOf<Sound?>(null) }
    DisposableEffect(Unit) { onDispose { sound?.end() } }
    val none = tr("mobile-file-no-app")
    val here = look?.here == true
    fun out(then: (java.io.File) -> Unit) {
        val (nb, h) = (phone.notebook ?: return) to (r.file ?: return)
        if (!here || busy) return
        busy = true
        scope.launch {
            try {
                val f = Lent.out(c, r.name)
                withContext(Dispatchers.IO) { nb.fileOut(h, f.path) }
                then(f)
            } catch (e: Problem) {
                phone.notice = e.said
            } finally {
                busy = false
            }
        }
    }
    fun open() = if (r.kind == "audio") sound?.toggle() ?: out { f -> sound = runCatching { Sound(f) }.getOrNull()?.also { it.toggle() }; if (sound == null && !Lent.show(c, f, false)) phone.notice = none }
    else out { if (!Lent.show(c, it, false)) phone.notice = none }
    val s = sound
    LaunchedEffect(s?.playing) { while (s?.playing == true) { s.look(); delay(200) } }
    Column(Modifier.box().clickable(role = Role.Button) { open() }.padding(12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Face(if (r.kind == "audio") (if (s?.playing == true) "pause" else "play") else if (r.kind == "video") "video" else "file-text")
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Text(r.name, color = colors.strong, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                Text(if (here) Formatter.formatShortFileSize(c, look!!.bytes.toLong()) else tr("mobile-picture-coming"), color = colors.faint, maxLines = 1, style = MaterialTheme.typography.bodySmall)
            }
            if (here) IconBtn("share-2", tr("mobile-file-share"), size = 40.dp) { out { Lent.show(c, it, true) } }
        }
        AnimatedVisibility(s != null) {
            val at by animateFloatAsState(s?.part ?: 0f, label = "at")
            Box(Modifier.padding(top = 12.dp).fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp)).background(colors.chip)) { Box(Modifier.fillMaxWidth(at).fillMaxHeight().background(colors.accent)) }
        }
    }
}

/** A sound of a page. */
private class Sound(file: java.io.File) {
    private val p = MediaPlayer().apply { setDataSource(file.path); prepare(); setOnCompletionListener { playing = false; part = 0f; it.seekTo(0) } }
    var playing by mutableStateOf(false)
        private set
    var part by mutableFloatStateOf(0f)
        private set

    fun toggle() { if (playing) p.pause() else p.start(); playing = !playing }
    fun look() { if (playing) part = p.currentPosition.toFloat() / p.duration.coerceAtLeast(1) }
    fun end() { playing = false; p.release() }
}

/** A way to somewhere: an address, or a page of Folio's. */
@Composable
fun Way(phone: Phone, r: BlockRow) {
    val way = r.way ?: return
    val inside = phone.tree.firstOrNull { "folio://open/${it.id}" == way }
    val host = if (way.startsWith("folio:")) null else android.net.Uri.parse(way).host?.removePrefix("www.")
    val picture = pictureOf(phone, r.picture)
    val badge = pictureOf(phone, r.badge)
    Column(Modifier.box().clickable(role = Role.Button) { open(phone, way) }) {
        picture?.let { Image(it, null, Modifier.fillMaxWidth().height(132.dp), contentScale = ContentScale.Crop) }
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
            if (badge != null) Box(Modifier.size(38.dp).clip(RoundedCornerShape(11.dp)).background(colors.chip), Alignment.Center) { Image(badge, null, Modifier.size(20.dp)) }
            else Face(if (host == null) "file-text" else if (r.kind == "embed" || r.kind == "video") "play" else if (r.kind == "spotify") "music" else "link")
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Text(inside?.title?.ifBlank { tr("mobile-untitled") } ?: r.name, color = colors.strong, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                r.detail?.let { Text(it, color = colors.second, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall) }
                Text(host ?: r.label.substringBefore(" · "), color = colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
            }
            if (phone.music.connected && remember(way) { musicAddress(way) }) IconBtn("play", tr("music-play"), on = true, size = 44.dp) { phone.music.play { playAddress(way) } }
            else Glyph(if (host == null) "chevron-right" else "external-link", null, size = 16.dp, tint = colors.faint)
        }
    }
}

/** Another page, inside this one. Touched, it opens. */
@Composable
fun PageInside(phone: Phone, page: PageState, l: Line) {
    val now by produceState<Embedded?>(null, l.id, l.row, page.edited, phone.files, phone.edits) { value = withContext(phone.calls) { runCatching { phone.notebook?.embedded(page.id, l.id) }.getOrNull() } }
    val e = now ?: return if (l.row.way != null) Way(phone, l.row) else Text(tr("mobile-page-gone"), Modifier.box().padding(14.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
    val name = tr(if (e.expanded) "mobile-fold" else "mobile-unfold")
    val turn by animateFloatAsState(if (e.expanded) 180f else 0f, label = "open")
    val back = colors.surface
    Column(Modifier.box().animateContentSize()) {
        Row(Modifier.clickable(role = Role.Button) { phone.go(Place.Page(e.page)) }.padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            PageIcon(e.icon, size = 18.dp)
            Text(listOfNotNull(e.title.ifBlank { tr("mobile-untitled") }, e.part).joinToString(" · "), Modifier.weight(1f).padding(horizontal = 10.dp), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
            Box(Modifier.size(48.dp).clickable(role = Role.Button) { page.within { expandEmbed(page.id, l.id, !e.expanded) } }.semantics { contentDescription = name }, Alignment.Center) { Glyph("chevron-down", null, Modifier.rotate(turn), size = 16.dp, tint = colors.faint) }
        }
        Box(Modifier.then(if (e.expanded) Modifier else Modifier.heightIn(max = 190.dp)).clipToBounds()) {
            Column(Modifier.padding(14.dp, 0.dp, 14.dp, 10.dp)) { for (b in e.rows.take(if (e.expanded) 60 else 10)) key(b.id) { Block(phone, page, remember(b) { Line(b) }, true) } }
            if (!e.expanded) Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(28.dp).background(Brush.verticalGradient(listOf(back.copy(alpha = 0f), back))))
        }
        if (e.expanded && e.more) TextBtn(tr("mobile-open-page")) { phone.go(Place.Page(e.page)) }
    }
}

/** The headings of this page. */
@Composable
fun Index(phone: Phone, page: PageState) = Column(Modifier.box().padding(horizontal = 14.dp, vertical = 10.dp)) {
    Text(tr("editor-blocks-card-toc-title"), color = colors.faint, style = MaterialTheme.typography.labelSmall)
    val heads = page.lines.filter { it.row.kind in HEADS && it.text.isNotBlank() }
    if (heads.isEmpty()) Text(tr("editor-blocks-card-toc-empty"), Modifier.padding(top = 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    for (h in heads) key(h.id) {
        Text(rich(h.text), Modifier.fillMaxWidth().clip(RoundedCornerShape(6.dp)).clickable(role = Role.Button) { phone.seek = h.id }.padding(start = (HEADS.indexOf(h.row.kind) * 14).dp, top = 8.dp, bottom = 8.dp), colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
    }
}

private val HEADS = listOf("h1", "h2", "h3")

/** The pages this one is in. */
@Composable
fun Crumbs(phone: Phone, page: PageState) {
    val by = phone.tree.associateBy { it.id }
    val way = generateSequence(by[page.id]) { it.parent?.let(by::get) }.take(20).toList().reversed()
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        way.forEachIndexed { i, p ->
            if (i > 0) Glyph("chevron-right", null, size = 12.dp, tint = colors.faint)
            Text(p.title.ifBlank { tr("mobile-untitled") }, Modifier.clip(RoundedCornerShape(6.dp)).then(if (p.section || p.id == page.id) Modifier else Modifier.clickable(role = Role.Button) { phone.go(Place.Page(p.id)) }).padding(horizontal = 5.dp, vertical = 8.dp), colors.second, maxLines = 1, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

// -- drawn from a source

@Composable
private fun inksOf(): Inks {
    val c = colors
    return remember(c) { Inks(c.text.toArgb().toUInt(), c.muted.toArgb().toUInt(), c.accent.toArgb().toUInt(), c.content.toArgb().toUInt(), c.raised.toArgb().toUInt(), c.lineStrong.toArgb().toUInt(), c.content.luminance() < .5f) }
}

/** What became of a source: the drawing and its width, or what is wrong with it. */
internal class Drew(val image: ImageBitmap?, val width: Float, val height: Float, val wrong: String?)

@Composable
internal fun drawing(diagram: Boolean, source: String): Drew? {
    val inks = inksOf()
    val scale = LocalDensity.current.density
    val d by produceState<Drew?>(null, diagram, source, inks) {
        if (source.isBlank()) { value = null; return@produceState }
        // What was drawn stays while the next one is written.
        if (value != null) delay(250)
        value = withContext(Dispatchers.Default) {
            try {
                val r = drawSource(diagram, source, if (diagram) 15f else 20f, scale, inks)
                Drew(BitmapFactory.decodeByteArray(r.png, 0, r.png.size)?.asImageBitmap(), r.width, r.height, null)
            } catch (e: Problem) {
                Drew(null, 0f, 0f, e.said)
            }
        }
    }
    return d
}

/** An equation or a diagram. Touched, its source. */
@Composable
fun Drawn(phone: Phone, page: PageState, l: Line, still: Boolean) {
    val diagram = l.row.kind == "mermaid"
    val d = drawing(diagram, l.text)
    var writing by remember { mutableStateOf(false) }
    LaunchedEffect(page.asked) { if (page.asked == l.id && !still) { page.asked = null; writing = true } }
    val say = tr(if (diagram) "mobile-kind-mermaid" else "mobile-kind-equation")
    Box(
        Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(RoundedCornerShape(12.dp)).then(if (diagram || d?.image == null) Modifier.background(colors.surface) else Modifier)
            .clickable(page.writable && !still, role = Role.Button) { writing = true }.semantics { contentDescription = say }.padding(12.dp), Alignment.Center,
    ) {
        val image = d?.image
        if (image != null) Shown(d, diagram)
        else Row(verticalAlignment = Alignment.CenterVertically) {
            Glyph(if (diagram) "git-branch" else "sigma", null, size = 18.dp, tint = if (d?.wrong != null) colors.warning else colors.faint)
            Text(if (l.text.isBlank()) say else l.text, Modifier.padding(start = 10.dp), colors.second, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(fontFamily = if (l.text.isBlank()) null else mono))
        }
    }
    if (writing) SourceSheet(page, l, diagram) { writing = false }
}

/** A diagram fits the width; an equation keeps its size, and slides if it is longer than the screen. */
@Composable
private fun Shown(d: Drew, fit: Boolean) {
    val i = d.image ?: return
    if (fit) Image(i, null, Modifier.width(d.width.dp).heightIn(max = 520.dp))
    else Box(Modifier.horizontalScroll(rememberScrollState())) { Image(i, null, Modifier.size(d.width.dp, d.height.dp)) }
}

@Composable
private fun SourceSheet(page: PageState, l: Line, diagram: Boolean, onClose: () -> Unit) {
    var text by remember { mutableStateOf(l.text) }
    val d = drawing(diagram, text)
    fun done() { if (text != l.text) page.source(l, text); onClose() }
    Sheet(::done) {
        Text(tr(if (diagram) "mobile-kind-mermaid" else "mobile-kind-equation"), Modifier.padding(bottom = 10.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Box(Modifier.fillMaxWidth().heightIn(min = 90.dp, max = 260.dp).clip(RoundedCornerShape(12.dp)).background(colors.content).padding(12.dp), Alignment.Center) { d?.let { Shown(it, diagram) } }
        Failed(d?.wrong)
        Box(Modifier.height(12.dp))
        Field(text, tr("mobile-source"), hint = if (diagram) "graph TD; A-->B" else "\\frac{a}{b}", url = true, focus = true, lines = if (diagram) 5 else 2) { text = it }
        Btn(tr("mobile-done"), Modifier.fillMaxWidth().padding(top = 14.dp), onClick = ::done)
    }
}

// -- tables

/** A table, written where it is: a cell touched has the cursor, and below come its rows and columns. */
@Composable
fun GridCard(phone: Phone, page: PageState, l: Line) {
    var read by remember { mutableIntStateOf(0) }
    val grid by produceState<Grid?>(null, l.id, page.edited, read) { value = withContext(phone.calls) { runCatching { phone.notebook?.grid(page.id, l.id) }.getOrNull() } ?: value }
    var at by remember { mutableStateOf<Pair<Int, Int>?>(null) }
    val g = grid ?: return Box(Modifier.height(90.dp))
    val rows = g.rows
    // What is written in the cell goes before its place changes.
    val waits = remember { arrayOf({}) }
    fun act(what: GridAct, then: Pair<Int, Int>?) { waits[0](); at = null; page.within({ read++; at = then }) { gridAct(page.id, l.id, what) } }
    // Somebody else took it away.
    LaunchedEffect(g) { at?.let { (r, c) -> if (r !in rows.indices || c >= g.cols.toInt()) at = null } }
    LaunchedEffect(at, page.focus) { if (page.focus != null) at = null; page.inside = at != null }
    DisposableEffect(Unit) { onDispose { page.inside = false } }
    val shape = RoundedCornerShape(12.dp)
    val widths = remember(g) { (0 until g.cols.toInt()).map { c -> (rows.maxOf { it[c].length } * 8 + 26).coerceIn(96, 230).dp } }
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        Box(Modifier.horizontalScroll(rememberScrollState())) {
            Column(Modifier.clip(shape).border(1.dp, colors.line, shape)) {
                rows.forEachIndexed { r, row ->
                    val head = r == 0 && g.header
                    if (r > 0) Box(Modifier.width(widths.fold(0.dp) { a, b -> a + b }).height(1.dp).background(colors.line))
                    Row(Modifier.height(IntrinsicSize.Min).background(if (head) colors.surface else Color.Transparent)) {
                        row.forEachIndexed { c, text ->
                            if (c > 0) Box(Modifier.width(1.dp).fillMaxHeight().background(colors.line))
                            val on = at == r to c
                            val back by animateColorAsState(if (on) colors.accentSoft else colors.accentSoft.copy(alpha = 0f), label = "cell")
                            Box(Modifier.width(widths[c]).fillMaxHeight().heightIn(min = 42.dp).background(back).then(if (page.writable && !on) Modifier.clickable { page.focus = null; at = r to c } else Modifier).padding(11.dp, 10.dp)) {
                                val style = MaterialTheme.typography.bodyMedium.copy(color = if (head) colors.strong else colors.text, fontWeight = if (head) FontWeight.SemiBold else null)
                                if (on) Cell(waits, text, style, { was, now -> page.within({ read++ }) { gridWrite(page.id, l.id, r.toUInt(), c.toUInt(), was, now) } }, { if (at == r to c) at = null }) {
                                    at = if (c + 1 < g.cols.toInt()) r to c + 1 else if (r + 1 < rows.size) r + 1 to 0 else null
                                } else Text(rich(text) { open(phone, it) }, style = style)
                            }
                        }
                    }
                }
            }
        }
        val here = at
        var last by remember { mutableStateOf(0 to 0) }
        if (here != null) last = here
        AnimatedVisibility(here != null) {
            val (r, c) = last
            Row(Modifier.padding(top = 6.dp).horizontalScroll(rememberScrollState()), Arrangement.spacedBy(6.dp)) {
                Chip(tr("mobile-grid-row"), "plus") { act(GridAct.AddRow((r + 1).toUInt()), r + 1 to c) }
                Chip(tr("mobile-grid-col"), "plus") { act(GridAct.AddCol((c + 1).toUInt()), r to c + 1) }
                if (rows.size > 1) Chip(tr("mobile-grid-row"), "trash-2") { act(GridAct.DropRow(r.toUInt()), null) }
                if (g.cols > 1u) Chip(tr("mobile-grid-col"), "trash-2") { act(GridAct.DropCol(c.toUInt()), null) }
            }
        }
    }
}

/** The cell with the cursor. What is written goes a moment later, and at once when it is left. */
@Composable
private fun Cell(waits: Array<() -> Unit>, text: String, style: androidx.compose.ui.text.TextStyle, write: (String, String) -> Unit, onLeave: () -> Unit, onNext: () -> Unit) {
    var v by remember { mutableStateOf(TextFieldValue(text, TextRange(text.length))) }
    var base by remember { mutableStateOf(text) }
    val send by rememberUpdatedState(write)
    fun save() { if (v.text != base) { val was = base; base = v.text; send(was, v.text) } }
    LaunchedEffect(v.text) { delay(500); save() }
    DisposableEffect(Unit) { waits[0] = { save() }; onDispose { save(); waits[0] = {} } }
    val r = remember { FocusRequester() }
    var had by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { r.requestFocus() }
    BasicTextField(
        v, { v = it.copy(text = it.text.replace('\n', ' ')) }, Modifier.fillMaxWidth().focusRequester(r).onFocusChanged { if (it.isFocused) had = true else if (had) onLeave() }, textStyle = style, cursorBrush = SolidColor(colors.accent),
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Next), keyboardActions = KeyboardActions(onNext = { onNext() }),
    )
}
