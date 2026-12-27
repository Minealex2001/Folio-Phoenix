package app.folio.ui

import android.view.HapticFeedbackConstants
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.Kanban
import app.folio.core.KanbanAct
import app.folio.core.KanbanCard
import app.folio.core.KanbanLane
import app.folio.core.Problem
import app.folio.core.Task
import app.folio.core.tr
import app.folio.core.trOf
import app.folio.core.trWith
import app.folio.said
import java.time.LocalDate
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

@Composable
private fun Dot(hex: String?) = Box(Modifier.size(9.dp).clip(CircleShape).background(hex?.let(::paint) ?: colors.faint))

/** A board in a page: its columns and how many there are in each one. Touched, all of it. */
@Composable
fun KanbanBlock(phone: Phone, page: PageState, l: Line) {
    val board by produceState<Kanban?>(null, l.id, page.edited, phone.open, phone.done, phone.desk.turn) {
        value = withContext(phone.calls) { runCatching { phone.notebook?.kanban(page.id, l.id, LocalDate.now().toString()) }.getOrNull() } ?: value
    }
    val b = board ?: return Box(Modifier.height(90.dp))
    val shape = RoundedCornerShape(14.dp)
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable(role = Role.Button) { phone.go(Place.Kanban(page.id, l.id, page.writable)) }.padding(bottom = 12.dp)) {
        Row(Modifier.padding(14.dp, 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph("square-kanban", null, size = 17.dp, tint = colors.accentText)
            Text(tr("views-kanban-board"), Modifier.weight(1f).padding(start = 10.dp), colors.strong, style = MaterialTheme.typography.titleSmall)
            Text(trOf("mobile-kanban-count", "n" to b.lanes.sumOf { it.total.toInt() }), color = colors.faint, style = MaterialTheme.typography.bodySmall)
        }
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp), Arrangement.spacedBy(8.dp)) {
            for (n in b.lanes) Column(Modifier.width(148.dp).clip(RoundedCornerShape(12.dp)).background(colors.sunken).padding(10.dp)) {
                Row(Modifier.padding(bottom = 4.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
                    Dot(n.color)
                    Text(n.name, Modifier.weight(1f), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
                    Text("${n.total}", color = colors.faint, style = MaterialTheme.typography.labelMedium)
                }
                for (c in n.cards.take(3)) Text(c.title.ifBlank { tr("views-tasks-untitled") }, Modifier.padding(top = 5.dp), if (c.done) colors.faint else colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

private class Held(val card: KanbanCard, val lane: String, val grip: Offset, val size: IntSize)

@Composable
fun KanbanScreen(phone: Phone, at: Place.Kanban) {
    val nb = phone.notebook ?: return
    val view = LocalView.current
    val scroll = rememberScrollState()
    var read by remember { mutableIntStateOf(0) }
    var board by remember { mutableStateOf<Kanban?>(null) }
    var held by remember { mutableStateOf<Held?>(null) }
    var finger by remember { mutableStateOf(Offset.Zero) }
    var whole by remember { mutableStateOf<LayoutCoordinates?>(null) }
    val lanes = remember { mutableStateMapOf<String, Rect>() }
    val spots = remember { mutableStateMapOf<Pair<String, String>, Rect>() }
    var open by rememberSaveable { mutableStateOf<String?>(null) }
    var lane by rememberSaveable { mutableStateOf<String?>(null) }
    var into by rememberSaveable { mutableStateOf<String?>(null) }
    var look by rememberSaveable { mutableStateOf(false) }
    var bring by rememberSaveable { mutableStateOf(false) }
    var only by rememberSaveable { mutableStateOf<String?>(null) }
    val today = LocalDate.now().toString()
    val page = phone.tree.firstOrNull { it.id == at.page }
    LaunchedEffect(at, read, only, phone.edits, phone.open, phone.done, phone.desk.turn, today) {
        try {
            board = withContext(phone.calls) { nb.kanban(at.page, at.block, today, only) }
        } catch (e: Problem) {
            phone.notice = e.said
            phone.goBack()
        }
    }
    fun act(what: KanbanAct) = phone.call(f = { nb.kanbanAct(at.page, at.block, today, what, only) }, then = { read++; phone.look(); phone.page?.reload() })
    val b = board

    // Where the card would go: the lane under the finger, and before how many of its cards.
    val over = held?.let { lanes.entries.firstOrNull { (k, r) -> finger.x in r.left..r.right && b?.lanes?.any { it.key == k && it.takes } == true }?.key }
    fun index(to: String): Int {
        val rest = b?.lanes?.firstOrNull { it.key == to }?.cards.orEmpty().filter { it.block != held?.card?.block }
        val seen = rest.mapIndexedNotNull { i, c -> spots[to to c.block]?.let { i to it.center.y } }
        return seen.firstOrNull { it.second > finger.y }?.first ?: (seen.lastOrNull()?.first?.plus(1) ?: 0)
    }
    val place = over?.let(::index)
    LaunchedEffect(held != null) {
        while (held != null) {
            val w = whole?.size?.width?.toFloat() ?: break
            val by = if (finger.x > w * .86f) 1 else if (finger.x < w * .14f) -1 else 0
            if (by != 0) scroll.scrollBy(by * 14f)
            delay(16)
        }
    }

    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("chevron-left", tr("mobile-back")) { phone.goBack() }
            Text(page?.title?.ifBlank { null } ?: tr("views-kanban-board"), Modifier.weight(1f).padding(start = 4.dp), colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
            IconBtn("sliders-horizontal", tr("mobile-kanban-look"), on = only != null) { look = true }
        }
        AnimatedVisibility(only != null) { Row(Modifier.padding(16.dp, 2.dp, 16.dp, 6.dp)) { var last by remember { mutableStateOf(only) }; if (only != null) last = only; Chip(tr(ONLY.first { it.first == last }.second), "x", true) { only = null } } }
        if (b == null) return@Column
        LinkPillRow(phone, at.page, at.block) { if (at.writable) bring = true }
        Box(Modifier.weight(1f).fillMaxWidth().onGloballyPositioned { whole = it }) {
            Row(Modifier.fillMaxSize().horizontalScroll(scroll).padding(16.dp, 6.dp, 16.dp, 0.dp), Arrangement.spacedBy(10.dp)) {
                for (n in b.lanes) key(n.key) {
                    val back by animateColorAsState(if (over == n.key) colors.accentSoft else colors.sunken, label = "over")
                    Column(Modifier.width(262.dp).onGloballyPositioned { c -> whole?.let { lanes[n.key] = it.localBoundingBoxOf(c, false) } }.clip(RoundedCornerShape(16.dp)).background(back).padding(horizontal = 7.dp)) {
                        val touch = if (at.writable && n.column) Modifier.clickable(role = Role.Button) { lane = n.key } else Modifier
                        Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).then(touch).heightIn(min = 46.dp).padding(start = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                            Dot(n.color)
                            Text(n.name, Modifier.weight(1f), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
                            val most = n.limit
                            Text(if (most == null) "${n.total}" else "${n.total}/$most", Modifier.padding(end = if (at.writable && n.takes) 0.dp else 10.dp), if (most != null && n.total > most) colors.danger else colors.faint, style = MaterialTheme.typography.labelMedium)
                            if (at.writable && n.takes) IconBtn("plus", tr("views-kanban-add-card"), size = 40.dp) { into = n.key }
                        }
                        LazyColumn(Modifier.weight(1f, false), verticalArrangement = Arrangement.spacedBy(7.dp), contentPadding = PaddingValues(bottom = 24.dp)) {
                            if (n.cards.isEmpty()) item("none") { Text(tr("views-kanban-lane-empty"), Modifier.padding(8.dp, 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
                            val rest = n.cards.filter { it.block != held?.card?.block }
                            itemsIndexed(n.cards, { _, c -> c.block }) { _, c ->
                                var here by remember { mutableStateOf<LayoutCoordinates?>(null) }
                                val now by rememberUpdatedState(c)
                                val i = rest.indexOf(c)
                                val spot = n.key to c.block
                                DisposableEffect(spot) { onDispose { spots.remove(spot) } }
                                Column(Modifier.animateItem()) {
                                    AnimatedVisibility(over == n.key && i >= 0 && place == i) { Slot() }
                                    val moves = b.lanes.filter { it.takes && it.key != n.key }.map { to ->
                                        val say = trWith("mobile-kanban-to", "name", to.name)
                                        CustomAccessibilityAction(say) { act(KanbanAct.Drop(c.block, n.key, to.key, to.cards.size.toUInt())); true }
                                    }
                                    val drag = if (!at.writable) Modifier else Modifier.semantics { customActions = moves }.pointerInput(spot) {
                                        detectDragGesturesAfterLongPress({ p ->
                                            view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                                            val h = here
                                            finger = h?.let { whole?.localPositionOf(it, p) } ?: p
                                            held = Held(now, n.key, p, h?.size ?: IntSize.Zero)
                                        }, {
                                            val h = held
                                            val to = lanes.entries.firstOrNull { (k, r) -> finger.x in r.left..r.right && board?.lanes?.any { it.key == k && it.takes } == true }?.key
                                            if (h != null && to != null) act(KanbanAct.Drop(h.card.block, h.lane, to, index(to).toUInt()))
                                            held = null
                                        }, { held = null }) { ch, by -> ch.consume(); finger += by }
                                    }
                                    Box(Modifier.onGloballyPositioned { p -> here = p; whole?.let { spots[spot] = it.localBoundingBoxOf(p, false) } }.graphicsLayer { alpha = if (held?.card?.block == c.block) .25f else 1f }.then(drag)) { Face(c, more = { c.ext?.let { e -> CardLink(phone, c, e, at.page, at.block, at.writable) } }) { open = c.block } }
                                    AnimatedVisibility(over == n.key && i >= 0 && i == rest.lastIndex && place == i + 1) { Slot() }
                                }
                            }
                        }
                    }
                }
                if (at.writable && b.group == "status") Box(Modifier.width(190.dp)) { Item(tr("views-kanban-new-column"), onClick = { into = "" }, lead = { Lead("plus") }) }
            }
            held?.let { h ->
                val d = LocalDensity.current
                Box(Modifier.offset { IntOffset((finger.x - h.grip.x).roundToInt(), (finger.y - h.grip.y).roundToInt()) }.width(with(d) { h.size.width.toDp() }).graphicsLayer { rotationZ = -2.5f; shadowElevation = 14.dp.toPx(); shape = RoundedCornerShape(12.dp); clip = true }.clearAndSetSemantics {}) { Face(h.card, true) {} }
            }
        }
    }
    if (b == null) return
    b.lanes.flatMap { it.cards }.firstOrNull { it.block == open }?.let { c ->
        TaskSheet(phone, Task(at.page, page?.title.orEmpty(), c.block, c.title, c.done, c.status, true, c.due, c.minute, c.priority)) { open = null }
    }
    b.lanes.firstOrNull { it.key == lane }?.let { LaneSheet(it, b, { lane = null }, ::act) }
    into?.let { to ->
        var name by remember { mutableStateOf("") }
        val column = to.isEmpty() && b.group == "status"
        val say = tr(if (column) "views-kanban-new-column" else "views-kanban-add-card")
        fun make() {
            if (name.isBlank()) return
            act(if (column) KanbanAct.AddColumn(name) else KanbanAct.Add(to, name))
            // One card after another; a column, only one.
            if (column) into = null else name = ""
        }
        Sheet({ into = null }) {
            Text(if (column) say else say + " · " + b.lanes.firstOrNull { it.key == to }?.name.orEmpty(), Modifier.padding(bottom = 12.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            Field(name, tr("views-kanban-sort-title"), focus = true, last = column, onDone = ::make) { name = it }
            Btn(tr("mobile-canvas-add"), Modifier.fillMaxWidth().padding(top = 14.dp), enabled = name.isNotBlank(), onClick = ::make)
        }
    }
    if (look) LookSheet(b, at.writable, only, { only = it }, { bring = true }, { look = false }, ::act)
    if (bring) BringSheet(phone, at.page, at.block) { bring = false; read++ }
}

/** Where a card would fall. */
@Composable
private fun Slot() = Box(Modifier.fillMaxWidth().padding(vertical = 4.dp).height(3.dp).clip(CircleShape).background(colors.accent))

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Face(c: KanbanCard, up: Boolean = false, more: @Composable () -> Unit = {}, onClick: () -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    Column(Modifier.fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, if (up) colors.accent else colors.line, shape).clickable(role = Role.Button, onClick = onClick).padding(12.dp, 11.dp)) {
        Text(c.title.ifBlank { tr("views-tasks-untitled") }, color = if (c.done) colors.faint else colors.text, style = MaterialTheme.typography.bodyMedium)
        val chips = listOfNotNull(
            c.due?.let { "calendar" to dayText(it) + (c.minute?.let { m -> " " + timeText(m) } ?: "") }, priorityName(c.priority)?.let { "flag" to it },
            if (c.steps > 0u) "circle-check" to "${c.stepsDone}/${c.steps}" else null, c.assignee?.let { "user" to it }, if (c.blocked) "lock" to tr("views-tasks-blocked") else null,
        ) + c.tags.map { null to "#$it" }
        if (chips.isNotEmpty()) FlowRow(Modifier.padding(top = 8.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) { for ((icon, text) in chips) Chip(text, icon) }
        more()
    }
}

/** A column: its name, its colour, its place and how many cards are too many. */
@Composable
private fun LaneSheet(n: KanbanLane, b: Kanban, onClose: () -> Unit, act: (KanbanAct) -> Unit) = Sheet(onClose) {
    val i = b.lanes.indexOfFirst { it.key == n.key }
    Kept(n.name, { if (it.isNotBlank()) act(KanbanAct.RenameColumn(n.key, it)) }) { text, done, change -> Field(text, tr("views-kanban-sort-title"), onDone = done, onChange = change) }
    Label(tr("views-kanban-menu-color"))
    Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(4.dp)) {
        COLORS.forEachIndexed { k, c ->
            val on = c.equals(n.color, true)
            val say = tr("views-kanban-menu-color") + " ${k + 1}"
            Box(Modifier.size(42.dp).clip(CircleShape).clickable(role = Role.RadioButton) { act(KanbanAct.PaintColumn(n.key, c)) }.semantics { contentDescription = say; selected = on }.border(2.dp, if (on) colors.accent else Color.Transparent, CircleShape), Alignment.Center) { Box(Modifier.size(24.dp).clip(CircleShape).background(paint(c) ?: colors.faint)) }
        }
    }
    Label(tr("views-kanban-menu-wip"))
    val most = n.limit?.toInt() ?: 0
    Row(verticalAlignment = Alignment.CenterVertically) {
        IconBtn("minus", tr("mobile-kanban-less"), enabled = most > 0) { act(KanbanAct.LimitColumn(n.key, (most - 1).takeIf { it > 0 }?.toUInt())) }
        Text(if (most == 0) tr("mobile-kanban-no-limit") else "$most", Modifier.padding(horizontal = 12.dp), colors.text, style = MaterialTheme.typography.bodyLarge)
        IconBtn("plus", tr("mobile-kanban-more")) { act(KanbanAct.LimitColumn(n.key, (most + 1).toUInt())) }
    }
    if (i > 0) Item(tr("views-kanban-menu-left"), onClick = { act(KanbanAct.ShiftColumn(n.key, false)) }, lead = { Lead("arrow-left") })
    if (i < b.lanes.lastIndex) Item(tr("views-kanban-menu-right"), onClick = { act(KanbanAct.ShiftColumn(n.key, true)) }, lead = { Lead("arrow-right") })
    if (b.lanes.size > 1) {
        Item(tr("views-kanban-menu-hide"), onClick = { onClose(); act(KanbanAct.HideColumn(n.key, true)) }, lead = { Lead("eye-off") })
        Item(tr("views-kanban-menu-delete-col"), if (n.total > 0u) tr("mobile-kanban-stay") else null, { onClose(); act(KanbanAct.DropColumn(n.key)) }, true, { Lead("trash-2") })
    }
}

/** How the board is seen. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun LookSheet(b: Kanban, writable: Boolean, only: String?, onOnly: (String?) -> Unit, onBring: () -> Unit, onClose: () -> Unit, act: (KanbanAct) -> Unit) = Sheet(onClose) {
    @Composable fun pick(title: String, all: List<Pair<String, String>>, on: String, f: (String) -> Unit) {
        Label(title)
        FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) { for ((k, name) in all) Chip(tr(name), on = k == on) { f(k) } }
    }
    pick(tr("views-kanban-menu-show"), ONLY, only ?: "all") { k -> onOnly(k.takeIf { it != "all" }) }
    if (!writable) return@Sheet
    pick(tr("views-kanban-menu-group-by"), listOf("status", "priority", "assignee", "tag").map { it to "views-kanban-group-$it" }, b.group) { act(KanbanAct.Group(it)) }
    pick(tr("views-kanban-menu-sort-by"), listOf("manual" to "views-kanban-sort-manual", "due" to "views-kanban-group-due", "priority" to "views-kanban-group-priority", "title" to "views-kanban-sort-title"), b.sort) { act(KanbanAct.Sort(it)) }
    Row(Modifier.padding(top = 14.dp, start = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(tr("views-kanban-menu-show-done"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyLarge)
        Toggle(b.showDone, tr("views-kanban-menu-show-done")) { act(KanbanAct.ShowDone(it)) }
    }
    if (b.hidden.isNotEmpty()) {
        Label(tr("views-kanban-menu-hidden"))
        for (n in b.hidden) Item(trWith("views-kanban-menu-show-col", "name", n.name), onClick = { act(KanbanAct.HideColumn(n.key, false)) }, lead = { Lead("eye") })
    }
    Spacer(Modifier.size(8.dp))
    Item(tr("connect-menu"), onClick = { onClose(); onBring() }, lead = { Lead("link") })
}

private val ONLY = listOf("all" to "all", "open" to "open", "done" to "done", "today" to "due-today", "week" to "this-week", "overdue" to "overdue").map { it.first to "views-kanban-preset-${it.second}" }

private val COLORS = listOf("#90A4AE", "#42A5F5", "#66BB6A", "#FFA726", "#AB47BC", "#EF5350", "#26A69A", "#8D6E63")
