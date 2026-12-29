package app.folio.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.width
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import app.folio.core.dragEdge
import kotlinx.coroutines.withTimeoutOrNull
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.core.BlockRow
import app.folio.core.Within
import app.folio.core.InnerAct
import app.folio.core.tr
import kotlinx.coroutines.withContext
import java.util.UUID

/** The blocks that hold blocks: columns and the template button. */
@Composable
private fun inside(phone: Phone, page: PageState, l: Line, read: Int = 0): Within? {
    val now by produceState<Within?>(null, l.id, page.edited, phone.files, phone.edits, read) { value = withContext(phone.calls) { runCatching { phone.notebook?.inside(page.id, l.id) }.getOrNull() } ?: value }
    return now
}

/** The columns, side by side where there is room and one after another on a phone; what is written in one is written touching it. */
@Composable
fun Columns(phone: Phone, page: PageState, l: Line, base: Int = 0) {
    var on by rememberSaveable { mutableStateOf<Int?>(null) }
    var read by remember { mutableIntStateOf(0) }
    val now = inside(phone, page, l, read) ?: return Box(Modifier.height(80.dp))
    val say = tr("mobile-edit")
    @Composable fun one(i: Int, modifier: Modifier) {
        val touch = if (page.writable) Modifier.clickable(onClickLabel = say, role = Role.Button) { on = i } else Modifier
        Column(modifier.clip(RoundedCornerShape(12.dp)).background(colors.surface).then(touch).padding(12.dp, 6.dp).heightIn(min = 32.dp)) {
            for (b in now.lists[i]) key(b.id) {
                val lead = b.lead
                if (lead == null) Block(phone, page, remember(b) { Line(b) }, true)
                else for (x in page.inColumn(lead)) key(x.key) { InColumn(phone, page, x, l.row.depth.toInt() + 1) }
            }
        }
    }
    BoxWithConstraints(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        if (maxWidth < SIDES) Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) { for (i in now.lists.indices) one(i, Modifier.fillMaxWidth()) }
        else {
            // While an edge is dragged, where the finger is; then, what is kept.
            var held by remember(now.shares) { mutableStateOf<List<Float>?>(null) }
            val shares = held ?: now.shares
            val wide = with(LocalDensity.current) { (maxWidth - EDGE * (now.lists.size - 1)).toPx() }
            Row(Modifier.fillMaxWidth()) {
                for (i in now.lists.indices) {
                    if (i > 0) Box(Modifier.align(Alignment.CenterVertically).size(EDGE, 96.dp).then(if (!page.writable) Modifier else Modifier.pointerInput(now.shares) {
                        detectHorizontalDragGestures(
                            onDragEnd = { held?.let { s -> page.within({ read++ }) { innerAct(page.id, l.id, InnerAct.Widths(s)) } } },
                            onDragCancel = { held = null },
                        ) { c, by -> c.consume(); held = dragEdge(held ?: now.shares, (i - 1).toUInt(), by / wide) }
                    }), Alignment.Center) { Box(Modifier.width(3.dp).height(28.dp).clip(RoundedCornerShape(2.dp)).background(if (held != null) colors.accent else colors.line)) }
                    one(i, Modifier.weight(shares.getOrElse(i) { 1f }))
                }
            }
        }
    }
    on?.let { i -> if (i in now.lists.indices) InnerSheet(page, l.id, now, i, { read++ }) { on = null } }
}

/** Less than this, one column after another. */
private val SIDES = 560.dp
private val EDGE = 16.dp

/** A block of the page in a column: held, its menu. */
@Composable
private fun InColumn(phone: Phone, page: PageState, l: Line, base: Int) {
    var asked by remember { mutableStateOf(false) }
    val say = tr("mobile-block-menu")
    Box(
        if (!page.writable) Modifier.fillMaxWidth() else Modifier.fillMaxWidth().rightClick(true) { asked = true }
            .semantics { customActions = listOf(CustomAccessibilityAction(say) { asked = true; true }) }
            .pointerInput(l) {
                awaitEachGesture {
                    val start = awaitFirstDown(false, PointerEventPass.Initial)
                    // What is being written keeps it: the system chooses words.
                    if (page.focus == l.id) return@awaitEachGesture
                    val held = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                        while (true) {
                            val c = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == start.id } ?: break
                            if (!c.pressed || (c.position - start.position).getDistance() > viewConfiguration.touchSlop) break
                        }
                    } == null
                    if (!held) return@awaitEachGesture
                    asked = true
                    // The finger that held it does not touch anything else.
                    while (true) { val e = awaitPointerEvent(PointerEventPass.Initial); e.changes.forEach { it.consume() }; if (e.changes.none { it.pressed }) break }
                }
            },
    ) {
        Column { Clashes(phone, page, l.id); Block(phone, page, l, base = base) }
        if (asked) BlockMenu(phone, page, l) { asked = false }
    }
}

@Composable
fun TemplateButton(phone: Phone, page: PageState, l: Line) {
    var open by rememberSaveable { mutableStateOf(false) }
    var read by remember { mutableIntStateOf(0) }
    val now = inside(phone, page, l, read) ?: return Box(Modifier.height(48.dp))
    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        Row(Modifier.weight(1f, false).clip(RoundedCornerShape(12.dp)).background(colors.accentSoft).clickable(page.writable, role = Role.Button) { page.within { pressTemplate(page.id, l.id) } }.heightIn(min = 44.dp).padding(horizontal = 14.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Glyph("layers", null, size = 17.dp, tint = colors.accentText)
            Text(now.label.orEmpty(), color = colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge)
        }
        if (page.writable) IconBtn("pencil", tr("mobile-edit"), size = 44.dp) { open = true }
    }
    if (open) InnerSheet(page, l.id, now, 0, { read++ }) { open = false }
}

/** What a column or a button has, written. */
@Composable
private fun InnerSheet(page: PageState, block: String, now: Within, list: Int, again: () -> Unit, title: String? = null, onClose: () -> Unit) {
    fun act(what: InnerAct) = page.within(again) { innerAct(page.id, block, what) }
    var fresh by remember { mutableStateOf<String?>(null) }
    fun add(after: String?, kind: String): String = UUID.randomUUID().toString().also { fresh = it; act(InnerAct.Add(list.toUInt(), after, it, kind)) }
    Sheet(onClose) {
        Column(Modifier.heightIn(max = 620.dp).verticalScroll(rememberScrollState())) {
            val label = now.label
            if (label == null) Text(title ?: trOf("mobile-column", "n" to list + 1), Modifier.padding(bottom = 8.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            else {
                Kept(label, { act(InnerAct.Label(it)) }) { text, done, change -> Field(text, tr("editor-blocks-comp-tpl-label"), onDone = done, onChange = change) }
                Label(tr("editor-blocks-comp-tpl-inserts-these"))
            }
            for (b in now.lists[list]) key(b.id) {
                // A block of the page is changed where it is seen; from here it only goes.
                if (b.lead != null) Item(b.label.ifEmpty { b.text }, lead = { Lead("layers") }) { IconBtn("trash-2", tr("mobile-block-delete"), size = 40.dp) { page.within(again) { deleteBlock(page.id, b.id) } } }
                else Written(b, fresh == b.id, ::act, list.toUInt()) { rest ->
                    // The Enter of a list goes on with it.
                    val next = add(b.id, if (b.kind in PageState.LISTS) b.kind else "paragraph")
                    if (rest.isNotEmpty()) act(InnerAct.Write(list.toUInt(), next, "", rest))
                }
            }
            Item(tr("editor-blocks-comp-add-block"), onClick = { add(null, "paragraph") }, lead = { Lead("plus") })
            if (label == null && title == null) Item(tr("mobile-insert"), onClick = { onClose(); page.wants = block to list }, lead = { Lead("layout-grid") })
            if (now.grows) Item(tr("mobile-column-add"), onClick = { act(InnerAct.AddColumn) }, lead = { Lead("columns-2") })
            if (label == null && title == null) Item(tr("editor-blocks-ungroup-columns"), onClick = { onClose(); page.within { ungroup(page.id, block) } }, lead = { Lead("list") })
            if (now.shrinks) Item(tr("editor-blocks-comp-remove-column"), onClick = { onClose(); act(InnerAct.DropColumn(list.toUInt())) }, danger = true, lead = { Lead("trash-2") })
            Btn(tr("mobile-done"), Modifier.fillMaxWidth().padding(top = 12.dp), onClick = onClose)
        }
    }
}

private val INSIDE = KINDS.filter { it.first != "toggle" }

@Composable
private fun Written(b: BlockRow, focus: Boolean, act: (InnerAct) -> Unit, list: UInt, onEnter: (String) -> Unit) {
    var kinds by remember { mutableStateOf(false) }
    val here = remember { FocusRequester() }
    LaunchedEffect(focus) { if (focus) here.requestFocus() }
    Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        val k = INSIDE.firstOrNull { it.first == b.kind }
        // (a picture is not made into anything else)
        val picture = b.kind == "image"
        if (picture) Box(Modifier.size(40.dp), Alignment.Center) { Glyph("image", null, size = 18.dp, tint = colors.second) }
        else IconBtn(k?.second ?: "minus", tr("mobile-kind") + (k?.let { ": " + tr(it.third) } ?: ""), size = 40.dp, on = kinds) { kinds = !kinds }
        if (b.kind == "todo") Tick(b.done, b.text.ifBlank { tr("mobile-new-task") }) { act(InnerAct.Tick(list, b.id, !b.done)) }
        if (b.kind != "divider" && !picture) {
            var last by remember { mutableStateOf(b.text) }
            LaunchedEffect(b.text) { last = b.text }
            Kept(b.text, { act(InnerAct.Write(list, b.id, last, it)); last = it }) { text, done, change ->
                val say = k?.let { tr(it.third) }.orEmpty()
                val t = MaterialTheme.typography
                BasicTextField(
                    text, { new -> if (b.kind != "code" && new.count { it == '\n' } > text.count { it == '\n' }) { val at = new.indexOf('\n'); change(new.take(at)); onEnter(new.drop(at + 1)) } else change(new) },
                    Modifier.weight(1f).focusRequester(here).clip(RoundedCornerShape(10.dp)).background(colors.sunken).padding(12.dp, 10.dp).semantics { contentDescription = say },
                    textStyle = (if (b.kind.startsWith("h")) t.titleMedium else t.bodyLarge).copy(color = colors.text), cursorBrush = SolidColor(colors.accent),
                    keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences), keyboardActions = KeyboardActions { done() },
                )
            }
        } else Text(b.label.ifBlank { tr(if (picture) "mobile-kind-image" else "shell-ext-block-divider-label") }, Modifier.weight(1f).padding(horizontal = 12.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
        IconBtn("x", tr("mobile-remove"), size = 40.dp) { act(InnerAct.Drop(list, b.id)) }
    }
    AnimatedVisibility(kinds) {
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(bottom = 6.dp, start = 4.dp), Arrangement.spacedBy(6.dp)) { for ((id, icon, name) in INSIDE) Chip(tr(name), icon, id == b.kind) { kinds = false; act(InnerAct.Kind(list, b.id, id)) } }
    }
}

/** The description of a task: words, or blocks when it has more. */
@Composable
internal fun About(phone: Phone, page: String, block: String, words: String, blocks: Boolean, again: () -> Unit, save: (String) -> Unit) {
    val nb = phone.notebook ?: return
    val scope = rememberCoroutineScope()
    var on by rememberSaveable { mutableStateOf(false) }
    var read by remember { mutableIntStateOf(0) }
    val at = remember(nb, page) { PageState(phone, nb, page, scope) }
    val now by produceState<Within?>(null, block, words, phone.edits, read) { value = withContext(phone.calls) { runCatching { nb.inside(page, block) }.getOrNull() } ?: value }
    val say = tr("mobile-task-about")
    if (blocks) {
        val l = now?.lists?.firstOrNull().orEmpty()
        Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.sunken).clickable(onClickLabel = tr("mobile-edit"), role = Role.Button) { on = true }.padding(12.dp, 6.dp).heightIn(min = 32.dp)) {
            for (b in l) key(b.id) { Block(phone, at, remember(b) { Line(b) }, true) }
        }
    } else Row(verticalAlignment = Alignment.CenterVertically) {
        Kept(words, save) { text, _, change -> Field(text, say, Modifier.weight(1f), lines = 3, onChange = change) }
        IconBtn("type", tr("mobile-format"), size = 44.dp) { on = true }
    }
    now?.let { w -> if (on) InnerSheet(at, block, w, 0, { read++; again() }, say) { on = false } }
}
