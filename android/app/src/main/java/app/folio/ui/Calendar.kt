package app.folio.ui

import android.view.HapticFeedbackConstants
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.core.CalEvent
import app.folio.core.EventDraft
import app.folio.core.Moment
import app.folio.core.Reach
import app.folio.core.Task
import app.folio.core.tr
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.withTimeoutOrNull
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.LocalTime
import java.time.YearMonth
import java.time.format.TextStyle
import java.time.temporal.ChronoUnit
import java.time.temporal.TemporalAdjusters
import java.time.temporal.WeekFields
import java.util.Locale
import kotlin.math.roundToInt

private const val DAY = 1440
private const val MIDDLE = 6000
private val HOUR = 58.dp
private val MARGIN = 50.dp

@Composable
fun colorOf(key: String): Color = when (key) {
    "info" -> colors.info
    "warning" -> colors.warning
    "danger" -> colors.danger
    "violet" -> Color(0xFF9E88D6)
    "success" -> Color(0xFF5FA97C)
    "neutral" -> colors.muted
    else -> colors.accent
}

fun minutes(m: Int): String = timeText((m % DAY).toUInt())

/** «10:00 – 11:30», «Todo el día», with the days if it goes over several. */
fun spanText(e: CalEvent): String {
    val several = e.day != e.lastDay
    return when {
        e.allDay && several -> "${dayText(e.day)} – ${dayText(e.lastDay)}"
        e.allDay -> tr("cal-sheet-row-all-day")
        several -> "${dayText(e.day)} ${minutes(e.minute.toInt())} – ${dayText(e.lastDay)} ${minutes(e.endMinute.toInt())}"
        e.minute == e.endMinute -> minutes(e.minute.toInt())
        else -> "${minutes(e.minute.toInt())} – ${minutes(e.endMinute.toInt())}"
    }
}

fun CalEvent.at() = Moment(id, if (own) "" else calendar, day, minute)
fun CalEvent.draft() = EventDraft(calendar, title, place, notes, day, minute, lastDay, endMinute, allDay, rule, alarms)

/** What is being made or changed. [was]: the time of it that is changed. */
class Editing(val draft: EventDraft, val was: CalEvent? = null)

/** The week, or the whole month, and below what there is in the day. */
@Composable
fun Calendar(phone: Phone) {
    var whole by rememberSaveable { mutableStateOf(false) }
    var editing by remember { mutableStateOf<Editing?>(null) }
    var seen by remember { mutableStateOf<CalEvent?>(null) }
    var task by remember { mutableStateOf<Task?>(null) }
    var list by remember { mutableStateOf(false) }
    val writes = phone.writes
    fun make(from: Int, allDay: Boolean = false) {
        val own = phone.calendars.filter { it.makes }
        val into = own.firstOrNull { it.id == phone.likes.calendar && it.shown } ?: own.firstOrNull { it.shown } ?: own.firstOrNull()
        // Without one, one is made first.
        if (into == null) { list = true; return }
        // (after eleven at night the next hour is tomorrow's)
        val day = phone.day.plusDays((from / DAY).toLong())
        val start = from % DAY
        val to = start + 60
        editing = Editing(EventDraft(into.id, "", "", "", "$day", start.toUInt(), if (to > DAY) "${day.plusDays(1)}" else "$day", (if (to > DAY) to - DAY else to).toUInt(), allDay, null, emptyList()))
    }
    // From a widget, once it is known which calendars there are.
    LaunchedEffect(phone.making, phone.calendarRead) {
        if (!phone.making || phone.calendarRead == 0) return@LaunchedEffect
        phone.making = false
        if (phone.writes) make(if (phone.day == LocalDate.now()) (LocalTime.now().hour + 1) * 60 else 10 * 60)
    }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 8.dp, end = 6.dp, top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            val turn by animateFloatAsState(if (whole) 180f else 0f, label = "turn")
            val say = tr(if (whole) "mobile-cal-week" else "mobile-cal-month")
            Row(Modifier.clip(RoundedCornerShape(12.dp)).clickable(onClickLabel = say, role = Role.Button) { whole = !whole }.heightIn(min = 44.dp).padding(horizontal = 9.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(monthText(phone.day), color = colors.strong, style = MaterialTheme.typography.titleMedium)
                Spacer(Modifier.width(5.dp))
                Glyph("chevron-down", null, Modifier.rotate(turn), 16.dp, colors.faint)
            }
            Spacer(Modifier.weight(1f))
            AnimatedVisibility(phone.day != LocalDate.now()) { Chip(tr("mobile-today")) { phone.see(LocalDate.now()) } }
            IconBtn("list", tr("cal-view-agenda"), on = phone.likes.agenda) { phone.likes.agenda(!phone.likes.agenda) }
            IconBtn("sliders-horizontal", tr("mobile-calendars")) { list = true }
            if (writes) IconBtn("plus", tr("mobile-event-new")) { make(if (phone.day == LocalDate.now()) (LocalTime.now().hour + 1) * 60 else 10 * 60) }
        }
        val first = remember { firstDay() }
        Weekdays(first)
        val marks = marks(phone)
        val still = still()
        AnimatedContent(whole, transitionSpec = { if (still) fadeIn(snap()) togetherWith fadeOut(snap()) else (fadeIn(tween(180)) togetherWith fadeOut(tween(120)) using SizeTransform { _, _ -> spring(.9f, 500f) }) }, label = "month") { month ->
            if (month) Month(phone, first, marks) else Week(phone, first, marks)
        }
        HorizontalDivider(Modifier.padding(top = 6.dp), color = colors.line)
        phone.linked.clashes.firstOrNull()?.let { CalClashCard(phone, it, phone.linked.clashes.size - 1) }
        AnimatedContent(phone.likes.agenda, Modifier.weight(1f), transitionSpec = { fadeIn(if (still) snap() else tween(180)) togetherWith fadeOut(if (still) snap() else tween(120)) }, label = "agenda") { all ->
            if (all) Agenda(phone, { seen = it }, { task = it }, Modifier.fillMaxSize()) else Day(phone, { make(it) }, { seen = it }, { task = it }, Modifier.fillMaxSize())
        }
    }
    seen?.let { e -> EventSheet(phone, e, { seen = null; editing = Editing(e.draft(), e) }) { seen = null } }
    editing?.let { EditSheet(phone, it) { editing = null } }
    task?.let { TaskSheet(phone, it) { task = null } }
    if (list) CalendarsSheet(phone) { list = false }
}

fun firstDay(): DayOfWeek = Locale.getDefault().let { if (it.country.isEmpty()) DayOfWeek.MONDAY else WeekFields.of(it).firstDayOfWeek }

@Composable
fun Weekdays(first: DayOfWeek) = Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp)) {
    for (i in 0L..6L) Text(first.plus(i).getDisplayName(TextStyle.SHORT, tongue()), Modifier.weight(1f), colors.faint, textAlign = TextAlign.Center, maxLines = 1, style = MaterialTheme.typography.labelSmall)
}

fun monthText(d: LocalDate) = d.month.getDisplayName(TextStyle.FULL_STANDALONE, tongue()).replaceFirstChar(Char::uppercase) + if (d.year == LocalDate.now().year) "" else " ${d.year}"

/** The colours of what each day has, three at most. */
@Composable
fun marks(phone: Phone): Map<LocalDate, List<String>> = remember(phone.events, phone.open) {
    val out = HashMap<LocalDate, MutableList<String>>()
    fun put(d: LocalDate, c: String) { out.getOrPut(d) { mutableListOf() }.let { if (it.size < 3 && c !in it) it += c } }
    for (e in phone.events) {
        val (a, z) = LocalDate.parse(e.day) to LocalDate.parse(e.lastDay)
        for (i in 0..minOf(ChronoUnit.DAYS.between(a, z), 62)) put(a.plusDays(i), e.color)
    }
    for (t in phone.open) dateOf(t.due)?.let { put(it, "neutral") }
    out
}

/** What is chosen follows the page, and the page follows what is chosen. */
@Composable
private fun Follow(pager: PagerState, of: Int, seen: (Int) -> Unit) {
    val now by rememberUpdatedState(of)
    LaunchedEffect(of) { if (pager.currentPage != of) { if (kotlin.math.abs(pager.currentPage - of) > 3) pager.scrollToPage(of) else pager.animateScrollToPage(of) } }
    LaunchedEffect(pager.settledPage) { if (pager.settledPage != now && !pager.isScrollInProgress) seen(pager.settledPage) }
}

@Composable
private fun Week(phone: Phone, first: DayOfWeek, marks: Map<LocalDate, List<String>>) {
    val base = remember { LocalDate.now().with(TemporalAdjusters.previousOrSame(first)) }
    val at = MIDDLE + Math.floorDiv(ChronoUnit.DAYS.between(base, phone.day), 7L).toInt()
    val pager = rememberPagerState(at) { MIDDLE * 2 }
    // The same day of the week that comes.
    Follow(pager, at) { phone.see(phone.day.plusWeeks((it - at).toLong())) }
    HorizontalPager(pager) { p ->
        val start = base.plusWeeks((p - MIDDLE).toLong())
        Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp)) { for (i in 0L..6L) Cell(phone, start.plusDays(i), marks, Modifier.weight(1f)) }
    }
}

@Composable
fun Month(phone: Phone, first: DayOfWeek, marks: Map<LocalDate, List<String>>, onDay: (LocalDate) -> Unit = phone::see) {
    val base = remember { YearMonth.now() }
    val at = MIDDLE + ChronoUnit.MONTHS.between(base, YearMonth.from(phone.day)).toInt()
    val pager = rememberPagerState(at) { MIDDLE * 2 }
    Follow(pager, at) { phone.see(phone.day.plusMonths((it - at).toLong())) }
    HorizontalPager(pager, verticalAlignment = Alignment.Top) { p ->
        val month = base.plusMonths((p - MIDDLE).toLong())
        val start = month.atDay(1).with(TemporalAdjusters.previousOrSame(first))
        Column(Modifier.padding(horizontal = 10.dp)) {
            for (w in 0L..5L) Row(Modifier.fillMaxWidth()) { for (i in 0L..6L) start.plusDays(w * 7 + i).let { Cell(phone, it, marks, Modifier.weight(1f), YearMonth.from(it) == month, onDay) } }
        }
    }
}

@Composable
private fun Cell(phone: Phone, d: LocalDate, marks: Map<LocalDate, List<String>>, modifier: Modifier, here: Boolean = true, onDay: (LocalDate) -> Unit = phone::see) {
    val on = d == phone.day
    val today = d == LocalDate.now()
    val back by animateColorAsState(if (on) colors.accent else Color.Transparent, label = "day")
    val front by animateColorAsState(if (on) colors.onAccent else if (today) colors.accent else if (here) colors.text else colors.faint, label = "number")
    val say = longDay(d)
    Column(modifier.clip(RoundedCornerShape(14.dp)).clickable { onDay(d) }.semantics(true) { contentDescription = say; selected = on }.padding(vertical = 3.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.size(34.dp).clip(CircleShape).background(back), Alignment.Center) { Text("${d.dayOfMonth}", color = front, style = if (here) MaterialTheme.typography.titleSmall else MaterialTheme.typography.bodyMedium) }
        Row(Modifier.height(8.dp), Arrangement.spacedBy(3.dp), Alignment.CenterVertically) { for (c in marks[d].orEmpty()) Box(Modifier.size(4.dp).clip(CircleShape).background(colorOf(c))) }
    }
}

/** Something at a time of the day, and the column it has beside what happens meanwhile. */
private class Slot(val from: Int, val to: Int, val event: CalEvent?, val task: Task?) {
    var column = 0
    var columns = 1
    val key get() = event?.key ?: task!!.block
}

private fun placed(all: List<Slot>): List<Slot> {
    val list = all.sortedWith(compareBy({ it.from }, { -it.to }))
    var group = mutableListOf<Slot>()
    var end = -1
    fun close() { val n = (group.maxOfOrNull { it.column } ?: 0) + 1; group.forEach { it.columns = n }; group = mutableListOf() }
    for (s in list) {
        if (s.from >= end) { close(); end = -1 }
        s.column = generateSequence(0) { it + 1 }.first { c -> group.none { it.column == c && it.to > s.from } }
        group += s
        end = maxOf(end, s.to)
    }
    close()
    return list
}

@Composable
private fun Day(phone: Phone, onNew: (Int) -> Unit, onEvent: (CalEvent) -> Unit, onTask: (Task) -> Unit, modifier: Modifier) {
    val day = "${phone.day}"
    val tasks = remember(phone.open, phone.done, day) { (phone.open + phone.done).distinctBy { it.block }.filter { it.due?.take(10) == day } }
    val events = remember(phone.events, day) { phone.events.filter { day in it.day..it.lastDay } }
    fun from(e: CalEvent) = if (e.day == day) e.minute.toInt() else 0
    fun to(e: CalEvent) = if (e.lastDay == day) e.endMinute.toInt() else DAY
    val (long, timed) = events.partition { it.allDay || (it.day != it.lastDay && from(it) == 0 && to(it) == DAY) }
    val slots = remember(events, tasks) {
        placed(timed.map { val a = from(it).coerceAtMost(DAY - 30); Slot(a, maxOf(to(it), a + 30), it, null) } + tasks.filter { it.minute != null }.map { val a = it.minute!!.toInt().coerceAtMost(DAY - 30); Slot(a, a + 30, null, it) })
    }
    val loose = tasks.filter { it.minute == null }
    val hour = with(LocalDensity.current) { HOUR.toPx() }
    val scroll = rememberScrollState()
    val still = still()
    val now by produceState(LocalTime.now()) { while (true) { delay(20_000); value = LocalTime.now() } }
    val today = phone.day == LocalDate.now()
    var ghost by remember(day) { mutableStateOf<Int?>(null) }
    // Where the day begins to have something.
    LaunchedEffect(day, phone.calendarRead) {
        val m = listOfNotNull(slots.minOfOrNull { it.from }, if (today) now.hour * 60 + now.minute else null).minOrNull() ?: (8 * 60)
        val y = ((m - 40).coerceAtLeast(0) / 60f * hour).roundToInt()
        if (still) scroll.scrollTo(y) else scroll.animateScrollTo(y, tween(320))
    }
    // What was just written is seen: at night it would fall under the edge.
    LaunchedEffect(day, phone.kept) {
        val k = phone.kept?.takeIf { it.day == day } ?: return@LaunchedEffect
        if (!k.allDay) {
            val a = (k.minute.toInt() / 60f * hour).roundToInt()
            val b = a + (hour / 2).roundToInt()
            // (the sheet is still leaving and the bar below still coming: there is less room in a moment)
            withTimeoutOrNull(1200) {
                snapshotFlow { scroll.viewportSize to scroll.maxValue }.collectLatest { (room, most) ->
                    val y = (a - (40 / 60f * hour).roundToInt()).coerceIn(0, most)
                    if (a < scroll.value || b > scroll.value + room) { if (still) scroll.scrollTo(y) else scroll.animateScrollTo(y, tween(320)) }
                }
            }
        }
        phone.kept = null
    }
    Column(modifier) {
        if (long.isNotEmpty() || loose.isNotEmpty()) Column(Modifier.heightIn(max = 168.dp).verticalScroll(rememberScrollState()).padding(12.dp, 8.dp), Arrangement.spacedBy(5.dp)) {
            for (e in long) Bar(colorOf(e.color), { onEvent(e) }) { Text(e.title.ifBlank { tr("cal-alarms-event-untitled") }, Modifier.weight(1f), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium) }
            for (t in loose) Bar(colors.muted, { onTask(t) }) {
                Tick(t.done, t.text, Modifier.size(28.dp)) { phone.tick(t) }
                Text(rich(t.text), Modifier.weight(1f).padding(start = 6.dp), if (t.done) colors.faint else colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(textDecoration = if (t.done) TextDecoration.LineThrough else null))
            }
        }
        if (long.isNotEmpty() || loose.isNotEmpty()) HorizontalDivider(color = colors.line)
        val writes by rememberUpdatedState(phone.writes)
        val make by rememberUpdatedState(onNew)
        Box(Modifier.fillMaxSize().verticalScroll(scroll).padding(top = 10.dp, bottom = 20.dp)) {
            val line = colors.line
            BoxWithConstraints(
                Modifier.fillMaxWidth().height(HOUR * 24).drawBehind {
                    for (h in 0..24) drawRect(line, Offset(MARGIN.toPx(), h * HOUR.toPx()), Size(size.width - MARGIN.toPx(), 1.dp.toPx()))
                }.pointerInput(day) {
                    // The first touch shows where it would go; the second makes it.
                    detectTapGestures { p -> ghost = if (!writes || ghost != null) null else ((p.y / hour * 2).toInt() * 30).coerceIn(0, DAY - 30) }
                },
            ) {
                for (h in 1..23) Text("$h:00", Modifier.width(MARGIN - 8.dp).offset(y = HOUR * h - 8.dp), colors.faint, textAlign = TextAlign.End, style = MaterialTheme.typography.bodySmall)
                val room = maxWidth - MARGIN - 10.dp
                for (s in slots) androidx.compose.runtime.key(s.key) { Block(phone, s, room, hour, { s.event?.let(onEvent) ?: onTask(s.task!!) }) }
                ghost?.let { g ->
                    val say = tr("mobile-event-new")
                    Row(
                        Modifier.offset(MARGIN + 2.dp, HOUR * (g / 60f)).width(room).height(HOUR - 2.dp).clip(RoundedCornerShape(10.dp)).background(colors.accentSoft).border(1.5.dp, colors.accent, RoundedCornerShape(10.dp))
                            .clickable(role = Role.Button) { ghost = null; make(g) }.padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Glyph("plus", null, size = 16.dp, tint = colors.accent)
                        Text("$say · ${minutes(g)}", Modifier.padding(start = 8.dp), colors.accentText, style = MaterialTheme.typography.labelMedium)
                    }
                }
                if (today) Row(Modifier.fillMaxWidth().offset(MARGIN - 5.dp, HOUR * ((now.hour * 60 + now.minute) / 60f) - 5.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(10.dp).clip(CircleShape).background(colors.danger))
                    Box(Modifier.width(room + 6.dp).height(2.dp).background(colors.danger))
                }
            }
        }
    }
}

@Composable
private fun Bar(color: Color, onClick: () -> Unit, content: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth().clip(RoundedCornerShape(9.dp)).background(color.copy(alpha = .16f)).clickable(onClick = onClick).drawBehind { drawRect(color, size = Size(3.dp.toPx(), size.height)) }.heightIn(min = 34.dp).padding(start = 11.dp, end = 10.dp),
    verticalAlignment = Alignment.CenterVertically, content = content,
)

/** Held down, one of the notebook goes to another time. */
@Composable
private fun Block(phone: Phone, s: Slot, room: Dp, hour: Float, onClick: () -> Unit) {
    val e = s.event
    val view = LocalView.current
    var by by remember { mutableFloatStateOf(0f) }
    var held by remember { mutableStateOf(false) }
    var asked by remember { mutableIntStateOf(0) }
    val step = (by / hour * 4).roundToInt() * 15
    val can = e != null && e.changes && e.day == e.lastDay
    val slot by rememberUpdatedState(s)
    val color = if (e != null) colorOf(e.color) else colors.muted
    val done = s.task?.done == true
    val lift by animateFloatAsState(if (held) 1f else 0f, spring(.7f, 500f), label = "lift")
    fun moved(d: Int): EventDraft = slot.event!!.let { x -> val a = (x.minute.toInt() + d).coerceIn(0, DAY - 15); x.draft().copy(minute = a.toUInt(), lastDay = if (a + x.endMinute.toInt() - x.minute.toInt() > DAY) "${LocalDate.parse(x.day).plusDays(1)}" else x.day, endMinute = (a + x.endMinute.toInt() - x.minute.toInt()).let { if (it > DAY) it - DAY else it }.toUInt()) }
    val wide = room / s.columns
    val tall = HOUR * ((s.to - s.from) / 60f) - 2.dp
    Column(
        Modifier.offset(MARGIN + 2.dp + wide * s.column, HOUR * ((s.from + step) / 60f) + 1.dp).width(wide - 3.dp).height(tall)
            .graphicsLayer { scaleX = 1 + lift * .02f; scaleY = scaleX; shadowElevation = lift * 14.dp.toPx(); shape = RoundedCornerShape(10.dp); clip = true }
            .background(color.copy(alpha = .2f).compositeOver(colors.content)).drawBehind { drawRect(color, size = Size(3.dp.toPx(), size.height)) }
            .then(if (!can) Modifier else Modifier.pointerInput(s.key) {
                detectDragGesturesAfterLongPress({ held = true; by = 0f; view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS) }, {
                    held = false
                    val d = (by / hour * 4).roundToInt() * 15
                    val x = slot.event!!
                    if (d == 0) by = 0f else if (x.rule == null) { by = 0f; phone.moveEvent(x, moved(d), Reach.ALL) } else asked = d
                }, { held = false; by = 0f }) { c, m -> c.consume(); val was = (by / hour * 4).roundToInt(); by += m.y; if ((by / hour * 4).roundToInt() != was) view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK) }
            })
            .clickable(onClick = onClick).padding(start = 10.dp, end = 6.dp, top = if (tall < 34.dp) 3.dp else 6.dp, bottom = 2.dp),
    ) {
        val title = if (e != null) e.title.ifBlank { tr("cal-alarms-event-untitled") } else app.folio.core.pieces(s.task!!.text).joinToString("") { it.text }
        val at = when { held && e != null -> minutes((s.from + step).coerceAtLeast(0)); e != null -> spanText(e); else -> "${tr("mobile-cal-task")} · ${minutes(s.from)}" }
        val sub = listOfNotNull(at, e?.place?.ifBlank { null } ?: e?.join).joinToString(" · ")
        Text(title, color = if (done) colors.faint else colors.strong, maxLines = if (tall < 70.dp) 1 else 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium.copy(textDecoration = if (done) TextDecoration.LineThrough else null))
        if (tall >= 42.dp) Text(sub, color = colors.second, maxLines = if (tall < 70.dp) 1 else 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
        if (e?.joinUrl != null && tall >= 104.dp) {
            Spacer(Modifier.height(5.dp))
            JoinChip(phone, e)
        }
    }
    if (asked != 0) ReachSheet(tr("mobile-event-change"), { asked = 0; by = 0f }) { r -> phone.moveEvent(s.event!!, moved(asked), r); asked = 0; by = 0f }
}

@Composable
fun JoinChip(phone: Phone, e: CalEvent) {
    Row(Modifier.clip(RoundedCornerShape(12.dp)).background(colors.accent).clickable(role = Role.Button) { open(phone, e.joinUrl!!) }.heightIn(min = 34.dp).padding(horizontal = 13.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph("video", null, size = 15.dp, tint = colors.onAccent)
        Text(app.folio.core.trWith("cal-view-join", "service", e.join.orEmpty()), Modifier.padding(start = 7.dp), colors.onAccent, maxLines = 1, style = MaterialTheme.typography.labelMedium)
    }
}
