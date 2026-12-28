package app.folio.ui

import android.graphics.BitmapFactory
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Lent
import app.folio.Phone
import app.folio.Place
import app.folio.QuillState
import app.folio.Within
import app.folio.core.DrawLook
import app.folio.core.Problem
import app.folio.core.QuillAnswer
import app.folio.core.QuillCard
import app.folio.core.QuillChange
import app.folio.core.QuillChatRow
import app.folio.core.QuillCite
import app.folio.core.QuillConn
import app.folio.core.QuillDraw
import app.folio.core.QuillMark
import app.folio.core.QuillMay
import app.folio.core.QuillModels
import app.folio.core.QuillNow
import app.folio.core.QuillProvider
import app.folio.core.QuillRule
import app.folio.core.QuillTurn
import app.folio.core.StepLook
import app.folio.core.pieces
import app.folio.core.tr
import app.folio.said
import app.folio.smaller
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QuillSheet(phone: Phone) {
    val q = phone.quill
    ModalBottomSheet(q::hide, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.raised, contentColor = colors.text) {
        Conversation(phone, Modifier.fillMaxWidth().fillMaxHeight(.94f).padding(horizontal = 16.dp).navigationBarsPadding().imePadding())
    }
}

/** At the right of what is being seen, which goes on being used; [over] it where there is no room. On a half folded screen, its half. */
@Composable
fun QuillBeside(phone: Phone, modifier: Modifier, over: Boolean) {
    val q = phone.quill
    val still = still()
    val whole = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp() }
    val wide = LocalCrease.current?.let { whole - it }?.takeIf { it >= 300.dp } ?: 372.dp
    BackHandler(q.open) { q.hide() }
    AnimatedVisibility(q.open, modifier, if (still) fadeIn(snap()) else expandHorizontally(tween(260, easing = Ease), Alignment.Start) + fadeIn(), if (still) fadeOut(snap()) else shrinkHorizontally(tween(200, easing = Ease), Alignment.Start) + fadeOut()) {
        Row(Modifier.then(if (over) Modifier.shadow(18.dp) else Modifier).width(wide).fillMaxHeight().background(colors.chrome).pointerInput(Unit) { detectTapGestures { } }) {
            VerticalDivider(color = colors.line)
            Conversation(phone, Modifier.weight(1f).fillMaxHeight().padding(start = 14.dp, end = 12.dp, top = 8.dp).navigationBarsPadding().imePadding())
        }
    }
}

@Composable
private fun Conversation(phone: Phone, modifier: Modifier) {
    val q = phone.quill
    var view by remember { mutableStateOf(QuillView.Chat) }
        Column(modifier) {
            Head(phone, q, view) { view = it }
            AnimatedContent(view, Modifier.weight(1f), label = "quill") { v ->
                if (v == QuillView.Chats) Chats(q) { view = QuillView.Chat }
                else if (v == QuillView.Flows) FlowsView(phone, q) { view = QuillView.Chat }
                else Column(Modifier.fillMaxSize()) {
                    if (q.now == null) Pick(phone, Modifier.weight(1f)) else {
                        Turns(phone, q, Modifier.weight(1f))
                        Composer(phone, q) { view = QuillView.Flows }
                    }
                }
            }
        }
}

private enum class QuillView { Chat, Chats, Flows }

@Composable
private fun Head(phone: Phone, q: QuillState, view: QuillView, onView: (QuillView) -> Unit) {
    var more by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        if (view != QuillView.Chat) IconBtn("chevron-left", tr("mobile-back"), size = 40.dp) { onView(QuillView.Chat) }
        else Mascot(34.dp, thinks = q.talk.busy)
        Text(tr(if (view == QuillView.Chats) "mobile-quill-chats" else if (view == QuillView.Flows) "quillui-chat-flows" else if (q.talk.temporary) "mobile-quill-temporary" else "mobile-quill"), Modifier.weight(1f).padding(start = 10.dp), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
        if (view == QuillView.Chat) {
            IconBtn("history", tr("mobile-quill-chats"), size = 42.dp) { onView(QuillView.Chats) }
            IconBtn("plus", tr("mobile-quill-fresh"), size = 42.dp) { q.fresh(false) }
            Box {
                IconBtn("ellipsis", tr("mobile-more"), size = 42.dp) { more = true }
                DropdownMenu(more, { more = false }, shape = RoundedCornerShape(16.dp), containerColor = colors.raised, border = androidx.compose.foundation.BorderStroke(1.dp, colors.lineStrong)) {
                    Column(Modifier.widthIn(max = 260.dp)) {
                        Item(tr("mobile-quill-temporary"), tr("mobile-quill-temporary-sub"), { more = false; q.fresh(true) }, lead = { Lead("eye-off") })
                        Item(tr("quillui-chat-flows"), null, { more = false; onView(QuillView.Flows) }, lead = { Lead("zap") })
                        Item(tr("quillui-memory-crumb"), null, { more = false; q.hide(); phone.go(Place.QuillMemory) }, lead = { Lead("brain") })
                        Item(tr("mobile-quill-settings"), q.now?.place, { more = false; q.hide(); phone.go(Place.Quill) }, lead = { Lead("settings") })
                    }
                }
            }
            if (LocalShape.current != Shape.Phone) IconBtn("x", tr("mobile-close"), size = 42.dp) { q.hide() }
        }
    }
}

// -- the conversation

@Composable
private fun Turns(phone: Phone, q: QuillState, modifier: Modifier) {
    val t = q.talk
    val list = rememberLazyListState()
    // The last line is followed while it is written, unless the person went up to read.
    LaunchedEffect(t) {
        snapshotFlow { t.turns.size to t.turns.lastOrNull() }.collect { (n, _) ->
            val seen = list.layoutInfo.visibleItemsInfo.lastOrNull()
            if (n > 0 && (seen == null || seen.index >= list.layoutInfo.totalItemsCount - 2)) list.scrollToItem(n)
        }
    }
    // A picture takes its room little by little: the buttons under it are seen too.
    LaunchedEffect(t.turns.lastOrNull()?.draws?.map { it.key to it.look }) {
        if (t.turns.lastOrNull()?.draws.isNullOrEmpty()) return@LaunchedEffect
        delay(400)
        val seen = list.layoutInfo.visibleItemsInfo.lastOrNull()
        if (seen != null && seen.index >= t.turns.size - 1) list.animateScrollToItem(t.turns.size, Int.MAX_VALUE / 4)
    }
    // What has to be answered before it goes on is seen whole.
    LaunchedEffect(q.waiting, q.allowed) {
        if (q.waiting != null && !q.allowed && t.turns.isNotEmpty()) { delay(60); list.animateScrollToItem(t.turns.size, Int.MAX_VALUE / 4) }
    }
    if (t.turns.isEmpty()) return Column(modifier.fillMaxWidth().padding(horizontal = 12.dp), Arrangement.Center, Alignment.CenterHorizontally) {
        if (q.waiting != null && !q.allowed) Consent(phone, q)
        else {
            Mascot(92.dp)
            Text(tr(if (t.temporary) "mobile-quill-temporary-sub" else "mobile-quill-empty"), Modifier.padding(top = 14.dp), colors.muted, textAlign = androidx.compose.ui.text.style.TextAlign.Center, style = MaterialTheme.typography.bodyMedium)
        }
    }
    LazyColumn(modifier.fillMaxWidth(), list) {
        itemsIndexed(t.turns) { i, turn -> One(phone, q, turn, i, i == t.turns.lastIndex) }
        item { if (q.waiting != null && !q.allowed) Consent(phone, q) else Spacer(Modifier.size(8.dp)) }
    }
}

/** A question and its answer. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun One(phone: Phone, q: QuillState, t: QuillTurn, at: Int, last: Boolean) {
    var cited by remember { mutableStateOf<QuillCite?>(null) }
    fun to(c: QuillCite) {
        val p = c.page
        val url = c.url
        if (url != null) open(phone, url)
        else if (p == null) cited = if (cited == c) null else c else { if (phone.shape == Shape.Phone) q.hide(); phone.go(Place.Page(p)) }
    }
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        if (t.pictures > 0u) Box(Modifier.align(Alignment.End).padding(bottom = 5.dp)) { Chip(tr("mobile-widget-photo"), "image") }
        SelectionContainer(Modifier.align(Alignment.End).padding(start = 48.dp)) {
            Text(t.question, Modifier.clip(RoundedCornerShape(20.dp, 20.dp, 6.dp, 20.dp)).background(colors.accentSoft).padding(14.dp, 10.dp), colors.strong, style = MaterialTheme.typography.bodyMedium)
        }
        Spacer(Modifier.size(8.dp))
        for (s in t.steps) Row(Modifier.padding(vertical = 3.dp)) {
            Box(Modifier.size(20.dp), Alignment.Center) {
                when (s.look) {
                    StepLook.GOING -> Beat()
                    StepLook.DONE -> Glyph("check", null, size = 14.dp, tint = colors.accent)
                    StepLook.FAILED -> Glyph("x", null, size = 14.dp, tint = colors.faint)
                }
            }
            Column(Modifier.padding(start = 6.dp)) {
                Text(s.line, color = colors.second, style = MaterialTheme.typography.labelMedium)
                s.verdict?.let { Text(it, color = colors.faint, style = MaterialTheme.typography.bodySmall) }
            }
        }
        if (t.text.isNotEmpty() && t.plan == null) SelectionContainer { Answer(t) { link ->
            val n = link.removePrefix("cite:")
            if (n != link) t.cites.firstOrNull { "${it.n}" == n }?.let(::to) else { if (link.startsWith("folio:")) q.hide(); open(phone, link) }
        } }
        t.working?.let { w ->
            if (t.card == null && (t.text.isEmpty() || t.steps.any { it.look == StepLook.GOING })) Row(Modifier.padding(vertical = 4.dp).semantics { liveRegion = LiveRegionMode.Polite }, verticalAlignment = Alignment.CenterVertically) {
                Beat()
                Text(w, Modifier.padding(start = 8.dp), colors.muted, style = MaterialTheme.typography.labelMedium)
            }
        }
        for (d in t.draws) androidx.compose.runtime.key(d.key) { Drawn(phone, q, d) }
        if (t.text.isEmpty() && t.draws.isEmpty() && t.working == null && t.trouble == null && !t.stopped) Text(tr("quillui-draw-none"), color = colors.faint, style = MaterialTheme.typography.bodySmall)
        t.plan?.let { PlanCard(q, it, at, last) }
        t.card?.let { Permission(q::decide, it) }
        for (c in t.changes) Change(phone, q, c)
        t.trouble?.let { e ->
            Column(Modifier.padding(vertical = 6.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(colors.surface).border(1.dp, colors.line, RoundedCornerShape(16.dp)).padding(14.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) { Glyph("circle-alert", null, size = 16.dp, tint = colors.danger); Text(e.title, Modifier.padding(start = 8.dp), colors.strong, style = MaterialTheme.typography.titleSmall) }
                if (e.body.isNotEmpty()) Text(e.body, Modifier.padding(top = 4.dp), colors.second, style = MaterialTheme.typography.labelMedium)
                if (last) Row {
                    if (t.changes.isEmpty()) TextBtn(tr("mobile-retry")) { q.again() }
                    if (e.settings) TextBtn(tr("mobile-settings")) { q.hide(); phone.go(Place.Quill) }
                }
            }
        }
        if (t.stopped) Row(verticalAlignment = Alignment.CenterVertically) {
            Text(tr("mobile-quill-stopped"), color = colors.faint, style = MaterialTheme.typography.bodySmall)
            if (last && t.changes.isEmpty()) TextBtn(tr("mobile-retry")) { q.again() }
        }
        if (t.cites.isNotEmpty()) FlowRow(Modifier.padding(top = 8.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) {
            for (c in t.cites) Chip("${c.n}  ${c.title}", if (c.url != null) "globe" else null, on = cited == c) { to(c) }
        }
        if (t.hints.isNotEmpty()) FlowRow(Modifier.padding(top = 8.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) {
            for (h in t.hints) Chip(h.text, "search") { open(phone, h.url) }
        }
        AnimatedVisibility(cited != null) { cited?.let { Text(it.text, Modifier.padding(top = 6.dp).clip(RoundedCornerShape(12.dp)).background(colors.surface).padding(12.dp), colors.second, style = MaterialTheme.typography.labelMedium) } }
        t.went?.let { w ->
            var all by remember { mutableStateOf(false) }
            Column(Modifier.padding(top = 6.dp).clip(RoundedCornerShape(8.dp)).clickable(t.sent.isNotEmpty(), role = Role.Button) { all = !all }.padding(vertical = 4.dp).animateContentSize()) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Glyph(if (t.left) "cloud" else "smartphone", null, size = 13.dp, tint = colors.faint)
                    Text(w, Modifier.padding(start = 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                }
                if (all) for (l in t.sent) Text(l, Modifier.padding(start = 19.dp, top = 2.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

/** Something is being done. Without animations, it is only there. */
@Composable
internal fun Beat() {
    val still = still()
    val a = if (still) 1f else rememberInfiniteTransition(label = "beat").animateFloat(.25f, 1f, infiniteRepeatable(tween(650, easing = LinearEasing), RepeatMode.Reverse), label = "beat").value
    Box(Modifier.size(8.dp).graphicsLayer { alpha = a }.clip(CircleShape).background(colors.accent))
}

private val LIST = Regex("""^(\s*)([-*+]|\d+[.)])\s+(?:\[([ xX])]\s+)?(.*)$""")
private val HEAD = Regex("""^#{1,6}\s+(.*)$""")
private val CITE = Regex("""\[(\d{1,2})](?!\()""")

/** The Markdown of an answer: paragraphs, headings, lists, quotes and code. */
@Composable
internal fun Answer(t: QuillTurn, onLink: (String) -> Unit) = Marked(t.text, t.cites.map { it.n.toString() }.toSet(), onLink = onLink)

private fun cited(s: String, known: Set<String>) = CITE.replace(s) { m -> if (m.groupValues[1] in known) "[${m.groupValues[1]}](cite:${m.groupValues[1]})" else m.value }

/** What is said of a line: without the numbers of the sources nor the formulas. */
private fun said(line: String) = pieces(line).filter { it.link?.startsWith("cite:") != true && !it.math }.joinToString("") { it.text }

/** What is said of an answer, line by line: [Marked] counts the same letters to light them. */
internal fun spoken(text: String, known: Set<String>): String {
    var code = false
    return text.lines().mapNotNull { l ->
        if (l.trimStart().startsWith("```")) { code = !code; return@mapNotNull null }
        if (code || l.isBlank()) return@mapNotNull null
        said(cited(HEAD.matchEntire(l)?.groupValues?.get(1) ?: LIST.matchEntire(l)?.groupValues?.get(4) ?: l.removePrefix("> "), known))
    }.joinToString("\n")
}

/** A line of which [lit] letters are said, of [long]: the rest is dimmer, and it is kept in sight if it is [follow]ed. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Lit(s: AnnotatedString, lit: Int, long: Int, follow: Boolean, modifier: Modifier, color: Color, style: TextStyle) {
    if (lit >= long && !follow) return Text(s, modifier, color, style = style)
    val faint = colors.faint
    // Its place in what is seen, which has the numbers too.
    val upTo = remember(s, lit) {
        var left = lit
        var i = 0
        while (i < s.length && left > 0) {
            if (s.getLinkAnnotations(i, i + 1).none { ((it.item as? LinkAnnotation.Clickable)?.tag)?.startsWith("cite:") == true } && s.getStringAnnotations(i, i + 1).isEmpty()) left--
            i++
        }
        i
    }
    var look by remember { mutableStateOf<TextLayoutResult?>(null) }
    val see = remember { BringIntoViewRequester() }
    val now = look?.takeIf { lit in 1..long && upTo in 1..it.layoutInput.text.length }?.getLineForOffset(upTo)
    if (follow) LaunchedEffect(now) { now?.let { n -> look?.let { l -> see.bringIntoView(Rect(0f, l.getLineTop(n), 1f, l.getLineBottom(minOf(n + 1, l.lineCount - 1)))) } } }
    Text(remember(s, upTo, faint) { if (upTo >= s.length) s else buildAnnotatedString { append(s); addStyle(SpanStyle(color = faint), upTo, s.length) } }, modifier.bringIntoViewRequester(see), color, onTextLayout = { look = it }, style = style)
}

/** Markdown, as Quill writes it. [known]: the numbers that lead somewhere. [lit]: the letters that are said already. */
@Composable
internal fun Marked(text: String, known: Set<String>, body: TextStyle = MaterialTheme.typography.bodyMedium, lit: Int = Int.MAX_VALUE, follow: Boolean = false, onLink: (String) -> Unit) {
    // Where the line starts in what is said aloud.
    var at = 0
    @Composable fun line(s: String, modifier: Modifier, color: Color, style: TextStyle) {
        val c = cited(s, known)
        val from = at
        val long = remember(c) { said(c).length }
        at += long + 1
        Lit(rich(c, onLink), lit - from, long, follow && lit != Int.MAX_VALUE, modifier, color, style)
    }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(5.dp)) {
        var code: StringBuilder? = null
        @Composable fun block(s: String) = Text(s, Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(colors.sunken).horizontalScroll(rememberScrollState()).padding(12.dp), colors.text, style = body.copy(fontFamily = mono))
        for (l in text.lines()) {
            val c = code
            if (l.trimStart().startsWith("```")) { if (c != null) { block(c.toString().trimEnd()); code = null } else code = StringBuilder(); continue }
            if (c != null) { c.append(l).append('\n'); continue }
            if (l.isBlank()) continue
            HEAD.matchEntire(l)?.let { line(it.groupValues[1], Modifier.padding(top = 6.dp), colors.strong, MaterialTheme.typography.titleSmall) } ?: LIST.matchEntire(l)?.let { m ->
                val (space, mark, box, text) = m.destructured
                Row(Modifier.padding(start = (space.length.coerceAtMost(8) * 6).dp)) {
                    if (box.isNotEmpty()) Glyph(if (box == " ") "square" else "square-check", null, Modifier.padding(top = 3.dp), 15.dp, colors.muted)
                    else Text(if (mark[0].isDigit()) mark else "•", Modifier.widthIn(min = 14.dp), colors.muted, style = body)
                    line(text, Modifier.padding(start = 7.dp), colors.text, body)
                }
            } ?: line(l.removePrefix("> "), Modifier, if (l.startsWith("> ")) colors.second else colors.text, body)
        }
        code?.let { block(it.toString().trimEnd()) }
    }
}

// -- pictures

/** One asked for, being drawn, or there. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Drawn(phone: Phone, q: QuillState, d: QuillDraw) {
    val c = androidx.compose.ui.platform.LocalContext.current
    val scope = rememberCoroutineScope()
    val shape = RoundedCornerShape(16.dp)
    val card = Modifier.fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.line, shape).padding(14.dp)
    var was by remember { mutableStateOf(d.look) }
    // What there is left of the ink is another.
    LaunchedEffect(d.look) { if (was == DrawLook.DRAWING && d.look != was) q.look(); was = d.look }
    AnimatedContent(d.look, Modifier.padding(vertical = 8.dp), label = "picture") { look ->
        when (look) {
            DrawLook.ASKING -> Column(card) {
                Text(tr("quillui-draw-ask"), color = colors.strong, style = MaterialTheme.typography.titleSmall)
                d.what?.let { Text(it, Modifier.padding(top = 4.dp), colors.second, style = MaterialTheme.typography.bodyMedium) }
                Text(q.painter?.cost ?: tr("quillui-draw-nobody"), Modifier.padding(top = 4.dp), colors.muted, style = MaterialTheme.typography.labelMedium)
                Row(Modifier.padding(top = 12.dp), Arrangement.spacedBy(8.dp)) {
                    Btn(tr("quillui-draw-create"), enabled = q.painter != null) { q.draw(d.key) }
                    Btn(tr("quillui-draw-no"), primary = false) { q.drawNo(d.key) }
                }
            }
            DrawLook.DRAWING -> Column {
                Box(Modifier.fillMaxWidth().aspectRatio(d.ratio).clip(shape).background(colors.surface), Alignment.Center) { Beat() }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(tr("quillui-draw-drawing"), color = colors.muted, style = MaterialTheme.typography.labelMedium)
                        q.painter?.stopping?.let { Text(it, color = colors.muted, style = MaterialTheme.typography.labelSmall) }
                    }
                    TextBtn(tr("quillui-draw-stop")) { q.drawStop(d.key) }
                }
            }
            DrawLook.FAILED -> Column(card) {
                Row { Glyph("circle-alert", null, size = 16.dp, tint = colors.danger); Text(d.why.orEmpty(), Modifier.padding(start = 8.dp), colors.strong, style = MaterialTheme.typography.bodyMedium) }
                TextBtn(tr("mobile-retry")) { q.draw(d.key) }
            }
            DrawLook.DONE -> Column {
                val chat = q.talk.chat
                val seen by androidx.compose.runtime.produceState<androidx.compose.ui.graphics.ImageBitmap?>(null, chat, d.key) {
                    value = withContext(Dispatchers.IO) { runCatching { chat?.picture(d.key)?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() } }.getOrNull() }
                }
                fun out(share: Boolean) { scope.launch {
                    val f = withContext(Dispatchers.IO) { runCatching { chat?.picture(d.key)?.let { b -> Lent.out(c, chat.pictureName(d.key)).also { it.writeBytes(b) } } }.getOrNull() }
                    if (f == null || !Lent.show(c, f, share)) phone.notice = tr("quillui-draw-save-failed")
                } }
                Box(Modifier.fillMaxWidth().aspectRatio(seen?.let { it.width.toFloat() / it.height } ?: d.ratio).clip(shape).background(colors.surface).clickable(role = Role.Button) { out(false) }) {
                    seen?.let { Image(it, tr("quillui-draw-badge"), Modifier.fillMaxSize(), contentScale = ContentScale.Crop) }
                    Text(tr("quillui-draw-badge"), Modifier.padding(10.dp).clip(RoundedCornerShape(6.dp)).background(androidx.compose.ui.graphics.Color.Black.copy(alpha = .62f)).padding(8.dp, 3.dp), androidx.compose.ui.graphics.Color.White, style = MaterialTheme.typography.labelSmall)
                }
                FlowRow(Modifier.padding(top = 10.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
                    val page = phone.page
                    val put = d.put
                    if (put != null) Chip(trOf("quillui-draw-put-in", "title" to put), "check", on = true)
                    else if (page != null && phone.writes) Btn(tr("quillui-draw-put")) { q.drawPut(d.key, page.id) }
                    if (q.painter != null) Btn(tr("quillui-draw-more"), primary = false) { q.drawAgain(d.key) }
                    Btn(tr("mobile-file-share"), icon = "share-2", primary = false) { out(true) }
                }
                Text(trOf("mobile-quill-left", "who" to d.by), Modifier.padding(top = 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

// -- what it wants to change, and what it changed

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun Permission(decide: (String, QuillAnswer) -> Unit, c: QuillCard) {
    val shape = RoundedCornerShape(16.dp)
    var answered by remember(c.call) { mutableStateOf(false) }
    fun say(a: QuillAnswer) { if (!answered) { answered = true; decide(c.call, a) } }
    Column(Modifier.padding(vertical = 8.dp).fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, if (c.forever) colors.danger else colors.accent, shape).padding(14.dp).semantics { liveRegion = LiveRegionMode.Polite }) {
        Text(c.title, color = colors.strong, style = MaterialTheme.typography.titleSmall)
        Text(c.into, Modifier.padding(top = 2.dp), colors.muted, style = MaterialTheme.typography.labelMedium)
        Column(Modifier.padding(top = 10.dp).fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(colors.sunken).padding(vertical = 4.dp)) {
            for (l in c.lines) Row(Modifier.fillMaxWidth().background(if (l.mark == QuillMark.ADDED) colors.accentSoft else colors.sunken).padding(horizontal = 10.dp, vertical = 4.dp)) {
                Text(when (l.mark) { QuillMark.ADDED -> "+"; QuillMark.REMOVED -> "−"; QuillMark.SAME -> " " }, Modifier.widthIn(min = 14.dp), if (l.mark == QuillMark.REMOVED) colors.danger else colors.accent, style = MaterialTheme.typography.labelMedium)
                Text(l.text, color = if (l.mark == QuillMark.REMOVED) colors.muted else colors.text, maxLines = 4, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
            }
        }
        c.note?.let { Text(it, Modifier.padding(top = 8.dp), colors.second, style = MaterialTheme.typography.bodySmall) }
        FlowRow(Modifier.padding(top = 12.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
            Btn(tr("quillset-perm-once"), enabled = !answered) { say(QuillAnswer.ONCE) }
            if (c.canAlways) Btn(tr("quillset-perm-always"), primary = false, enabled = !answered) { say(QuillAnswer.ALWAYS) }
            Btn(tr(if (c.onlyNo) "mobile-no" else "quillset-perm-never"), primary = false, enabled = !answered) { say(QuillAnswer.NEVER) }
        }
    }
}

@Composable
private fun Change(phone: Phone, q: QuillState, c: QuillChange) {
    Row(Modifier.padding(vertical = 4.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.surface).border(1.dp, colors.line, RoundedCornerShape(14.dp)).clickable(c.page != null) { c.page?.let { q.hide(); phone.go(Place.Page(it)) } }.padding(start = 12.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph(if (c.undone) "undo-2" else "check", null, size = 16.dp, tint = if (c.undone) colors.faint else colors.accent)
        Column(Modifier.weight(1f).padding(horizontal = 10.dp, vertical = 9.dp)) {
            Text(c.summary, color = if (c.undone) colors.faint else colors.text, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
            Text(if (c.conflict) tr("mobile-quill-conflict") else c.into, color = colors.faint, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
        }
        if (c.undoable && !c.conflict) TextBtn(tr(if (c.undone) "mobile-redo" else "mobile-undo")) { q.undo(c.id, c.undone) }
    }
}

/** Before anything of this notebook leaves the phone. */
@Composable
internal fun Consent(phone: Phone, q: QuillState, onOther: () -> Unit = { q.waiting = null; q.hide() }, by: QuillNow? = q.now, onYes: () -> Unit = { q.allow() }) {
    val now = by ?: return
    val shape = RoundedCornerShape(16.dp)
    Column(Modifier.padding(vertical = 8.dp).fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.accent, shape).padding(16.dp)) {
        if (now.provider == CLOUD) {
            Text(tr("quillset-cloud-before"), color = colors.strong, style = MaterialTheme.typography.titleSmall)
            Text(tr("quillset-cloud-sent") + " " + tr("quillset-cloud-one-of"), Modifier.padding(top = 6.dp, bottom = 8.dp), colors.second, style = MaterialTheme.typography.labelMedium)
            for (w in now.who) Column(Modifier.padding(vertical = 4.dp)) {
                Text(w.name, color = colors.strong, style = MaterialTheme.typography.labelLarge)
                Text(w.about, color = colors.muted, style = MaterialTheme.typography.bodySmall)
            }
            Text(tr("mobile-quill-cloud-again"), Modifier.padding(top = 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        } else {
            Text(trOf("quillset-consent-title-ask", "name" to now.name), color = colors.strong, style = MaterialTheme.typography.titleSmall)
            Text(trOf("mobile-quill-consent", "to" to now.place), Modifier.padding(top = 6.dp), colors.second, style = MaterialTheme.typography.labelMedium)
        }
        Btn(tr("quillset-consent-then-ask"), Modifier.padding(top = 14.dp).fillMaxWidth(), onClick = onYes)
        TextBtn(tr("mobile-quill-other"), Modifier.align(Alignment.CenterHorizontally)) { onOther(); phone.go(Place.Quill) }
    }
}

@Composable
private fun Composer(phone: Phone, q: QuillState, onFlows: () -> Unit) {
    val t = q.talk
    val take = camera(phone) { b, _ -> q.photo = smaller(b) }
    val focus = remember { FocusRequester() }
    val keys = LocalSoftwareKeyboardController.current
    LaunchedEffect(q.typing) { if (q.typing) { q.typing = false; focus.requestFocus(); keys?.show() } }
    val page = q.page
    var plus by remember { mutableStateOf(false) }
    var picking by remember { mutableStateOf(false) }
    if (picking) PagePick(phone, tr("mobile-quill-attach"), null, { picking = false }) { q.attach(it.id) }
    if (plus) Sheet({ plus = false }) {
        Item(tr("mobile-quill-attach"), null, { plus = false; picking = true }, lead = { Lead("file-text") })
        if (q.now?.sees == true) Item(tr("mobile-take-photo"), null, { plus = false; take() }, lead = { Lead("camera") })
        if (q.painter != null) Item(tr("quillui-draw-menu"), null, { plus = false; q.photo = null; q.planning = false; q.drawing = true; q.typing = true }, lead = { Lead("image") })
        Item(tr("quillui-chat-plan"), tr("quillui-chat-plan-tip"), { plus = false; q.drawing = false; q.planning = !q.planning }, lead = { Lead("list-ordered") }) { if (q.planning) Glyph("check", null, size = 18.dp, tint = colors.accent) }
        Item(tr("quillui-chat-flows"), tr("quillui-chat-flows-none"), { plus = false; onFlows() }, lead = { Lead("zap") })
    }
    Column(Modifier.padding(bottom = 10.dp)) {
        AnimatedVisibility(q.drawing) { Row(Modifier.padding(bottom = 6.dp).clip(RoundedCornerShape(14.dp)).background(colors.accentSoft).padding(start = 11.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph("image", null, size = 14.dp, tint = colors.accentText)
            Text(tr("quillui-draw-menu"), Modifier.padding(start = 6.dp), colors.accentText, style = MaterialTheme.typography.labelSmall)
            Text(q.painter?.cost.orEmpty(), Modifier.padding(start = 8.dp), colors.muted, style = MaterialTheme.typography.labelSmall)
            IconBtn("x", tr("common-close"), size = 32.dp) { q.drawing = false }
        } }
        if (!q.drawing && (page != null || q.pages.isNotEmpty() || q.planning)) @OptIn(ExperimentalLayoutApi::class) FlowRow(Modifier.padding(bottom = 6.dp).animateContentSize(), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) {
            if (q.planning) With("list-ordered", tr("quillui-chat-plan"), tr("common-remove")) { q.planning = false }
            if (page != null) With("file-text", page.title.orEmpty(), tr("mobile-quill-page-off")) { q.withPage = false }
            for (p in q.pages) if (p.id != page?.id) With("file-text", p.title, tr("mobile-quill-page-off")) { q.detach(p.id) }
        }
        AnimatedVisibility(q.photo != null) {
            var last by remember { mutableStateOf(q.photo) }
            q.photo?.let { last = it }
            Row(Modifier.padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                val seen = remember(last) { last?.let { runCatching { BitmapFactory.decodeByteArray(it, 0, it.size).asImageBitmap() }.getOrNull() } }
                if (seen != null) Image(seen, tr("mobile-widget-photo"), Modifier.size(58.dp).clip(RoundedCornerShape(12.dp)), contentScale = ContentScale.Crop)
                Text(if (q.blind) trOf("quillui-ctx-no-vision", "name" to q.now?.name.orEmpty()) else "", Modifier.weight(1f).padding(horizontal = 10.dp), colors.danger, style = MaterialTheme.typography.bodySmall)
                IconBtn("x", tr("mobile-quill-photo-off"), size = 40.dp) { q.photo = null }
            }
        }
        Row(verticalAlignment = Alignment.Bottom) {
            if (!q.drawing) IconBtn("plus", tr("mobile-quill-plus"), size = 46.dp) { plus = true }
            val say = tr(if (q.drawing) "quillui-draw-what" else "mobile-quill-hint")
            val style = MaterialTheme.typography.bodyLarge.copy(color = colors.strong)
            BasicTextField(q.draft, { new ->
                // «@» brings a page, wherever a word may start.
                val was = q.draft
                val put = if (new.length == was.length + 1) new.indices.first { it >= was.length || new[it] != was[it] } else -1
                if (!q.drawing && put >= 0 && new[put] == '@' && (put == 0 || new[put - 1].isWhitespace())) picking = true else q.draft = new
            }, Modifier.weight(1f).focusRequester(focus).semantics { contentDescription = say }, textStyle = style, maxLines = 6, cursorBrush = SolidColor(colors.accent)) { inner ->
                Box(Modifier.heightIn(min = 46.dp).clip(RoundedCornerShape(23.dp)).background(colors.content).border(1.dp, colors.lineStrong, RoundedCornerShape(23.dp)).padding(horizontal = 16.dp, vertical = 10.dp), Alignment.CenterStart) {
                    if (q.draft.isEmpty()) Text(say, style = style.copy(color = colors.faint), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    inner()
                }
            }
            Spacer(Modifier.size(8.dp))
            val can = t.busy || (q.draft.isNotBlank() && !q.blind)
            Box(Modifier.size(46.dp).clip(CircleShape).background(if (can) colors.accent else colors.chip).clickable(can, role = Role.Button) { if (t.busy) q.stop() else if (q.drawing) q.picture(q.draft) else q.ask(q.draft) }, Alignment.Center) {
                Glyph(if (t.busy) "square" else "arrow-up", tr(if (t.busy) "mobile-quill-stop" else "mobile-quill-send"), size = if (t.busy) 17.dp else 21.dp, tint = if (can) colors.onAccent else colors.faint)
            }
        }
    }
}

/** Something that goes with the question. */
@Composable
private fun With(icon: String, name: String, off: String, onOff: () -> Unit) = Row(Modifier.clip(RoundedCornerShape(14.dp)).background(colors.accentSoft).padding(start = 11.dp), verticalAlignment = Alignment.CenterVertically) {
    Glyph(icon, null, size = 14.dp, tint = colors.accentText)
    Text(name.ifBlank { tr("mobile-untitled") }, Modifier.widthIn(max = 220.dp).padding(start = 6.dp), colors.accentText, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall)
    IconBtn("x", off, size = 32.dp, onClick = onOff)
}

// -- the chats

@Composable
private fun Chats(q: QuillState, onClose: () -> Unit) {
    var asked by remember { mutableStateOf<QuillChatRow?>(null) }
    if (q.chats.isEmpty()) return Text(tr("mobile-quill-chats-none"), Modifier.padding(6.dp, 20.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
    LazyColumn(Modifier.fillMaxSize()) {
        items(q.chats, { it.id }) { c ->
            Box(Modifier.animateItem()) { Item(c.title.ifBlank { tr("mobile-untitled") }, ago(c.atMs), { q.read(c.id); onClose() }, lead = { Lead("message-square") }) { IconBtn("ellipsis", tr("mobile-more")) { asked = c } } }
        }
    }
    asked?.let { c ->
        var name by remember { mutableStateOf(c.title) }
        Sheet({ asked = null }) {
            Field(name, tr("mobile-quill-chat-name"), onDone = { if (name.isNotBlank()) { asked = null; q.rename(c.id, name) } }) { name = it }
            Spacer(Modifier.size(14.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Btn(tr("mobile-delete"), Modifier.weight(1f), "trash-2", primary = false) { asked = null; q.forget(c.id) }
                Btn(tr("mobile-done"), Modifier.weight(1f), enabled = name.isNotBlank()) { asked = null; if (name != c.title) q.rename(c.id, name) }
            }
        }
    }
}

// -- what it answers with

/** The first time: nothing was chosen. */
@Composable
private fun Pick(phone: Phone, modifier: Modifier) {
    Column(modifier.fillMaxWidth(), Arrangement.Center) {
        Text(tr("mobile-quill-pick"), Modifier.padding(start = 4.dp, bottom = 12.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Card {
            if (phone.quill.cloud?.choices?.isNotEmpty() == true) { CloudRow(phone); Divide() }
            if (phone.quill.gemini.state != Within.No) { NanoRow(phone); Divide() }
            Item(tr("mobile-quill-own-key"), tr("mobile-quill-own-key-sub"), { phone.quill.hide(); phone.go(Place.Quill) }, lead = { Lead("key-round") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
        }
    }
}

/** Quill Cloud and what is left of the ink. Nothing is sold in the phone, nor said where it is. */
@Composable
private fun CloudRow(phone: Phone) {
    val q = phone.quill
    val c = q.cloud ?: return
    var choosing by remember { mutableStateOf(false) }
    val now = q.now?.takeIf { it.provider == CLOUD }
    val left = c.left ?: tr("mobile-quill-cloud-own")
    Item("Quill Cloud", if (now != null) now.model + " · " + left else left, { if (c.choices.size > 1 || now != null) choosing = true else c.choices.firstOrNull()?.let { q.use(CLOUD, null, it.id, null) } }, lead = { Lead("droplet") }) {
        if (now != null) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent)
    }
    if (choosing) Sheet({ choosing = false }) {
        Text("Quill Cloud", Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
        for (m in c.choices) Item(m.name, m.about.ifEmpty { null }, { choosing = false; q.use(CLOUD, null, m.id, null) }) { if (now != null && m.id == c.selected) Glyph("check", null, size = 18.dp, tint = colors.accent) }
        if (now != null) { Divide(); Context(phone, CLOUD) }
        c.more?.let { Text(it, Modifier.padding(6.dp, 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
    }
}

private const val CLOUD = "quill-cloud"

/** Gemini Nano, and what there is to do with it. */
@Composable
private fun NanoRow(phone: Phone) {
    val g = phone.quill.gemini
    val scope = rememberCoroutineScope()
    val now = phone.quill.now?.provider == NANO
    val s = g.state
    Column {
        Item(
            "Gemini Nano",
            when (s) {
                Within.No -> tr("mobile-quill-nano-none")
                Within.Unknown -> tr("mobile-quill-nano-looking")
                Within.Offered -> if (g.failed == 501) tr("mobile-quill-nano-space") else if (g.failed != null) tr("mobile-quill-nano-stopped") else tr("mobile-quill-nano-get")
                is Within.Coming -> tr("mobile-quill-nano-coming")
                Within.Here -> tr("mobile-quill-nano-sub")
            },
            if (s == Within.Here || s == Within.Offered) ({ if (s == Within.Offered) scope.launch { g.bring() } else phone.quill.use(NANO, null, "", null) }) else null,
            lead = { Lead("smartphone") },
        ) { if (now) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent) else if (s == Within.Offered) Glyph("download", null, size = 18.dp, tint = colors.accent) }
        if (s is Within.Coming) {
            val m = Modifier.fillMaxWidth().padding(48.dp, 0.dp, 16.dp, 12.dp)
            val part = s.part
            if (part != null) LinearProgressIndicator({ part }, m, colors.accent, colors.chip) else LinearProgressIndicator(m, colors.accent, colors.chip)
        }
    }
}

private const val NANO = "gemini-nano"

@Composable
fun QuillSettings(phone: Phone) {
    val q = phone.quill
    var list by remember { mutableStateOf<List<QuillProvider>>(emptyList()) }
    var rules by remember { mutableStateOf<List<QuillRule>>(emptyList()) }
    var asked by remember { mutableStateOf<QuillProvider?>(null) }
    var conns by remember { mutableStateOf<List<QuillConn>>(emptyList()) }
    var conn by remember { mutableStateOf<QuillConn?>(null) }
    var adding by remember { mutableStateOf(false) }
    var rule by remember { mutableStateOf<QuillRule?>(null) }
    LaunchedEffect(q.now, conn, asked, phone.synced.now) { phone.call(f = { Triple(quillProviders(), quillRules(), quillConns()) }, then = { list = it.first; rules = it.second; conns = it.third }) }
    LaunchedEffect(Unit) { q.look() }
    Screen(tr("mobile-quill"), phone::goBack) {
        Card { Item(tr("mobile-assist"), tr("mobile-assist-sub"), { phone.go(Place.Assistant) }, lead = { Lead("smartphone") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) } }
        q.cloud?.let { c ->
            Heading(tr("mobile-quill-cloud-account"))
            Card {
                CloudRow(phone)
                if (c.euMatters) { Divide(); Switch(tr("quillset-cloud-eu"), null, c.eu) { q.onlyEu(it) } }
            }
        }
        Heading(tr("mobile-quill-here"))
        Card { NanoRow(phone) }
        if (q.gemini.state != Within.No) Text(tr("mobile-quill-nano-note"), Modifier.padding(6.dp, 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        Heading(tr("mobile-quill-own-key"))
        Card {
            conns.forEachIndexed { i, c ->
                if (i > 0) Divide()
                Item(c.name, listOf(c.model, c.place).filter { it.isNotEmpty() && it != c.name }.joinToString(" · ").ifEmpty { null }, { conn = c }, lead = { Lead("key-round") }) { if (c.now) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent) }
            }
            if (conns.isNotEmpty()) { Divide(); Item(tr("quillset-conn-add"), null, { adding = true }, lead = { Lead("plus") }) }
            // (a key from before the connections is of none)
            list.filter { p -> conns.isEmpty() || (p.ready && conns.none { it.provider == p.id }) }.forEachIndexed { i, p ->
                if (i > 0 || conns.isNotEmpty()) Divide()
                val now = q.now?.takeIf { it.provider == p.id }
                Item(p.name, now?.model?.ifEmpty { null } ?: if (p.recommended) tr("mobile-quill-recommended") + " · " + p.note else p.note, { asked = p }, lead = { Lead(if (p.ready) "key-round" else "cloud") }) { if (now != null) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent) }
            }
        }
        Spacer(Modifier.size(22.dp))
        Card {
            Item(tr("quillset-tasks-section"), null, { phone.go(Place.QuillTasks) }, lead = { Lead("sliders-horizontal") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
            Divide()
            Item(tr("mobile-quill-usage"), null, { phone.go(Place.QuillUsage) }, lead = { Lead("activity") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
            Divide()
            Item(tr("quillui-memory-title"), null, { phone.go(Place.QuillMemory) }, lead = { Lead("brain") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
            Divide()
            Item(tr("quillui-misc-page-external"), null, { phone.go(Place.QuillApps) }, lead = { Lead("puzzle") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
            Divide()
            Item(tr("quillui-misc-page-web"), null, { phone.go(Place.QuillWeb) }, lead = { Lead("globe") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
        }
        Heading(tr("quillset-set-own"))
        Card {
            Column(Modifier.padding(14.dp)) {
                var own by remember { mutableStateOf<String?>(null) }
                LaunchedEffect(phone.synced.now) { phone.call({}, { quillOwn() }) { own = it } }
                own?.let { now -> Kept(now, { t -> phone.call({}, { setQuillOwn(t); quillOwn() }) { own = it } }) { text, done, change -> Field(text, tr("quillset-set-own"), hint = tr("quillset-set-own-hint"), lines = 4, onDone = done, onChange = change) } }
                Text(tr("quillset-set-own-desc"), Modifier.padding(2.dp, 8.dp, 2.dp, 0.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
            }
        }
        Heading(tr("mobile-quill-may"))
        Card {
            rules.forEachIndexed { i, r ->
                if (i > 0) Divide(14.dp)
                Item(r.name, mayName(r.may), if (r.canAlways) ({ rule = r }) else null)
            }
        }
        Spacer(Modifier.size(30.dp))
    }
    asked?.let { ProviderSheet(phone, it, null) { asked = null } }
    conn?.let { c -> list.firstOrNull { it.id == c.provider }?.let { ProviderSheet(phone, it, c) { conn = null } } }
    if (adding) Sheet({ adding = false }) {
        LazyColumn(Modifier.heightIn(max = 560.dp)) {
            items(list, { it.id }) { p -> Item(p.name, p.note.ifEmpty { null }, { adding = false; asked = p.copy(ready = false) }, lead = { Lead("cloud") }) }
        }
    }
    rule?.let { r ->
        Sheet({ rule = null }) {
            Text(r.name, Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            for (m in listOf(QuillMay.ASK, QuillMay.ALWAYS, QuillMay.NEVER)) Item(mayName(m), onClick = {
                rule = null
                phone.call(f = { setQuillRule(r.id, m); quillRules() }, then = { rules = it })
            }) { if (r.may == m) Glyph("check", null, size = 18.dp, tint = colors.accent) }
        }
    }
}

@Composable
private fun mayName(m: QuillMay) = tr(when (m) { QuillMay.ASK -> "mobile-quill-may-ask"; QuillMay.ALWAYS -> "quillset-perm-always"; QuillMay.NEVER -> "quillset-perm-never" })

/** The key of a provider, where it works, and which of its models. [c]: the connection it is, if it is not a new one. */
@Composable
private fun ProviderSheet(phone: Phone, p: QuillProvider, c: QuillConn?, onClose: () -> Unit) {
    var key by remember { mutableStateOf("") }
    var region by remember { mutableStateOf((c?.regions ?: p.regions).firstOrNull()?.id) }
    var models by remember { mutableStateOf<QuillModels?>(null) }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    val id = c?.id ?: p.id
    val ready = c?.ready ?: p.ready
    fun ask() {
        busy = true
        failed = null
        val k = key.ifBlank { null }
        phone.call(failed = { busy = false; failed = it.said }, f = { quillModels(id, region, k) }, then = { busy = false; models = it })
    }
    fun use(m: String) {
        val then = { e: Problem? -> if (e == null) onClose() else failed = e.said }
        if (ready) phone.quill.use(id, region, m, key.ifBlank { null }, then) else phone.quill.connect(p.id, region, m, key, then)
    }
    LaunchedEffect(Unit) { if (ready) ask() }
    // In the order in which they came: choosing one does not move them.
    val regions = remember { p.regions.sortedBy { it.id } }
    Sheet(onClose) {
        if (c != null) Kept(c.name, { t -> phone.call(f = { quillConnRename(c.id, t) }) }) { text, done, change -> Field(text, tr("quillset-conn-name"), hint = p.name, onDone = done, onChange = change) }
        else Text(p.name, color = colors.strong, style = MaterialTheme.typography.titleLarge)
        if (p.note.isNotEmpty()) Text(p.note, Modifier.padding(top = 2.dp), colors.muted, style = MaterialTheme.typography.labelMedium)
        val m = models
        if (m == null) {
            if (regions.size > 1) { Label(tr("mobile-quill-region")); Choose(regions.map { it.name }, regions.indexOfFirst { it.id == region }) { region = regions[it].id } }
            Spacer(Modifier.size(14.dp))
            Field(key, tr("mobile-quill-key"), hint = if (ready) tr("mobile-quill-key-kept") else "", secret = true, error = failed != null, onDone = { if (key.isNotBlank() || ready) ask() }) { key = it; failed = null }
            Failed(failed)
            Text(tr("mobile-quill-key-sub"), Modifier.padding(2.dp, 8.dp, 2.dp, 16.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
            Btn(tr("mobile-quill-continue"), Modifier.fillMaxWidth(), busy = busy, enabled = key.isNotBlank() || ready) { ask() }
        } else {
            Label(tr("mobile-quill-choose-model"))
            Failed(failed)
            LazyColumn(Modifier.weight(1f, false).heightIn(max = 460.dp)) {
                items(m.models, { it.id }) { o -> Item(o.id, o.note.ifEmpty { null }, { use(o.id) }) { if (o.id == m.selected) Glyph("check", null, size = 18.dp, tint = colors.accent) } }
            }
            if (c != null) { Divide(); Context(phone, c.id) }
            Row { TextBtn(tr("mobile-quill-key-change")) { models = null; key = "" } }
        }
        if (ready) TextBtn(tr("mobile-quill-key-forget")) { phone.quill.drop(id); onClose() }
    }
}
