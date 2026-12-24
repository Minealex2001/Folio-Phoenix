package app.folio.ui

import android.graphics.BitmapFactory
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateDpAsState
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.START
import app.folio.core.pieces
import app.folio.core.tr
import kotlinx.coroutines.withContext

/** What can be written here, with the names the desktop gives them. */
private val KINDS = listOf(
    Triple("paragraph", "type", "shell-ext-block-paragraph-label"),
    Triple("h1", "heading-1", "shell-ext-block-h1-label"),
    Triple("h2", "heading-2", "shell-ext-block-h2-label"),
    Triple("h3", "heading-3", "shell-ext-block-h3-label"),
    Triple("bullet", "list", "shell-ext-block-bullet-label"),
    Triple("numbered", "list-ordered", "shell-ext-block-numbered-label"),
    Triple("todo", "square-check", "shell-ext-block-todo-label"),
    Triple("quote", "quote", "shell-ext-block-quote-label"),
    Triple("callout", "info", "shell-ext-block-callout-label"),
    Triple("toggle", "chevron-right", "shell-ext-block-toggle-label"),
    Triple("code", "code", "shell-ext-block-code-label"),
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PageScreen(phone: Phone, page: PageState) {
    var menu by remember { mutableStateOf(false) }
    var adding by remember { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    val keyboard = androidx.compose.foundation.layout.WindowInsets.isImeVisible
    var seen by remember { mutableStateOf(false) }
    // The keyboard was put away: nothing is being written.
    LaunchedEffect(keyboard) {
        if (!keyboard && seen) { focus.clearFocus(); page.focus = null }
        seen = keyboard
    }
    Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().height(50.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("chevron-left", tr("mobile-back"), onClick = phone::goBack)
            val up = phone.tree.firstOrNull { it.id == page.id }?.parent?.let { id -> phone.tree.firstOrNull { it.id == id } }
            Text(up?.title.orEmpty(), Modifier.weight(1f).padding(horizontal = 4.dp).then(if (up != null && !up.section) Modifier.clickable { phone.go(Place.Page(up.id)) } else Modifier), colors.faint, maxLines = 1, style = MaterialTheme.typography.labelMedium)
            if (!page.gone) IconBtn("ellipsis", tr("mobile-new")) { menu = true }
        }
        if (page.gone) return@Column Box(Modifier.fillMaxSize(), Alignment.Center) { Text(tr("mobile-page-gone"), color = colors.faint) }
        val title = page.title ?: return@Column
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(20.dp, 8.dp, 20.dp, 40.dp)) {
            item("title") {
                page.icon?.takeIf { i -> i.none { it in 'a'..'z' } }?.let { Text(it, fontSize = 42.sp, lineHeight = 50.sp) }
                Head(page, title)
            }
            items(page.lines, { it.id }) { l -> Box(Modifier.animateItem(fadeInSpec = null)) { Block(phone, page, l) } }
            // Where a page of the tree ends, those that hang from it.
            val below = phone.tree.filter { it.parent == page.id }
            if (below.isNotEmpty()) item("below") {
                Column(Modifier.padding(top = 18.dp)) { Card { below.forEachIndexed { i, p -> if (i > 0) Divide(); Item(p.title.ifBlank { tr("mobile-untitled") }, onClick = { phone.go(Place.Page(p.id)) }, lead = { PageIcon(p.icon); Spacer(Modifier.width(10.dp)) }) } } }
            }
            item("tail") { Box(Modifier.fillMaxWidth().height(220.dp).semantics { contentDescription = tr("mobile-block-add"); onClick { page.tail(); true } }.pointerInput(page) { detectTapGestures { page.tail() } }) }
        }
        AnimatedVisibility(keyboard && page.current != null, enter = expandVertically(), exit = shrinkVertically()) { page.current?.let { Tools(page, it, { adding = true }) { focus.clearFocus(); page.focus = null } } }
    }
    if (menu) Sheet({ menu = false }) {
        Item(tr("mobile-new-page"), onClick = { menu = false; phone.newPage(page.id) }, lead = { Lead("plus") })
        if (page.writable) Item(tr("mobile-delete-page"), onClick = { menu = false; phone.trashPage(page.id) }, danger = true, lead = { Lead("trash-2") })
    }
    if (adding) Kinds(tr("mobile-block-kind"), page.current?.row?.kind, { adding = false }) { k -> page.current?.let { page.kind(it, k) } }
}

@Composable
private fun Kinds(title: String, now: String?, onClose: () -> Unit, onPick: (String) -> Unit) = Sheet(onClose) {
    Text(title, Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
    LazyColumn {
        items(KINDS) { (kind, icon, name) -> Item(tr(name), onClick = { onClose(); onPick(kind) }, lead = { Lead(icon) }) { if (kind == now) Glyph("check", null, size = 18.dp, tint = colors.accent) } }
    }
}

@Composable
private fun Tools(page: PageState, l: Line, onKind: () -> Unit, onHide: () -> Unit) {
    Column(Modifier.background(colors.raised)) {
        androidx.compose.material3.HorizontalDivider(color = colors.lineStrong)
        Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
                if (l.row.task == null) IconBtn(KINDS.firstOrNull { it.first == l.row.kind }?.second ?: "type", tr("mobile-block-kind"), on = true, onClick = onKind)
                if (l.row.kind != "code") {
                    IconBtn("bold", tr("mobile-block-bold")) { page.wrap(l, "**") }
                    IconBtn("italic", tr("mobile-block-italic")) { page.wrap(l, "*") }
                }
                IconBtn("indent-decrease", tr("mobile-block-out"), enabled = l.row.depth > 0u) { page.indent(l, -1) }
                IconBtn("indent-increase", tr("mobile-block-in")) { page.indent(l, 1) }
                IconBtn("arrow-up", tr("mobile-block-up")) { page.shift(l, -1) }
                IconBtn("arrow-down", tr("mobile-block-down")) { page.shift(l, 1) }
                IconBtn("plus", tr("mobile-block-add")) { page.add("paragraph") }
                IconBtn("trash-2", tr("mobile-block-delete")) { page.delete(l) }
            }
            IconBtn("chevron-down", tr("mobile-keyboard-hide"), onClick = onHide)
        }
    }
}

@Composable
private fun Head(page: PageState, title: String) {
    val style = MaterialTheme.typography.headlineMedium.copy(color = colors.strong, fontFamily = serif, fontSize = 30.sp, lineHeight = 36.sp)
    val r = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        if (page.fresh) { page.fresh = false; r.requestFocus() }
    }
    BasicTextField(
        title, { v -> if ('\n' in v) { page.rename(v.replace("\n", "")); page.tail() } else page.rename(v) },
        Modifier.fillMaxWidth().padding(top = 6.dp, bottom = 16.dp).focusRequester(r).semantics { contentDescription = tr("mobile-title-hint") },
        enabled = page.writable, textStyle = style, cursorBrush = SolidColor(colors.accent),
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Next), keyboardActions = KeyboardActions(onNext = { page.tail() }),
    ) { inner -> Box { if (title.isEmpty()) Text(tr("mobile-untitled"), style = style.copy(color = colors.faint)); inner() } }
}

@Composable
private fun Block(phone: Phone, page: PageState, l: Line) {
    val r = l.row
    val left by animateDpAsState((r.depth.toInt().coerceAtMost(8) * 22).dp, label = "depth")
    Row(Modifier.fillMaxWidth().padding(start = left)) {
        when (r.kind) {
            "divider" -> androidx.compose.material3.HorizontalDivider(Modifier.padding(vertical = 14.dp), color = colors.lineStrong)
            "image" -> Picture(phone, r.picture, r.label)
            "bullet" -> { Mark { Box(Modifier.size(6.dp).clip(RoundedCornerShape(3.dp)).background(colors.second)) }; Words(phone, page, l) }
            "numbered" -> { Mark { Text("${r.number}.", color = colors.second, style = MaterialTheme.typography.bodyMedium) }; Words(phone, page, l) }
            "toggle" -> { Mark { Glyph("chevron-down", null, size = 16.dp, tint = colors.faint) }; Words(phone, page, l) }
            "todo", "task" -> {
                Tick(r.done, l.text, Modifier.padding(end = 2.dp), r.kind == "task", page.writable) { page.tick(l) }
                Column(Modifier.weight(1f).padding(top = 5.dp)) {
                    Words(phone, page, l)
                    r.task?.due?.let { Text(dayText(it), color = colors.faint, style = MaterialTheme.typography.bodySmall) }
                }
            }
            "quote" -> { val c = colors.accent; Box(Modifier.fillMaxWidth().padding(vertical = 4.dp).drawBehind { drawRoundRect(c, Offset.Zero, androidx.compose.ui.geometry.Size(3.dp.toPx(), size.height), androidx.compose.ui.geometry.CornerRadius(2.dp.toPx())) }.padding(start = 14.dp)) { Words(phone, page, l) } }
            "callout" -> Row(Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(RoundedCornerShape(12.dp)).background(colors.accentSoft).padding(14.dp, 8.dp)) {
                Box(Modifier.width(28.dp).padding(top = 5.dp)) { r.icon?.takeIf { i -> i.none { it in 'a'..'z' } }?.let { Text(it) } ?: Glyph("info", null, size = 18.dp, tint = colors.accent) }
                Words(phone, page, l)
            }
            "code" -> Box(Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(RoundedCornerShape(12.dp)).background(colors.sunken).border(1.dp, colors.line, RoundedCornerShape(12.dp)).padding(14.dp, 8.dp)) { Words(phone, page, l) }
            else -> if (r.writable || r.label.isEmpty()) Words(phone, page, l) else Row(
                Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(RoundedCornerShape(12.dp)).background(colors.surface).border(1.dp, colors.line, RoundedCornerShape(12.dp)).padding(14.dp), verticalAlignment = Alignment.CenterVertically,
            ) {
                Glyph("layers", null, size = 18.dp, tint = colors.faint)
                Text(r.label, Modifier.padding(start = 10.dp), colors.second, maxLines = 3, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

@Composable
private fun Mark(content: @Composable () -> Unit) = Box(Modifier.width(26.dp).height(34.dp), Alignment.CenterStart) { content() }

@Composable
private fun style(l: Line): TextStyle {
    val t = MaterialTheme.typography
    val base = when (l.row.kind) {
        "h1" -> t.headlineMedium.copy(fontSize = 25.sp, lineHeight = 32.sp, color = colors.strong)
        "h2" -> t.titleLarge.copy(fontSize = 21.sp, lineHeight = 28.sp, color = colors.strong)
        "h3" -> t.titleLarge.copy(fontSize = 18.sp, lineHeight = 25.sp, color = colors.strong)
        "code" -> t.bodyMedium.copy(fontFamily = mono, fontSize = 13.5.sp, color = colors.text)
        else -> t.bodyLarge.copy(color = colors.text)
    }
    return if (l.row.done) base.copy(color = colors.faint, textDecoration = TextDecoration.LineThrough) else base
}

/** Hides [START], and keeps the cursor after it. */
private val Hidden = VisualTransformation { t ->
    TransformedText(t.subSequence(minOf(START.length, t.length), t.length), object : OffsetMapping {
        override fun originalToTransformed(offset: Int) = (offset - START.length).coerceAtLeast(0)
        override fun transformedToOriginal(offset: Int) = (offset + START.length).coerceAtMost(t.length)
    })
}

/** The text of a block: as it looks, or as it is written once it is touched. */
@Composable
private fun Words(phone: Phone, page: PageState, l: Line) {
    val style = style(l)
    val top = when (l.row.kind) { "h1" -> 20.dp; "h2" -> 16.dp; "h3" -> 12.dp; else -> 5.dp }
    val around = Modifier.fillMaxWidth().padding(top = top, bottom = 5.dp).heightIn(min = 24.dp)
    if (page.focus != l.id || !l.row.writable) {
        val code = l.row.kind == "code"
        val shown = if (code) AnnotatedString(l.text) else rich(l.text) { link -> open(phone, link) }
        val laid = remember { arrayOfNulls<TextLayoutResult>(1) }
        val write = { at: Offset? ->
            if (l.row.writable) {
                val n = at?.let { laid[0]?.getOffsetForPosition(it) } ?: shown.length
                val raw = START.length + rawOffset(l.text, shown.text, n)
                l.field = l.field.copy(selection = TextRange(raw.coerceAtMost(l.field.text.length)))
                page.focus = l.id
            }
        }
        Text(
            shown, around.pointerInput(l, l.row.writable) { detectTapGestures { write(it - Offset(0f, top.toPx())) } }.semantics { if (l.row.writable) onClick { write(null); true } },
            style = style, onTextLayout = { laid[0] = it },
        )
        return
    }
    val r = remember { FocusRequester() }
    LaunchedEffect(Unit) { r.requestFocus() }
    BasicTextField(
        l.field, { page.typed(l, it) },
        around.focusRequester(r).onFocusChanged { if (!it.isFocused) page.flush() }.semantics { contentDescription = tr("mobile-write-hint") },
        textStyle = style, cursorBrush = SolidColor(colors.accent), visualTransformation = Hidden,
        keyboardOptions = KeyboardOptions(if (l.row.kind == "code") KeyboardCapitalization.None else KeyboardCapitalization.Sentences, autoCorrectEnabled = l.row.kind != "code"),
    ) { inner -> Box { if (l.text.isEmpty()) Text(tr("mobile-write-hint"), style = style.copy(color = colors.faint, textDecoration = null)); inner() } }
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

private fun open(phone: Phone, link: String) {
    val page = link.removePrefix("folio://open/")
    if (page != link) return phone.go(Place.Page(page.substringBefore('#')))
    // Only what a browser or the mail opens: a link in a note cannot start any other app.
    if (link.startsWith("https://") || link.startsWith("http://") || link.startsWith("mailto:")) runCatching {
        phone.getApplication<android.app.Application>().startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(link)).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

private val MARKER = mapOf("green" to Color(0xFF7DBE6E), "blue" to Color(0xFF6FA8DC), "pink" to Color(0xFFE08BB0), "purple" to Color(0xFFA98BE0), "orange" to Color(0xFFE5A05C))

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
                    background = if (p.code) c.chip else p.highlight?.let { (MARKER[it] ?: Color(0xFFE8C84A)).copy(alpha = .32f) } ?: Color.Unspecified,
                    color = if (p.link != null) c.accent else Color.Unspecified,
                    textDecoration = if (lines.isEmpty()) null else TextDecoration.combine(lines),
                )
                val link = p.link
                if (link != null && onLink != null) withLink(LinkAnnotation.Clickable(link, TextLinkStyles(s)) { onLink(link) }) { append(p.text) }
                else withStyle(s) { append(p.text) }
            }
        }
    }
}

@Composable
private fun Picture(phone: Phone, hash: String?, label: String) {
    val nb = phone.notebook
    val bitmap by produceState<ImageBitmap?>(null, hash, phone.files) {
        if (value == null && hash != null && nb != null) value = withContext(phone.calls) { runCatching { nb.picture(hash) }.getOrNull()?.let(::decode) }
    }
    val b = bitmap
    if (b != null) Image(b, label, Modifier.fillMaxWidth().padding(vertical = 8.dp).clip(RoundedCornerShape(12.dp)), contentScale = ContentScale.FillWidth)
    else Column(Modifier.fillMaxWidth().padding(vertical = 8.dp).clip(RoundedCornerShape(12.dp)).background(colors.surface).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Glyph("image", null, tint = colors.faint)
        Text(tr("mobile-picture-coming"), Modifier.padding(top = 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    }
}

/** Not larger than a screen needs: a photograph whole would fill the memory. */
private fun decode(bytes: ByteArray): ImageBitmap? {
    val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
    var by = 1
    while (maxOf(o.outWidth, o.outHeight) / (by * 2) >= 1400) by *= 2
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = by })?.asImageBitmap()
}
