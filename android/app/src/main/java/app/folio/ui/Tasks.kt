package app.folio.ui

import kotlinx.coroutines.withContext
import app.folio.core.trOf
import app.folio.core.TaskMore
import app.folio.core.TaskStep
import app.folio.core.repeatChoices
import app.folio.core.TaskAct
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.runtime.produceState
import androidx.compose.runtime.DisposableEffect
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import android.view.HapticFeedbackConstants
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDefaults
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TimeInput
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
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
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInParent
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.Task
import app.folio.core.tr
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneOffset
import kotlin.math.roundToInt

private val Later = Color(0xFF5F6B93)

@Composable
private fun flagColor(priority: String?): Color? = when (priority) {
    "highest", "high" -> colors.danger
    "medium" -> colors.warning
    "low", "lowest" -> colors.info
    else -> null
}

/** A task in a list. Slid to the left: tomorrow, or done. */
@Composable
fun TaskRow(phone: Phone, t: Task, modifier: Modifier = Modifier) {
    var sheet by remember { mutableStateOf(false) }
    val fade by animateColorAsState(if (t.done) colors.faint else colors.text, label = "done")
    Slid(phone, t, modifier) {
        Row(Modifier.fillMaxWidth().background(colors.surface).clickable { if (t.real) sheet = true else phone.go(Place.Page(t.page)) }.heightIn(min = 54.dp).padding(start = 5.dp, end = 14.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Tick(t.done, t.text) { phone.tick(t) }
            Column(Modifier.weight(1f).padding(start = 3.dp)) {
                Text(rich(t.text), color = fade, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(textDecoration = if (t.done) TextDecoration.LineThrough else null))
                Row {
                    Text(t.pageTitle.ifBlank { tr("mobile-untitled") }, Modifier.weight(1f, false), colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                    val today = LocalDate.now().toString()
                    val at = listOfNotNull(t.due?.takeIf { it.take(10) != today }?.let { dayText(it) }, t.minute?.let(::timeText)).joinToString(" ")
                    if (at.isNotEmpty()) Text(" · $at", color = if (!t.done && t.due!!.take(10) < today) colors.danger else colors.faint, maxLines = 1, style = MaterialTheme.typography.bodySmall)
                }
            }
            flagColor(t.priority)?.let { Glyph("flag", null, size = 16.dp, tint = it) }
        }
    }
    if (sheet) TaskSheet(phone, t) { sheet = false }
}

@Composable
private fun Slid(phone: Phone, task: Task, modifier: Modifier, content: @Composable () -> Unit) {
    val t by rememberUpdatedState(task)
    val scope = rememberCoroutineScope()
    val view = LocalView.current
    val x = remember { Animatable(0f) }
    val open = with(LocalDensity.current) { (if (task.real) 144.dp else 76.dp).toPx() }
    val snap = spring<Float>(.85f, Spring.StiffnessMediumLow)
    fun shut() = scope.launch { x.animateTo(0f, snap) }
    fun tomorrow() { shut(); phone.plan(t, LocalDate.now().plusDays(1).toString() + (t.minute?.let { "T%02d:%02d".format(it.toInt() / 60, it.toInt() % 60) } ?: "")) }
    fun tick() { shut(); phone.tick(t) }
    val (words, done) = tr("mobile-task-tomorrow") to tr(if (task.done) "mobile-task-undo" else "mobile-task-do")
    Box(modifier.fillMaxWidth().semantics { customActions = listOfNotNull(CustomAccessibilityAction(words) { tomorrow(); true }.takeIf { t.real }, CustomAccessibilityAction(done) { tick(); true }) }) {
        if (x.value < 0f) Row(Modifier.matchParentSize(), Arrangement.End) {
            if (task.real) Act("sun", words, Later, Color.White) { tomorrow() }
            Act("check", done, colors.accent, colors.onAccent) { tick() }
        }
        Box(Modifier.offset { IntOffset(x.value.roundToInt(), 0) }.pointerInput(open) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                // To the right it is the section beside, unless this is open.
                val from = x.value
                val go = awaitHorizontalTouchSlopOrCancellation(down.id) { c, over -> if (over < 0f || from < 0f) c.consume() } ?: return@awaitEachGesture
                var at = from
                val far = -size.width * .62f
                var told = false
                horizontalDrag(go.id) { c ->
                    at = (at + c.positionChange().x).coerceAtMost(0f)
                    c.consume()
                    if (!told && at < far) { told = true; view.performHapticFeedback(HapticFeedbackConstants.GESTURE_END) }
                    scope.launch { x.snapTo(at) }
                }
                if (at < far) tick() else scope.launch { x.animateTo(if (at < -open * .45f) -open else 0f, snap) }
            }
        }) { content() }
    }
}

@Composable
private fun Act(icon: String, text: String, back: Color, front: Color, onClick: () -> Unit) {
    Column(Modifier.width(72.dp).fillMaxHeight().background(back).clickable(role = Role.Button, onClick = onClick), Arrangement.Center, Alignment.CenterHorizontally) {
        Glyph(icon, null, size = 18.dp, tint = front)
        Text(text, Modifier.padding(top = 3.dp), front, maxLines = 1, style = MaterialTheme.typography.labelSmall)
    }
}

@Composable
fun Tasks(phone: Phone) {
    var look by rememberSaveable { mutableIntStateOf(0) }
    var text by rememberSaveable { mutableStateOf("") }
    var byPage by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxSize()) {
        Choose(listOf(tr("mobile-today"), tr("mobile-later"), tr("mobile-tasks-all"), tr("mobile-tasks-board")), look, Modifier.padding(16.dp, 12.dp, 16.dp, 2.dp)) { look = it }
        if (phone.open.isNotEmpty() || phone.done.isNotEmpty()) Row(Modifier.padding(16.dp, 8.dp, 16.dp, 0.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Seek(text, tr("mobile-tasks-search"), Modifier.weight(1f)) { text = it }
            if (look != 3) IconBtn(if (byPage) "file-text" else "calendar", tr(if (byPage) "views-tasks-by-page" else "views-tasks-by-date"), on = byPage) { byPage = !byPage }
        }
        val words = text.trim().lowercase()
        val fits = { t: Task -> words.isEmpty() || t.text.lowercase().contains(words) || t.pageTitle.lowercase().contains(words) || t.tags.any { it.lowercase().contains(words) } || t.assignee?.lowercase()?.contains(words) == true }
        if (look == 3) Board(phone, fits) else TaskList(phone, look, byPage, words.isNotEmpty(), fits)
    }
}

@Composable
private fun TaskList(phone: Phone, look: Int, byPage: Boolean, seeking: Boolean, fits: (Task) -> Boolean) {
    val (open, done) = phone.open.filter(fits) to phone.done.filter(fits)
    val today = LocalDate.now().toString()
    val (late, now) = open.filter { it.due != null && it.due!!.take(10) <= today }.partition { it.due!!.take(10) < today }
    val next = open.filter { it.due != null && it.due!!.take(10) > today }
    val groups: List<Pair<String, List<Task>>> = when (look) {
        0 -> listOf(tr("mobile-late") to late, tr("mobile-today") to now + done.filter { d -> d.due?.take(10) == today && now.none { it.block == d.block } })
        1 -> next.groupBy { it.due!!.take(10) }.toSortedMap().map { (d, l) -> dayText(d) to l }
        else -> listOf(tr("mobile-late") to late, tr("mobile-today") to now, tr("mobile-later") to next, tr("mobile-task-no-date") to open.filter { it.due == null }, tr("mobile-done-tasks") to done.filter { d -> open.none { it.block == d.block } })
    }.let { all -> if (!byPage) all else all.flatMap { it.second }.distinctBy { it.block }.groupBy { it.page to it.pageTitle }.map { (p, l) -> p.second.ifBlank { tr("mobile-untitled") } to l } }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, 24.dp)) {
        if (groups.all { it.second.isEmpty() }) item { Box(Modifier.fillMaxWidth().padding(top = 70.dp), Alignment.Center) { Text(tr(if (seeking) "views-tasks-no-match" else if (look == 0) "mobile-today-none" else "mobile-tasks-none"), color = colors.faint) } }
        for ((name, list) in groups) {
            if (list.isEmpty()) continue
            item("- $name") { Text(name, Modifier.padding(top = 18.dp, bottom = 8.dp, start = 2.dp), colors.muted, style = MaterialTheme.typography.labelMedium) }
            itemsIndexed(list, { _, t -> t.block }) { i, t ->
                val (a, b) = (if (i == 0) 18.dp else 0.dp) to (if (i == list.lastIndex) 18.dp else 0.dp)
                Column(Modifier.animateItem().clip(RoundedCornerShape(a, a, b, b)).background(colors.surface)) {
                    if (i > 0) Divide()
                    TaskRow(phone, t)
                }
            }
        }
    }
}

private val COLUMNS = listOf("todo" to "mobile-status-todo", "in_progress" to "mobile-status-doing", "done" to "mobile-status-done")

/** The tasks by how they are. A card held down goes where it is dropped; near the side, the board moves on its own. */
@Composable
private fun Board(phone: Phone, fits: (Task) -> Boolean) {
    val scroll = rememberScrollState()
    val view = LocalView.current
    var held by remember { mutableStateOf<Task?>(null) }
    var finger by remember { mutableStateOf(Offset.Zero) }
    var grip by remember { mutableStateOf(Offset.Zero) }
    var sheet by remember { mutableStateOf<Task?>(null) }
    var whole by remember { mutableStateOf<LayoutCoordinates?>(null) }
    val columns = remember { mutableStateMapOf<String, Rect>() }
    val wide = with(LocalDensity.current) { 236.dp.toPx() }
    // Of what is on the screen: the columns are placed within what slides.
    val over = held?.let { columns.entries.firstOrNull { (_, r) -> finger.x + scroll.value in r.left..r.right }?.key }
    LaunchedEffect(held != null) {
        while (held != null) {
            val w = whole?.size?.width?.toFloat() ?: break
            val edge = w * .14f
            val by = if (finger.x > w - edge) 1 else if (finger.x < edge) -1 else 0
            if (by != 0) scroll.scrollBy(by * 14f)
            delay(16)
        }
    }
    Box(Modifier.fillMaxSize().onGloballyPositioned { whole = it }) {
        Row(Modifier.fillMaxSize().horizontalScroll(scroll).padding(16.dp, 12.dp), Arrangement.spacedBy(10.dp)) {
            for ((status, name) in COLUMNS) {
                val list = (if (status == "done") phone.done.filter { d -> phone.open.none { it.block == d.block } } else phone.open + phone.done).filter { it.status == status && fits(it) }.distinctBy { it.block }.let { if (status == "done") it.take(40) else it }
                val back by animateColorAsState(if (over == status) colors.accentSoft else colors.sunken, label = "over")
                Column(Modifier.width(250.dp).onGloballyPositioned { columns[status] = it.boundsInParent() }.clip(RoundedCornerShape(16.dp)).background(back).padding(horizontal = 7.dp).padding(bottom = 7.dp)) {
                    Row(Modifier.fillMaxWidth().padding(8.dp, 11.dp)) {
                        Text(tr(name), Modifier.weight(1f), colors.strong, style = MaterialTheme.typography.labelMedium)
                        Text("${list.size}", color = colors.faint, style = MaterialTheme.typography.labelMedium)
                    }
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(7.dp)) {
                        items(list, { it.block }) { t ->
                            var here by remember { mutableStateOf<LayoutCoordinates?>(null) }
                            val now by rememberUpdatedState(t)
                            BoardCard(t, Modifier.animateItem().onGloballyPositioned { here = it }.graphicsLayer { alpha = if (held?.block == t.block) .25f else 1f }.pointerInput(t.block) {
                                if (!now.real) return@pointerInput
                                detectDragGesturesAfterLongPress({ at ->
                                    view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                                    held = now
                                    grip = at
                                    finger = here?.let { h -> whole?.localPositionOf(h, at) } ?: at
                                }, {
                                    held?.let { h -> over(columns, finger.x + scroll.value)?.takeIf { it != h.status }?.let { phone.status(h, it) } }
                                    held = null
                                }, { held = null }) { c, by -> c.consume(); finger += by }
                            }) { if (t.real) sheet = t else phone.go(Place.Page(t.page)) }
                        }
                    }
                }
            }
        }
        held?.let { t -> Box(Modifier.offset { IntOffset((finger.x - grip.x).roundToInt(), (finger.y - grip.y).roundToInt()) }.width(with(LocalDensity.current) { wide.toDp() }).graphicsLayer { rotationZ = -2.5f; shadowElevation = 14.dp.toPx(); shape = RoundedCornerShape(12.dp); clip = true }) { BoardCard(t, Modifier, true) {} } }
    }
    sheet?.let { TaskSheet(phone, it) { sheet = null } }
}

private fun over(columns: Map<String, Rect>, x: Float) = columns.entries.firstOrNull { (_, r) -> x in r.left..r.right }?.key

@Composable
private fun BoardCard(t: Task, modifier: Modifier, up: Boolean = false, onClick: () -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    Column(modifier.fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, if (up) colors.accent else colors.line, shape).clickable(onClick = onClick).padding(12.dp, 11.dp)) {
        Text(rich(t.text), color = if (t.done) colors.faint else colors.text, style = MaterialTheme.typography.bodyMedium)
        val chips = listOfNotNull(t.due?.let { "calendar" to dayText(it) + (t.minute?.let { m -> " " + timeText(m) } ?: "") }, priorityName(t.priority)?.let { "flag" to it })
        if (chips.isNotEmpty()) Row(Modifier.padding(top = 8.dp), Arrangement.spacedBy(6.dp)) { for ((icon, text) in chips) Chip(text, icon) }
    }
}

fun priorityName(p: String?): String? = when (p) {
    "highest" -> tr("views-tasks-prio-highest")
    "high" -> tr("mobile-priority-high")
    "medium" -> tr("mobile-priority-medium")
    "low" -> tr("mobile-priority-low")
    "lowest" -> tr("views-tasks-prio-lowest")
    else -> null
}

/** Everything of a task that is changed here. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TaskSheet(phone: Phone, seen: Task, onClose: () -> Unit) {
    val t = (phone.open + phone.done).firstOrNull { it.block == seen.block } ?: seen
    var picking by remember { mutableStateOf(false) }
    var timing by remember { mutableStateOf(false) }
    var moving by remember { mutableStateOf(false) }
    val clock = t.minute?.let { "T%02d:%02d".format(it.toInt() / 60, it.toInt() % 60) }.orEmpty()
    var read by remember { mutableIntStateOf(0) }
    val more by produceState<TaskMore?>(null, t.block, read, phone.edits) { value = withContext(phone.calls) { runCatching { phone.notebook?.taskMore(t.page, t.block) }.getOrNull() } ?: value }
    fun act(what: TaskAct) = phone.notebook?.let { n -> phone.call(f = { n.taskAct(t.page, t.block, what) }, then = { read++; phone.look(); phone.page?.reload() }) }
    Sheet(onClose) {
        Column(Modifier.heightIn(max = 640.dp).verticalScroll(rememberScrollState())) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Tick(t.done, t.text) { phone.tick(t) }
            val m = more
            if (m == null) Text(rich(t.text), Modifier.weight(1f).padding(start = 4.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            else Kept(m.title, { act(TaskAct.Title(it)) }) { text, done, change ->
                val say = tr("views-kanban-sort-title")
                BasicTextField(
                    text, change, Modifier.weight(1f).padding(start = 4.dp).semantics { contentDescription = say }, textStyle = MaterialTheme.typography.titleMedium.copy(color = colors.strong),
                    cursorBrush = SolidColor(colors.accent), keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Done), keyboardActions = KeyboardActions { done() },
                )
            }
        }
        Spacer(Modifier.height(16.dp))
        val now = LocalDate.now()
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), Arrangement.spacedBy(7.dp)) {
            val day = dateOf(t.due)
            Chip(tr("mobile-task-today"), "calendar", day == now) { phone.plan(t, "$now$clock") }
            Chip(tr("mobile-task-tomorrow"), "sun", day == now.plusDays(1)) { phone.plan(t, "${now.plusDays(1)}$clock") }
            val other = day != null && day != now && day != now.plusDays(1)
            Chip(if (other) dayText(t.due!!) else tr("mobile-task-other"), "calendar", other) { picking = true }
            if (day != null) Chip(t.minute?.let(::timeText) ?: tr("mobile-task-time"), "clock", t.minute != null) { timing = !timing }
            if (day != null) Chip(tr("mobile-task-no-date"), "x") { phone.plan(t, null) }
        }
        AnimatedVisibility(timing && t.due != null) {
            val at = rememberTimePickerState(initialHour = t.minute?.let { it.toInt() / 60 } ?: ((LocalTime.now().hour + 1) % 24), initialMinute = t.minute?.let { it.toInt() % 60 } ?: 0, is24Hour = true)
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                TimeInput(at, Modifier.padding(top = 14.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (t.minute != null) TextBtn(tr("mobile-remove")) { timing = false; phone.plan(t, t.due!!.take(10)) }
                    TextBtn(tr("mobile-set")) { timing = false; phone.plan(t, "%sT%02d:%02d".format(t.due!!.take(10), at.hour, at.minute)) }
                }
            }
        }
        Label(tr("mobile-priority"))
        Levels(t.priority) { p -> phone.change { setPriority(t.page, t.block, p) } }
        Label(tr("mobile-status"))
        Choose(COLUMNS.map { tr(it.second) }, COLUMNS.indexOfFirst { it.first == t.status }) { phone.status(t, COLUMNS[it].first) }
        more?.let { TaskAll(it) { a -> act(a) } }
        Spacer(Modifier.height(14.dp))
        Item(tr("mobile-move-to"), onClick = { moving = true }, lead = { Lead("arrow-right") })
        Item(tr("mobile-open-page"), t.pageTitle.ifBlank { tr("mobile-untitled") }, { onClose(); phone.go(Place.Page(t.page)) }, lead = { Lead("file-text") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
        Item(tr("mobile-task-delete"), onClick = { onClose(); phone.change { deleteBlocks(t.page, listOf(t.block)) } }, danger = true, lead = { Lead("trash-2") })
        }
    }
    if (moving) PagePick(phone, tr("mobile-move-to"), t.page, { moving = false }) { to -> phone.change { moveBlocks(t.page, listOf(t.block), to.id) }; onClose() }
    if (picking) DayPicker(dateOf(t.due) ?: LocalDate.now(), { picking = false }) { picking = false; phone.plan(t, "$it$clock") }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DayPicker(day: LocalDate, onClose: () -> Unit, onPick: (LocalDate) -> Unit) {
    val at = rememberDatePickerState(initialSelectedDateMillis = day.atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli())
    val look = DatePickerDefaults.colors(containerColor = colors.raised)
    DatePickerDialog(onClose, { TextBtn(tr("mobile-set")) { at.selectedDateMillis?.let { onPick(Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate()) } ?: onClose() } }, dismissButton = { TextBtn(tr("mobile-cancel"), onClick = onClose) }, colors = look) { DatePicker(at, colors = look) }
}

/** What is written in a field, saved a moment later and at once when it goes. */
@Composable
fun Kept(now: String, save: (String) -> Unit, field: @Composable (String, () -> Unit, (String) -> Unit) -> Unit) {
    var text by remember { mutableStateOf(now) }
    var base by remember { mutableStateOf(now) }
    LaunchedEffect(now) { if (text == base) { text = now; base = now } }
    val send by rememberUpdatedState(save)
    fun keep() { if (text != base) { base = text; send(text) } }
    LaunchedEffect(text) { delay(700); keep() }
    DisposableEffect(Unit) { onDispose { keep() } }
    field(text, ::keep) { text = it }
}

private val LEVELS = listOf(null, "lowest", "low", "medium", "high", "highest")

@Composable
private fun Levels(now: String?, onPick: (String?) -> Unit) = Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), Arrangement.spacedBy(7.dp)) {
    for (p in LEVELS) Chip(priorityName(p) ?: tr("mobile-priority-none"), null, p == now) { onPick(p) }
}

/** What a task has besides its day and how it goes. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TaskAll(m: TaskMore, act: (TaskAct) -> Unit) {
    Spacer(Modifier.height(14.dp))
    if (m.rich) {
        Text(m.description, color = colors.text, style = MaterialTheme.typography.bodyMedium)
        Text(tr("mobile-task-rich"), Modifier.padding(top = 4.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    } else Kept(m.description, { act(TaskAct.Describe(it)) }) { text, _, change -> Field(text, tr("mobile-task-about"), lines = 3, onChange = change) }

    Label(if (m.steps.isEmpty()) tr("views-kanban-subtasks") else trOf("views-kanban-subtasks-n", "n" to m.steps.count { it.done }, "total" to m.steps.size))
    var open by remember { mutableIntStateOf(-1) }
    m.steps.forEachIndexed { i, s ->
        Step(s, i.toUInt(), m.steps.size, open == i, { open = if (open == i) -1 else i }) { a ->
            if (a is TaskAct.MoveStep) open = if (a.up) i - 1 else i + 1
            if (a is TaskAct.DropStep) open = -1
            act(a)
        }
    }
    New(tr("views-kanban-subtask-ph")) { act(TaskAct.AddStep(it)) }

    Label(tr("views-kanban-sheet-repeat"))
    val choices = remember(m.rule, m.ruleDay) { repeatChoices(m.ruleDay, m.rule) }
    var repeating by remember { mutableStateOf(false) }
    Chip(choices.firstOrNull { it.rule == m.rule }?.name ?: tr("cal-sheet-rep-none"), "refresh-cw", m.rule != null) { repeating = !repeating }
    AnimatedVisibility(repeating) { Column { for (c in choices) Item(c.name, onClick = { repeating = false; act(TaskAct.Repeat(c.rule)) }) { if (c.rule == m.rule) Glyph("check", null, size = 17.dp, tint = colors.accent) } } }
    Row(Modifier.padding(top = 14.dp, start = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(tr("views-kanban-sheet-reminder"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyLarge)
        Toggle(m.remind, tr("views-kanban-sheet-reminder")) { act(TaskAct.Remind(it)) }
    }
    Label(tr("views-kanban-sheet-start"))
    DayChip(m.start) { act(TaskAct.Start(it)) }
    Row(Modifier.padding(top = 14.dp), Arrangement.spacedBy(8.dp)) {
        val each = Modifier.weight(1f)
        Kept(m.estimate, { act(TaskAct.Estimate(it)) }) { text, done, change -> Field(text, tr("views-kanban-sheet-estimate"), each, onDone = done, onChange = change) }
        Kept(m.spent, { act(TaskAct.Spent(it)) }) { text, done, change -> Field(text, tr("views-kanban-sheet-spent"), each, onDone = done, onChange = change) }
        Kept(m.points, { act(TaskAct.Points(it)) }) { text, done, change -> Field(text, tr("views-kanban-sheet-points"), each, onDone = done, onChange = change) }
    }

    Label(tr("views-kanban-sheet-tags"))
    if (m.tags.isNotEmpty()) FlowRow(Modifier.fillMaxWidth().padding(bottom = 8.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) { for (g in m.tags) Chip("#$g", "x", true) { act(TaskAct.DropTag(g)) } }
    New(tr("mobile-task-tag")) { act(TaskAct.AddTag(it)) }

    Spacer(Modifier.height(14.dp))
    Kept(m.assignee.orEmpty(), { act(TaskAct.Assign(it.ifBlank { null })) }) { text, done, change -> Field(text, tr("views-kanban-sheet-assignee"), onDone = done, onChange = change) }

    Row(Modifier.padding(top = 14.dp, start = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(tr("views-kanban-sheet-blocked"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyLarge)
        Toggle(m.blocked, tr("views-kanban-sheet-blocked")) { act(TaskAct.Blocked(it)) }
    }
    AnimatedVisibility(m.blocked) { Kept(m.blockedReason, { act(TaskAct.BlockedWhy(it)) }) { text, done, change -> Field(text, tr("views-kanban-reason-ph"), onDone = done, onChange = change) } }
}

/** A day, or none. */
@Composable
internal fun DayChip(day: String?, onPick: (String?) -> Unit) {
    var picking by remember { mutableStateOf(false) }
    Row(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
        Chip(day?.let(::dayText) ?: tr("mobile-task-other"), "calendar", day != null) { picking = true }
        if (day != null) Chip(tr("mobile-task-no-date"), "x") { onPick(null) }
    }
    if (picking) DayPicker(dateOf(day) ?: LocalDate.now(), { picking = false }) { picking = false; onPick("$it") }
}

/** One of the steps. Its name opens the rest of it. */
@Composable
private fun Step(s: TaskStep, n: UInt, of: Int, open: Boolean, onOpen: () -> Unit, act: (TaskAct) -> Unit) = Column {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Tick(s.done, s.title) { act(TaskAct.TickStep(n, s.title)) }
        Column(Modifier.weight(1f).heightIn(min = 44.dp).clickable(onClick = onOpen).padding(start = 3.dp), Arrangement.Center) {
            Text(s.title, color = if (s.done) colors.faint else colors.text, style = MaterialTheme.typography.bodyMedium.copy(textDecoration = if (s.done) TextDecoration.LineThrough else null))
            val about = listOfNotNull(s.due?.let(::dayText), priorityName(s.priority)).joinToString(" · ")
            if (about.isNotEmpty() && !open) Text(about, color = colors.muted, style = MaterialTheme.typography.bodySmall)
        }
        IconBtn("x", tr("mobile-remove") + " " + s.title, size = 40.dp) { act(TaskAct.DropStep(n, s.title)) }
    }
    AnimatedVisibility(open) {
        Column(Modifier.padding(start = 8.dp, bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Kept(s.title, { if (it.isNotBlank()) act(TaskAct.RenameStep(n, s.title, it)) }) { text, done, change -> Field(text, tr("mobile-name"), Modifier.weight(1f), onDone = done, onChange = change) }
                IconBtn("arrow-up", tr("mobile-block-up"), size = 40.dp, enabled = n > 0u) { act(TaskAct.MoveStep(n, s.title, true)) }
                IconBtn("arrow-down", tr("mobile-block-down"), size = 40.dp, enabled = n.toInt() < of - 1) { act(TaskAct.MoveStep(n, s.title, false)) }
            }
            DayChip(s.due) { act(TaskAct.StepDue(n, s.title, it)) }
            Levels(s.priority) { act(TaskAct.StepPriority(n, s.title, it)) }
        }
    }
}

/** A field that empties when what it says is added. */
@Composable
private fun New(label: String, onAdd: (String) -> Unit) {
    var text by remember { mutableStateOf("") }
    fun add() { if (text.isNotBlank()) { onAdd(text.trim()); text = "" } }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Field(text, label, Modifier.weight(1f), last = false, onDone = ::add) { text = it }
        AnimatedVisibility(text.isNotBlank()) { IconBtn("check", tr("mobile-done"), onClick = ::add) }
    }
}
