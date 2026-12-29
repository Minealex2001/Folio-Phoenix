package app.folio.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.graphics.BitmapFactory
import android.view.inputmethod.InputConnectionWrapper
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.Face
import app.folio.core.codeLanguage
import app.folio.core.codeLanguages
import app.folio.core.codeRuns
import app.folio.core.pieces
import app.folio.core.tr
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

@Composable
fun Block(phone: Phone, page: PageState, l: Line, still: Boolean = false, base: Int = 0) {
    val r = l.row
    val left by animateDpAsState(((r.depth.toInt() - base).coerceIn(0, 8) * 22).dp, label = "depth")
    val boxes = if (still) emptyList() else page.boxes[l.id].orEmpty().filter { it.depth >= base }
    val holds = boxes.any { it.first }
    // (a callout has a ground of its own, that takes the colour)
    val ground = r.ground?.takeIf { r.kind != "callout" }?.let { groundOf(it) }
    val behind by animateColorAsState(ground ?: Color.Transparent, label = "ground")
    val within = boxes.count { !it.first }
    val grounds = boxes.map { b -> b.ground?.let { groundOf(it) } ?: colors.accentSoft }
    Row(Modifier.fillMaxWidth().then(if (boxes.isEmpty()) Modifier else Modifier.behind(boxes, grounds, base)).padding(start = left + BOX_IN * within, end = BOX_PAD * within, bottom = (BOX_PAD + BOX_GAP) * boxes.count { it.last }).then(if (ground != null) Modifier.padding(vertical = 2.dp).clip(RoundedCornerShape(8.dp)).background(behind).padding(horizontal = 10.dp, vertical = 3.dp) else Modifier)) {
        when (r.kind) {
            "divider" -> androidx.compose.material3.HorizontalDivider(Modifier.padding(vertical = 14.dp), color = colors.lineStrong)
            "toc" -> if (still) Told(r) else Index(phone, page)
            "breadcrumb" -> if (still) Told(r) else Crumbs(phone, page)
            "pageEmbed" -> if (still) Way(phone, r) else PageInside(phone, page, l)
            "image" -> if (r.picture == null && r.way != null) Way(phone, r) else Picture(phone, r.picture, r.label, r.wide)
            "bullet" -> { Mark { Box(Modifier.size(6.dp).clip(RoundedCornerShape(3.dp)).background(colors.second)) }; Words(phone, page, l) }
            "numbered" -> { Mark { Text("${r.number}.", color = colors.second, style = MaterialTheme.typography.bodyMedium) }; Words(phone, page, l) }
            "toggle" -> {
                val shut = !still && l.id in page.folded
                val turn by animateFloatAsState(if (shut) -90f else 0f, label = "fold")
                val say = tr(if (shut) "mobile-unfold" else "mobile-fold")
                Box(Modifier.offset(x = (-9).dp).size(35.dp, 40.dp).then(if (still) Modifier else Modifier.clickable(role = Role.Button) { page.fold(l) }.semantics { contentDescription = say }), Alignment.Center) { Glyph("chevron-down", null, Modifier.rotate(turn), size = 16.dp, tint = colors.faint) }
                Box(Modifier.offset(x = (-9).dp)) { Words(phone, page, l) }
            }
            "todo", "task" -> {
                Tick(r.done, l.text, Modifier.offset(x = (-9).dp).padding(end = 0.dp), r.kind == "task", page.writable && !still) { page.tick(l) }
                Column(Modifier.weight(1f).offset(x = (-9).dp).padding(top = 5.dp)) {
                    Words(phone, page, l)
                    r.task?.due?.let { Text(dayText(it), color = colors.faint, style = MaterialTheme.typography.bodySmall) }
                }
            }
            "quote" -> { val c = colors.accent; Box(Modifier.fillMaxWidth().padding(vertical = 4.dp).drawBehind { drawRoundRect(c, Offset.Zero, androidx.compose.ui.geometry.Size(3.dp.toPx(), size.height), androidx.compose.ui.geometry.CornerRadius(2.dp.toPx())) }.padding(start = 14.dp)) { Words(phone, page, l) } }
            "callout" -> Row(Modifier.fillMaxWidth().padding(top = BOX_GAP, bottom = if (holds) 0.dp else BOX_GAP).then(if (holds) Modifier else Modifier.clip(RoundedCornerShape(12.dp)).background(r.ground?.let { groundOf(it) } ?: colors.accentSoft)).padding(start = BOX_PAD, top = 8.dp, end = BOX_PAD, bottom = if (holds) 0.dp else 8.dp)) {
                Box(Modifier.width(28.dp).padding(top = 5.dp)) { if (!iconLook(r.icon, 20.dp) { Text(it) }) Glyph("info", null, size = 18.dp, tint = colors.accent) }
                Words(phone, page, l)
            }
            "code" -> Column(Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(RoundedCornerShape(12.dp)).background(colors.sunken).border(1.dp, colors.line, RoundedCornerShape(12.dp))) {
                CodeHead(phone, page, l, still)
                Box(Modifier.padding(start = 14.dp, end = 14.dp, bottom = 8.dp)) { Words(phone, page, l) }
            }
            "canvas" -> if (still) Told(r) else BoardCard(phone, page, l.id)
            "meeting_note" -> if (still) Told(r) else MeetingCard(phone, page, l.id)
            "table" -> if (still) Told(r) else GridCard(phone, page, l)
            "kanban" -> if (still) Told(r) else KanbanBlock(phone, page, l)
            "database" -> if (still) Told(r) else DataCard(phone, page, l)
            "drive" -> if (still) Told(r) else DriveCard(phone, page, l)
            "equation", "mermaid" -> Drawn(phone, page, l, still)
            "column_list" -> if (still) Told(r) else Columns(phone, page, l, base)
            "template_button" -> if (still) Told(r) else TemplateButton(phone, page, l)
            "file", "audio", "video" -> if (r.file == null && r.way != null) Way(phone, r) else if (r.seen == true && r.kind == "video") Film(phone, r) else if (r.seen == true && r.kind == "file") PdfInPage(phone, page, r) else FileCard(phone, r)
            else -> if (r.way != null) Way(phone, r) else if (r.writable || r.label.isEmpty()) Words(phone, page, l) else Told(r)
        }
    }
}

private val BOX_PAD = 14.dp
private val BOX_GAP = 6.dp
/** With its depth, in line with the words of the callout. */
private val BOX_IN = 20.dp

/** The piece of each callout that goes behind a block of it. */
private fun Modifier.behind(boxes: List<PageState.Box>, grounds: List<Color>, base: Int) = drawBehind {
    val round = androidx.compose.ui.geometry.CornerRadius(12.dp.toPx())
    val none = androidx.compose.ui.geometry.CornerRadius.Zero
    boxes.forEachIndexed { n, b ->
        val under = boxes.take(n).count { it.last }
        val (up, down) = (if (b.first) round else none) to (if (b.last) round else none)
        val foot = if (b.last) (BOX_GAP + (BOX_PAD + BOX_GAP) * under).toPx() else 0f
        val rect = androidx.compose.ui.geometry.RoundRect(((b.depth - base) * 22).dp.toPx() + BOX_IN.toPx() * n, if (b.first) BOX_GAP.toPx() else 0f, size.width - BOX_PAD.toPx() * n, size.height - foot, up, up, down, down)
        drawPath(androidx.compose.ui.graphics.Path().apply { addRoundRect(rect) }, grounds[n])
    }
}

/** The language of the code, which is changed here, and its copy. */
@Composable
private fun CodeHead(phone: Phone, page: PageState, l: Line, still: Boolean) {
    var open by remember { mutableStateOf(false) }
    val c = LocalContext.current
    val now = l.row.language.orEmpty()
    val name = remember(now) { codeLanguage(now) }
    val copied = tr("mobile-copied")
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(name, Modifier.clip(RoundedCornerShape(8.dp)).then(if (page.writable && !still) Modifier.clickable(role = Role.Button) { open = true } else Modifier).padding(14.dp, 9.dp), colors.faint, style = MaterialTheme.typography.labelSmall)
        Spacer(Modifier.weight(1f))
        if (!still) IconBtn("copy", tr("mobile-copy"), size = 36.dp) { c.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Folio", l.text)); phone.notice = copied }
    }
    if (open) Sheet({ open = false }) {
        var ask by remember { mutableStateOf("") }
        val all = remember { codeLanguages() }
        Field(ask, tr("editor-blocks-menu-language"), hint = tr("mobile-search")) { ask = it }
        LazyColumn(Modifier.padding(top = 8.dp).heightIn(max = 420.dp)) {
            items(all.filter { it.name.contains(ask.trim(), true) }, { it.id }) { x -> Item(x.name, onClick = { open = false; page.flush(); page.within { setLanguage(page.id, l.id, x.id) } }) { if (x.id == now) Glyph("check", null, size = 18.dp, tint = colors.accent) } }
        }
    }
}

/** Past this, code is only text: it is painted again with every letter. */
private const val PAINTED = 20_000

private fun runsOf(language: String, text: String) = if (text.length > PAINTED) emptyList() else codeRuns(language, text)

private fun codeInk(look: String, c: Colors) = when (look) {
    "comment" -> c.faint
    "keyword" -> c.accentText
    "string" -> Colors.accents(c.content.red < .5f).getValue("amber")
    "number", "literal" -> Colors.accents(c.content.red < .5f).getValue("violet")
    "removed" -> c.danger
    else -> c.info
}

@Composable
private fun painted(language: String, text: String): AnnotatedString {
    val c = colors
    return remember(language, text, c) { AnnotatedString(text, runsOf(language, text).map { AnnotatedString.Range(SpanStyle(color = codeInk(it.look, c)), it.start.toInt(), it.end.toInt()) }) }
}

/** What the phone does not show yet: what it is. */
@Composable
private fun Told(r: app.folio.core.BlockRow) = Row(
    Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(RoundedCornerShape(12.dp)).background(colors.surface).border(1.dp, colors.line, RoundedCornerShape(12.dp)).padding(14.dp), verticalAlignment = Alignment.CenterVertically,
) {
    Glyph("layers", null, size = 18.dp, tint = colors.faint)
    Text(r.label, Modifier.padding(start = 10.dp), colors.second, maxLines = 3, style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun Mark(content: @Composable () -> Unit) = Box(Modifier.width(26.dp).height(34.dp), Alignment.CenterStart) { content() }

/** The colour of the words of a block: the roles of the desktop (`crates/app/src/appearance.rs`). */
@Composable
internal fun tintOf(role: String): Color? = when (role) {
    "subtle" -> colors.muted
    "primary" -> colors.accentText
    "secondary" -> colors.info
    "tertiary" -> Colors.accents(colors.content.red < .5f).getValue("violet")
    "error" -> colors.danger
    "success" -> colors.accent
    "warning" -> colors.warning
    else -> inkOf(role, colors)
}

/** And that of what is behind them. */
@Composable
internal fun groundOf(role: String): Color? = when (role) {
    "surface", "subtle" -> colors.surface
    "primary" -> colors.accentSoft
    else -> markerOf(role, colors)?.copy(alpha = .5f) ?: tintOf(role)?.copy(alpha = .16f)
}

@Composable
private fun style(l: Line): TextStyle {
    val t = MaterialTheme.typography
    val base = when (l.row.kind) {
        "h1" -> t.headlineMedium.copy(fontSize = 25.sp, lineHeight = 32.sp, color = colors.strong)
        "h2" -> t.titleLarge.copy(fontSize = 21.sp, lineHeight = 28.sp, color = colors.strong)
        "h3" -> t.titleLarge.copy(fontSize = 18.sp, lineHeight = 25.sp, color = colors.strong)
        "code" -> t.bodyMedium.copy(fontFamily = mono, fontSize = 13.5.sp, color = colors.text)
        else -> t.bodyLarge.copy(color = colors.text)
    }.let { b -> val f = l.row.scale; val c = l.row.tint?.let { tintOf(it) } ?: b.color; if (f == 1f) b.copy(color = c) else b.copy(color = c, fontSize = b.fontSize * f, lineHeight = b.lineHeight * f) }
    return if (l.row.done) base.copy(color = colors.faint, textDecoration = TextDecoration.LineThrough) else base
}

/** Hears the Backspace of the keyboard at the start of a block, where there is nothing for the field to delete. */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun Backspace(page: PageState, l: Line, content: @Composable () -> Unit) {
    val hear = remember(l) {
        PlatformTextInputInterceptor { request, next ->
            next.startInputMethod { attrs ->
                object : InputConnectionWrapper(request.createInputConnection(attrs), false) {
                    override fun deleteSurroundingText(before: Int, after: Int) = before > 0 && after == 0 && page.backspace(l) || super.deleteSurroundingText(before, after)
                    override fun deleteSurroundingTextInCodePoints(before: Int, after: Int) = before > 0 && after == 0 && page.backspace(l) || super.deleteSurroundingTextInCodePoints(before, after)
                }
            }
        }
    }
    InterceptPlatformTextInput(hear, content)
}

/** The text of a block: as it looks, or as it is written once it is touched. */
@Composable
private fun Words(phone: Phone, page: PageState, l: Line) {
    val style = style(l)
    val top = when (l.row.kind) { "h1" -> 20.dp; "h2" -> 16.dp; "h3" -> 12.dp; else -> 5.dp }
    val around = Modifier.fillMaxWidth().padding(top = top, bottom = 5.dp).heightIn(min = 24.dp)
    val peers = phone.people.faces.filter { it.block == l.id }
    if (page.focus != l.id || !l.row.writable) {
        val code = l.row.kind == "code"
        val shown = if (code) painted(l.row.language.orEmpty(), l.text) else said(phone, l, rich(l.text) { link -> open(phone, link) })
        val laid = remember { arrayOfNulls<TextLayoutResult>(1) }
        val seen = around.peers(peers, laid) { shownOffset(l.text, shown.text, it) }
        val write = { at: Offset? ->
            if (l.row.writable) {
                val n = at?.let { laid[0]?.getOffsetForPosition(it) } ?: shown.length
                val raw = rawOffset(l.text, shown.text, n)
                l.field = l.field.copy(selection = TextRange(raw.coerceAtMost(l.field.text.length)))
                page.focus = l.id
            }
        }
        Text(
            // What is only read leaves the touch to what it is in.
            shown, if (l.row.writable) seen.pointerInput(l) { detectTapGestures { write(it - Offset(0f, top.toPx())) } }.semantics { onClick { write(null); true } } else seen,
            style = style, inlineContent = formulas(l.text, style.fontSize), onTextLayout = { laid[0] = it },
        )
        return
    }
    val r = remember { FocusRequester() }
    val laid = remember { arrayOfNulls<TextLayoutResult>(1) }
    val drawn = remember { arrayOfNulls<() -> TextLayoutResult?>(1) }
    LaunchedEffect(Unit) { r.requestFocus() }
    val changed = remember(l) { InputTransformation { page.typed(l, this) } }
    val say = tr("mobile-write-hint")
    val c = colors
    val language = l.row.language
    val paint = remember(language, c) { if (language == null) null else OutputTransformation { for (r in runsOf(language, asCharSequence().toString())) addStyle(SpanStyle(color = codeInk(r.look, c)), r.start.toInt(), r.end.toInt()) } }
    Backspace(page, l) { BasicTextField(
        l.state, around.peers(peers, laid, drawn) { shownOffset(l.text, l.text, it) }.onPreviewKeyEvent { it.key == Key.Backspace && it.type == KeyEventType.KeyDown && page.backspace(l) }.focusRequester(r).onFocusChanged { if (!it.isFocused) page.flush() }.semantics { contentDescription = say },
        inputTransformation = changed, outputTransformation = paint, textStyle = style, cursorBrush = SolidColor(colors.accent), onTextLayout = { drawn[0] = it },
        keyboardOptions = KeyboardOptions(if (l.row.kind == "code") KeyboardCapitalization.None else KeyboardCapitalization.Sentences, autoCorrectEnabled = l.row.kind != "code"),
        decorator = { inner -> Box { if (l.text.isEmpty()) Text(say, style = style.copy(color = colors.faint, textDecoration = null)); inner() } },
    ) }
}

/** [text] with what somebody commented on marked: touching it opens the comments. */
@Composable
private fun said(phone: Phone, l: Line, text: AnnotatedString): AnnotatedString {
    val quotes = phone.talks.now?.remarks.orEmpty().filter { it.block == l.id && !it.done && it.quote.isNotBlank() }.map { it.quote }
    val c = colors
    if (quotes.isEmpty()) return text
    return remember(text, quotes, c) {
        buildAnnotatedString {
            append(text)
            for (q in quotes) {
                val words = pieces(q).joinToString("") { it.text }
                val at = text.text.indexOf(words)
                if (words.isNotEmpty() && at >= 0) addLink(LinkAnnotation.Clickable("comment", TextLinkStyles(SpanStyle(background = c.accentSoft, textDecoration = TextDecoration.Underline))) { phone.page?.talk = true }, at, at + words.length)
            }
        }
    }
}

/** The cursors of others over a text: a bar of their colour, with their name for a moment after it moves (`peers.rs` of the desktop). */
@Composable
private fun Modifier.peers(all: List<Face>, laid: Array<TextLayoutResult?>, drawn: Array<(() -> TextLayoutResult?)?>? = null, place: (Int) -> Int): Modifier {
    if (all.isEmpty()) return this
    val names = rememberTextMeasurer()
    val say = MaterialTheme.typography.labelSmall
    val each = all.map { f ->
        key(f.name) {
            val seen = remember { Animatable(1f) }
            LaunchedEffect(f.head) { seen.snapTo(1f); delay(1600); seen.animateTo(0f, tween(260)) }
            Triple(f, personColor(f.color.toInt()), seen)
        }
    }
    return drawWithContent {
        drawContent()
        val t = drawn?.get(0)?.invoke() ?: laid[0] ?: return@drawWithContent
        for ((f, c, seen) in each) {
            val r = t.getCursorRect(place(f.head.toInt()).coerceIn(0, t.layoutInput.text.length))
            drawRect(c, Offset(r.left - 1.dp.toPx(), r.top), Size(2.dp.toPx(), r.height))
            val a = seen.value
            if (a == 0f) continue
            val name = names.measure(f.name, say.copy(color = if (c.luminance() > .4f) Color(0xFF1B1D1A) else Color.White), maxLines = 1)
            // Over the line; under the first one, where there is no room.
            val at = Offset((r.left - 1.dp.toPx()).coerceAtMost(size.width - name.size.width - 8.dp.toPx()).coerceAtLeast(0f), if (r.top < name.size.height) r.bottom else r.top - name.size.height)
            drawRoundRect(c, at, Size(name.size.width + 8.dp.toPx(), name.size.height.toFloat()), CornerRadius(4.dp.toPx()), alpha = a)
            drawText(name, topLeft = at + Offset(4.dp.toPx(), 0f), alpha = a)
        }
    }
}

/** Where byte [head] of [raw] is in [shown], which has no marks. */
internal fun shownOffset(raw: String, shown: String, head: Int): Int {
    val at = raw.encodeToByteArray().let { it.copyOf(head.coerceIn(0, it.size)) }.decodeToString().length
    var i = 0
    for (n in shown.indices) {
        i = raw.indexOf(shown[n], i)
        if (i < 0 || i >= at) return n
        i++
    }
    return shown.length
}

/** Where the [n]th letter of [shown] is in [raw], which has the marks too. */
internal fun rawOffset(raw: String, shown: String, n: Int): Int {
    if (n >= shown.length) return raw.length
    var i = 0
    for (k in 0 until n) {
        val at = raw.indexOf(shown[k], i)
        if (at < 0) return raw.length
        i = at + 1
    }
    return i
}

internal fun open(phone: Phone, link: String) {
    if (link.startsWith("folio:")) return phone.follow(link)
    // Only what a browser, the mail or the dialler opens: a link in a note cannot start any other app, nor call.
    if (link.startsWith("tel:")) runCatching { phone.getApplication<android.app.Application>().startActivity(android.content.Intent(android.content.Intent.ACTION_DIAL, android.net.Uri.parse(link)).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)) }
    if (link.startsWith("https://") || link.startsWith("http://") || link.startsWith("mailto:")) runCatching {
        phone.getApplication<android.app.Application>().startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(link)).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

/** The colours of letters and those of the highlighter, those of `crates/ui/src/tokens.rs`: over light and over dark. */
private val INKS = linkedMapOf(
    "gray" to (Color(0xFF66645F) to Color(0xFFA8A9A0)),
    "brown" to (Color(0xFF87573F) to Color(0xFFCFA48C)),
    "orange" to (Color(0xFFA04D08) to Color(0xFFE8A068)),
    "yellow" to (Color(0xFF7F5C0A) to Color(0xFFDCBB62)),
    "green" to (Color(0xFF356F4A) to Color(0xFF8CC496)),
    "blue" to (Color(0xFF256893) to Color(0xFF88B9E6)),
    "purple" to (Color(0xFF7C4F9D) to Color(0xFFC0A2EA)),
    "pink" to (Color(0xFFA83A74) to Color(0xFFE895C1)),
    "red" to (Color(0xFFB63430) to Color(0xFFF09088)),
)
private val MARKERS = linkedMapOf(
    "yellow" to (Color(0xFFFBE98A) to Color(0xFF5C4E12)),
    "green" to (Color(0xFFC8EDB4) to Color(0xFF2E4B29)),
    "pink" to (Color(0xFFF8C8E2) to Color(0xFF582A47)),
    "blue" to (Color(0xFFC6DAFA) to Color(0xFF24405F)),
    "orange" to (Color(0xFFFBCFA0) to Color(0xFF5E3719)),
    "gray" to (Color(0xFFDEDCD5) to Color(0xFF3D3E39)),
    "brown" to (Color(0xFFE8D3C4) to Color(0xFF4A372B)),
    "purple" to (Color(0xFFDFD0F5) to Color(0xFF412F5C)),
    "red" to (Color(0xFFFAC5BF) to Color(0xFF5F2A28)),
)
val INK_IDS = INKS.keys.toList()
val MARKER_IDS = MARKERS.keys.toList()
private fun Map<String, Pair<Color, Color>>.over(id: String, c: Colors) = this[id]?.let { if (c.content.red < .5f) it.second else it.first }

fun inkOf(id: String, c: Colors): Color? = INKS.over(id, c)
fun markerOf(id: String, c: Colors): Color? = MARKERS.over(id, c)

/** Folio's inline Markdown, as it looks. */
@Composable
fun rich(text: String, onLink: ((String) -> Unit)? = null): AnnotatedString {
    val c = colors
    val mono = mono
    return remember(text, c) {
        buildAnnotatedString {
            for (p in pieces(text)) {
                val lines = listOfNotNull(if (p.strike) TextDecoration.LineThrough else null, if (p.underline) TextDecoration.Underline else null)
                val s = SpanStyle(
                    fontWeight = if (p.bold) FontWeight.Bold else null,
                    fontStyle = if (p.italic) FontStyle.Italic else null,
                    fontFamily = if (p.code) mono else null,
                    background = if (p.code) c.chip else p.highlight?.let { markerOf(it, c) ?: markerOf("yellow", c) } ?: Color.Unspecified,
                    color = p.ink?.let { inkOf(it, c) } ?: if (p.link != null) c.accent else Color.Unspecified,
                    textDecoration = if (lines.isEmpty()) null else TextDecoration.combine(lines),
                )
                if (p.math) { withStyle(SpanStyle(fontFamily = mono)) { appendInlineContent("math:${p.text}", p.text) }; continue }
                val link = p.link
                if (link != null && onLink != null) withLink(LinkAnnotation.Clickable(link, TextLinkStyles(s)) { onLink(link) }) { append(p.text) }
                else withStyle(s) { append(p.text) }
            }
        }
    }
}

/** A picture of the notebook, once it is here. */
@Composable
internal fun pictureOf(phone: Phone, hash: String?, most: Int = 1400): ImageBitmap? {
    val nb = phone.notebook
    val bitmap by produceState<ImageBitmap?>(null, hash, phone.files) {
        if (value == null && hash != null && nb != null) value = withContext(phone.calls) { runCatching { nb.picture(hash) }.getOrNull()?.let { decode(it, most) } }
    }
    return bitmap
}

/** The equations of a text, drawn at its size. Those that do not draw show their source. */
@Composable
private fun formulas(text: String, size: TextUnit): Map<String, InlineTextContent> {
    if ("\\(" !in text) return emptyMap()
    val sources = remember(text) { pieces(text).filter { it.math }.map { it.text }.distinct() }
    val out = HashMap<String, InlineTextContent>()
    for (src in sources) key(src) {
        val d = drawing(false, src)
        val image = d?.image
        if (image != null && d.height > 0f) with(LocalDensity.current) {
            // Drawn for letters of 20: to the size of these, and never taller than the line.
            val by = minOf(size.toDp().value * 1.1f / 20f, size.toDp().value * 1.45f / d.height)
            val (w, h) = (d.width * by).dp to (d.height * by).dp
            out["math:$src"] = InlineTextContent(Placeholder(w.toSp(), h.toSp(), PlaceholderVerticalAlign.TextCenter)) { Image(image, src, Modifier.size(w, h)) }
        }
    }
    return out
}

@Composable
private fun Picture(phone: Phone, hash: String?, label: String, wide: Float) {
    val part by animateFloatAsState(wide, label = "wide")
    val b = pictureOf(phone, hash)
    if (b != null) Box(Modifier.fillMaxWidth(), Alignment.Center) { Image(b, label, Modifier.fillMaxWidth(part).padding(vertical = 8.dp).clip(RoundedCornerShape(12.dp)), contentScale = ContentScale.FillWidth) }
    else Column(Modifier.fillMaxWidth().padding(vertical = 8.dp).clip(RoundedCornerShape(12.dp)).background(colors.surface).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Glyph("image", null, tint = colors.faint)
        Text(tr("mobile-picture-coming"), Modifier.padding(top = 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    }
}

/** Not larger than a screen needs: a photograph whole would fill the memory. */
fun decode(bytes: ByteArray, most: Int = 1400): ImageBitmap? {
    val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
    var by = 1
    while (maxOf(o.outWidth, o.outHeight) / (by * 2) >= most) by *= 2
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = by })?.asImageBitmap()
}
