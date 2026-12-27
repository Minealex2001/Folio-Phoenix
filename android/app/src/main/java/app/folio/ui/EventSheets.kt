package app.folio.ui

import androidx.compose.animation.AnimatedVisibility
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
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TimeInput
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.core.CalEvent
import app.folio.core.CalendarRow
import app.folio.core.EventDraft
import app.folio.core.Reach
import app.folio.core.calendarColors
import app.folio.core.tr
import java.time.LocalDate
import java.time.temporal.ChronoUnit

@Composable
private fun Dot(color: String, size: Int = 10) = Box(Modifier.size(size.dp).clip(CircleShape).background(colorOf(color)))

@Composable
private fun Fact(icon: String, text: String, sub: String? = null, end: @Composable () -> Unit = {}) = Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalAlignment = Alignment.Top) {
    Box(Modifier.width(32.dp).padding(top = 2.dp)) { Glyph(icon, null, size = 17.dp, tint = colors.muted) }
    Column(Modifier.weight(1f)) {
        Text(text, color = colors.text, style = MaterialTheme.typography.bodyMedium)
        sub?.let { Text(it, color = colors.faint, style = MaterialTheme.typography.bodySmall) }
    }
    end()
}

fun alarmText(m: Int, allDay: Boolean): String = when {
    m == 0 -> tr(if (allDay) "cal-sheet-alarm-same-day" else "cal-sheet-alarm-at-time")
    m % 1440 == 0 -> trOf("cal-sheet-alarm-days-before", "n" to m / 1440)
    m % 60 == 0 -> trOf("cal-sheet-alarm-hours-before", "n" to m / 60)
    else -> trOf("cal-sheet-alarm-min-before", "n" to m)
}

/** All there is of an event. */
@Composable
fun EventSheet(phone: Phone, e: CalEvent, onEdit: () -> Unit, onClose: () -> Unit) {
    var deleting by remember { mutableStateOf(false) }
    Sheet(onClose) {
        Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
            Row(Modifier.padding(bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(5.dp, 26.dp).clip(RoundedCornerShape(3.dp)).background(colorOf(e.color)))
                Text(e.title.ifBlank { tr("cal-alarms-event-untitled") }, Modifier.padding(start = 12.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
            }
            Fact("clock", if (e.day == e.lastDay) "${dayText(e.day)} · ${spanText(e)}" else spanText(e), e.repeats)
            if (e.place.isNotBlank()) Fact("target", e.place)
            if (e.alarms.isNotEmpty()) Fact("bell", e.alarms.joinToString(" · ") { alarmText(it.toInt(), e.allDay) })
            Fact("calendar", e.calendarName, if (e.changes) null else tr("cal-acct-readonly")) { Box(Modifier.padding(top = 6.dp)) { Dot(e.color) } }
            if (e.notes.isNotBlank()) SelectionContainer { Fact("align-left", e.notes) }
            if (e.joinUrl != null) Box(Modifier.padding(top = 8.dp)) { JoinChip(phone, e) }
        }
        if (e.changes) Row(Modifier.padding(top = 16.dp), Arrangement.spacedBy(10.dp)) {
            Btn(tr("mobile-delete"), Modifier.weight(1f), "trash-2", primary = false) { deleting = true }
            Btn(tr("mobile-edit"), Modifier.weight(1f), "pencil", onClick = onEdit)
        }
    }
    if (deleting) {
        fun gone(r: Reach) { deleting = false; onClose(); phone.changeEvents(e.calendar) { deleteEvent(e.at(), r) } }
        if (e.rule != null) ReachSheet(tr("mobile-event-delete"), { deleting = false }, onPick = ::gone)
        else Sheet({ deleting = false }) {
            Text(tr("mobile-event-delete"), color = colors.strong, style = MaterialTheme.typography.titleLarge)
            Row(Modifier.padding(top = 18.dp), Arrangement.spacedBy(10.dp)) {
                Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false) { deleting = false }
                Btn(tr("mobile-delete"), Modifier.weight(1f)) { gone(Reach.ALL) }
            }
        }
    }
}

/** How much of what repeats. */
@Composable
fun ReachSheet(title: String, onClose: () -> Unit, one: Boolean = true, onPick: (Reach) -> Unit) = Sheet(onClose) {
    Text(title, Modifier.padding(bottom = 8.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
    if (one) Item(tr("mobile-reach-one"), onClick = { onPick(Reach.ONE) })
    Item(tr("mobile-reach-following"), onClick = { onPick(Reach.FOLLOWING) })
    Item(tr("mobile-reach-all"), onClick = { onPick(Reach.ALL) })
}

@Composable
private fun Moment(name: String, day: String, minute: Int?, on: Boolean, onDay: () -> Unit, onTime: () -> Unit) = Row(Modifier.fillMaxWidth().heightIn(min = 46.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
    Text(name, Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
    Chip(dayText(day), "calendar", onClick = onDay)
    if (minute != null) Chip(minutes(minute), "clock", on, onTime)
}

/** An event, new or not. */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun EditSheet(phone: Phone, e: Editing, onClose: () -> Unit) {
    var d by remember { mutableStateOf(e.draft) }
    /** Which day is being chosen, and which time: 1 the start, 2 the end. */
    var picking by remember { mutableIntStateOf(0) }
    var timing by remember { mutableIntStateOf(0) }
    var reach by remember { mutableStateOf(false) }
    fun at(x: EventDraft) = LocalDate.parse(x.day).toEpochDay() * 1440 + if (x.allDay) 0 else x.minute.toLong()
    fun end(x: EventDraft) = LocalDate.parse(x.lastDay).toEpochDay() * 1440 + if (x.allDay) 0 else x.endMinute.toLong()
    val right = end(d) >= at(d)
    // The end goes with the start.
    fun start(x: EventDraft) {
        val to = at(x) + (end(d) - at(d)).coerceAtLeast(0)
        d = if (x.allDay) x.copy(lastDay = "${LocalDate.ofEpochDay(Math.floorDiv(to, 1440L))}") else x.copy(lastDay = "${LocalDate.ofEpochDay(Math.floorDiv(to, 1440L))}", endMinute = Math.floorMod(to, 1440L).toUInt())
    }
    fun keep(r: Reach) {
        val was = e.was
        onClose()
        phone.likes.calendar(d.calendar)
        phone.kept = d
        phone.changeEvents(d.calendar) { if (was == null) addEvent(d) else changeEvent(was.at(), d, r) }
        LocalDate.parse(d.day).let { if (it != phone.day) phone.see(it) }
    }
    fun save() = if (!right) Unit else if (e.was?.rule != null) reach = true else keep(Reach.ALL)
    Sheet(onClose) {
        Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
            Field(d.title, tr("cal-sheet-title-placeholder"), focus = e.was == null, last = false) { d = d.copy(title = it) }
            Row(Modifier.fillMaxWidth().padding(top = 10.dp).heightIn(min = 46.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(tr("cal-sheet-row-all-day"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
                Toggle(d.allDay, tr("cal-sheet-row-all-day")) { on ->
                    timing = 0
                    // Coming back from a whole day, it has an hour.
                    d = d.copy(allDay = on).let { if (!on && end(it) <= at(it)) it.copy(minute = 600u, endMinute = 660u) else it }
                }
            }
            for (i in 1..2) {
                val (day, minute) = if (i == 1) d.day to d.minute.toInt() else d.lastDay to d.endMinute.toInt()
                Moment(tr(if (i == 1) "mobile-event-starts" else "mobile-event-ends"), day, minute.takeIf { !d.allDay }, timing == i, { picking = i }) { timing = if (timing == i) 0 else i }
                AnimatedVisibility(timing == i) {
                    val clock = rememberTimePickerState(minute / 60 % 24, minute % 60, true)
                    LaunchedEffect(clock.hour, clock.minute) {
                        val m = (clock.hour * 60 + clock.minute).toUInt()
                        if (i == 1) { if (m != d.minute) start(d.copy(minute = m)) } else if (m.toInt() != d.endMinute.toInt() % 1440) d = d.copy(endMinute = m)
                    }
                    Column(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalAlignment = Alignment.CenterHorizontally) { TimeInput(clock) }
                }
            }
            Failed(if (right) null else tr("mobile-event-backwards"))
            // One that is there already stays with its account, and one of the notebook in the notebook.
            val own = phone.calendars.filter { if (e.was == null) it.makes else if (e.was.own) it.own else it.id == e.was.calendar }
            val service = phone.calendars.firstOrNull { it.id == d.calendar }?.service
            if (own.size > 1) {
                Label(tr("cal-sheet-row-calendar"))
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), Arrangement.spacedBy(7.dp)) { for (c in own) Pick(c, c.id == d.calendar) { d = d.copy(calendar = c.id) } }
            }
            Label(tr("cal-sheet-row-repeat"))
            // These say each time of a series by itself.
            if (e.was != null && (service == "microsoft" || service == "google")) Text(tr(if (service == "google") "cal-edit-repeat-note-google" else "cal-edit-repeat-note"), color = colors.muted, style = MaterialTheme.typography.bodySmall)
            else Repeats(d.day, d.rule) { d = d.copy(rule = it) }
            Label(tr("cal-sheet-row-alarms"))
            val usual = if (d.allDay) listOf(0, 1440, 2880, 10080) else listOf(0, 10, 30, 60, 1440)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
                for (m in (usual + d.alarms.map { it.toInt() }).distinct().sorted()) {
                    val on = m.toUInt() in d.alarms
                    Chip(alarmText(m, d.allDay), if (on) "bell" else null, on) { d = d.copy(alarms = if (on) d.alarms - m.toUInt() else if (service == "microsoft") listOf(m.toUInt()) else d.alarms + m.toUInt()) }
                }
            }
            Spacer(Modifier.height(18.dp))
            Field(d.place, tr("cal-sheet-row-location"), last = false) { d = d.copy(place = it) }
            Spacer(Modifier.height(12.dp))
            Field(d.notes, tr("mobile-event-notes"), lines = 4) { d = d.copy(notes = it) }
        }
        Row(Modifier.padding(top = 16.dp), Arrangement.spacedBy(10.dp)) {
            Btn(tr("mobile-cancel"), Modifier.weight(.7f), primary = false, onClick = onClose)
            Btn(tr("mobile-event-keep"), Modifier.weight(1.3f), enabled = right && d.title.isNotBlank()) { save() }
        }
    }
    if (picking != 0) DayPicker(LocalDate.parse(if (picking == 1) d.day else d.lastDay), { picking = 0 }) { day ->
        if (picking == 1) start(d.copy(day = "$day")) else d = d.copy(lastDay = "$day")
        picking = 0
    }
    // With another repetition it is no longer one time of the same.
    if (reach) ReachSheet(tr("mobile-event-change"), { reach = false }, one = d.rule == e.was?.rule) { reach = false; keep(it) }
}

@Composable
private fun Pick(c: CalendarRow, on: Boolean, onClick: () -> Unit) = Row(
    Modifier.clip(RoundedCornerShape(14.dp)).background(if (on) colors.accentSoft else colors.chip).clickable(role = Role.RadioButton, onClick = onClick).semantics { selected = on }.heightIn(min = 34.dp).padding(horizontal = 12.dp),
    Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
) {
    Dot(c.color)
    Text(c.name, color = if (on) colors.accentText else colors.second, maxLines = 1, style = MaterialTheme.typography.labelSmall)
}

/** Which calendars are seen, and those of the notebook to change. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun CalendarsSheet(phone: Phone, onClose: () -> Unit) {
    /** An empty id: a new one. */
    var editing by remember { mutableStateOf<CalendarRow?>(null) }
    var deleting by remember { mutableStateOf(false) }
    Sheet(onClose) {
        Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
            val names = remember { mutableStateMapOf<String, String>() }
            val of = phone.calendars.mapNotNull { it.of }.distinct()
            LaunchedEffect(of) { phone.call({}, { of.associateWith { nameOf(it) } }) { names.putAll(it) } }
            for (own in listOf(true, false)) {
                val list = phone.calendars.filter { it.own == own && it.of == null }
                if (list.isEmpty()) continue
                Text(tr(if (own) "mobile-calendars" else "mobile-calendars-far"), Modifier.padding(top = if (own) 0.dp else 16.dp, bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
                for (c in list) Item(c.name, if (c.told == true) tr("cal-joint-shown") else null, onClick = if (own && phone.writes) ({ editing = c }) else null, lead = { Box(Modifier.width(26.dp)) { Dot(c.color, 12) } }) {
                    c.told?.let { told -> IconBtn("users", tr(if (told) "cal-joint-shown" else "cal-joint-show"), on = told) { phone.change { tellCalendar(c.id, !told) } } }
                    if (phone.writes) Toggle(c.shown, c.name) { phone.change { showCalendar(c.id, it) } }
                }
            }
            val others = phone.calendars.filter { it.of != null }
            if (others.isNotEmpty()) Text(tr("cal-joint-title"), Modifier.padding(top = 16.dp, bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            for (c in others) Item(c.name, names[c.of], lead = { Box(Modifier.width(26.dp)) { Dot(c.color, 12) } }) { Toggle(c.shown, c.name) { phone.change { showCalendar(c.id, it) } } }
            if (phone.writes) Item(tr("mobile-calendar-new"), onClick = { editing = CalendarRow("", "", calendarColors().firstOrNull { k -> phone.calendars.none { it.color == k } } ?: "accent", true, true, true, null, null, null) }, lead = { Box(Modifier.width(26.dp)) { Glyph("plus", null, size = 17.dp, tint = colors.muted) } })
            CalendarsMore(phone)
        }
    }
    editing?.let { was ->
        var c by remember(was) { mutableStateOf(was) }
        val fresh = was.id.isEmpty()
        fun keep() { if (c.name.isNotBlank()) { editing = null; phone.change { putCalendar(was.id.ifEmpty { null }, c.name, c.color) } } }
        Sheet({ editing = null }) {
            Field(c.name, tr("mobile-calendar-name"), focus = fresh, onDone = ::keep) { c = c.copy(name = it) }
            Label(tr("mobile-canvas-color"))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (k in calendarColors()) {
                    val on = k == c.color
                    val say = tr("mobile-canvas-color") + " " + (calendarColors().indexOf(k) + 1)
                    Box(Modifier.size(42.dp).clip(CircleShape).border(2.dp, if (on) colorOf(k) else androidx.compose.ui.graphics.Color.Transparent, CircleShape).clickable { c = c.copy(color = k) }.semantics { contentDescription = say; selected = on }, Alignment.Center) { Dot(k, 28) }
                }
            }
            if (!fresh) Item(tr("mobile-calendar-delete"), tr("mobile-calendar-delete-sub"), { deleting = true }, danger = true, lead = { Lead("trash-2") })
            Row(Modifier.padding(top = 18.dp), Arrangement.spacedBy(10.dp)) {
                Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false) { editing = null }
                Btn(tr("mobile-done"), Modifier.weight(1f), enabled = c.name.isNotBlank()) { keep() }
            }
        }
        if (deleting) Sheet({ deleting = false }) {
            Text(trOf("mobile-calendar-delete-ask", "name" to was.name), color = colors.strong, style = MaterialTheme.typography.titleLarge)
            Text(tr("mobile-calendar-delete-sub"), Modifier.padding(top = 6.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
            Row(Modifier.padding(top = 18.dp), Arrangement.spacedBy(10.dp)) {
                Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false) { deleting = false }
                Btn(tr("mobile-delete"), Modifier.weight(1f)) { deleting = false; editing = null; phone.change { deleteCalendar(was.id) } }
            }
        }
    }
}

/** On Home: what comes next, with the way to join it. */
@Composable
fun NextEvent(phone: Phone, e: CalEvent) {
    val now = java.time.LocalDateTime.now()
    val left = ChronoUnit.MINUTES.between(now, LocalDate.parse(e.day).atStartOfDay().plusMinutes(e.minute.toLong()))
    val near = if (left <= 0) tr("mobile-event-now") else if (left < 60) trOf("mobile-event-in", "n" to left.toInt() + 1) else null
    Card(Modifier.clickable { phone.see(LocalDate.parse(e.day)); phone.section = 2 }) {
        Row(Modifier.fillMaxWidth().padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(4.dp, 38.dp).clip(RoundedCornerShape(2.dp)).background(colorOf(e.color)))
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Text(e.title.ifBlank { tr("cal-alarms-event-untitled") }, color = colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                val day = if (e.day == e.lastDay && e.day != "${now.toLocalDate()}") dayText(e.day) + " " else ""
                Text(listOfNotNull(day + spanText(e), near, e.place.ifBlank { null } ?: e.join).joinToString(" · "), color = colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
            }
            if (e.joinUrl != null && left < 60) JoinChip(phone, e)
        }
    }
}
