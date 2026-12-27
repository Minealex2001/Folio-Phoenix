package app.folio.ui

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Diary
import app.folio.Lent
import app.folio.Phone
import app.folio.core.CalEvent
import app.folio.core.DeviceCalendar
import app.folio.core.Every
import app.folio.core.Task
import app.folio.core.repeatChoices
import app.folio.core.repeatPieces
import app.folio.core.repeatWords
import app.folio.core.tr
import java.io.File
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.format.TextStyle

/** What repeats: the usual ones, or one made to measure. */
@Composable
fun Repeats(day: String, rule: String?, onPick: (String?) -> Unit) {
    var open by remember { mutableStateOf(false) }
    var own by remember { mutableStateOf(false) }
    val choices = remember(day, rule) { repeatChoices(day, rule) }
    Chip(choices.firstOrNull { it.rule == rule }?.name ?: tr("cal-sheet-rep-none"), "refresh-cw", rule != null) { open = !open }
    AnimatedVisibility(open) {
        Column {
            for (c in choices) Item(c.name, onClick = { open = false; onPick(c.rule) }) { if (c.rule == rule) Glyph("check", null, size = 17.dp, tint = colors.accent) }
            Item(tr("cal-sheet-custom"), onClick = { own = true }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
        }
    }
    if (own) RepeatSheet(day, rule, { own = false }) { own = false; open = false; onPick(it) }
}

@Composable
private fun Count(value: Int, name: String, most: Int, words: String, onChange: (Int) -> Unit) = Row(verticalAlignment = Alignment.CenterVertically) {
    IconBtn("minus", "$name −", enabled = value > 1) { onChange(value - 1) }
    Text("$value", Modifier.width(32.dp), colors.strong, textAlign = TextAlign.Center, style = MaterialTheme.typography.titleMedium)
    IconBtn("plus", "$name +", enabled = value < most) { onChange(value + 1) }
    Text(words, Modifier.padding(start = 4.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun RepeatSheet(day: String, rule: String?, onClose: () -> Unit, onDone: (String) -> Unit) {
    var r by remember { mutableStateOf(repeatPieces(day, rule)) }
    var picking by remember { mutableStateOf(false) }
    val says = remember(r) { repeatWords(day, r) }
    Sheet(onClose) {
        Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
            Text(says.words, Modifier.padding(bottom = 14.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
            Choose(listOf("day", "week", "month", "year").map { tr("cal-sheet-unit-$it-one").replaceFirstChar(Char::uppercase) }, r.every.ordinal) { r = r.copy(every = Every.entries[it]) }
            Label(tr("cal-sheet-every"))
            Count(r.interval.toInt(), tr("cal-sheet-every"), 99, says.unit) { r = r.copy(interval = it.toUInt()) }
            AnimatedVisibility(r.every == Every.WEEK) {
                Column {
                    Label(tr("cal-sheet-days"))
                    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                        for (i in 0..6) {
                            val on = i.toUInt() in r.weekdays
                            val d = DayOfWeek.of(i + 1)
                            val say = d.getDisplayName(TextStyle.FULL, tongue())
                            val back by animateColorAsState(if (on) colors.accent else colors.chip, label = "back")
                            // The last one stays: a week has to have some day.
                            Box(Modifier.size(40.dp).clip(CircleShape).background(back).clickable(role = Role.Checkbox) { if (!on) r = r.copy(weekdays = r.weekdays + i.toUInt()) else if (r.weekdays.size > 1) r = r.copy(weekdays = r.weekdays - i.toUInt()) }.semantics { contentDescription = say; selected = on }, Alignment.Center) {
                                Text(d.getDisplayName(TextStyle.NARROW, tongue()), color = if (on) colors.onAccent else colors.second, style = MaterialTheme.typography.labelMedium)
                            }
                        }
                    }
                }
            }
            AnimatedVisibility(r.every == Every.MONTH) {
                Column {
                    Label(tr("cal-sheet-every-month"))
                    PickOne(listOf(says.sameDay, says.nthDay), if (r.nth) 1 else 0) { r = r.copy(nth = it == 1) }
                }
            }
            Label(tr("cal-sheet-ends"))
            val end = if (r.until != null) 1 else if (r.times != null) 2 else 0
            Choose(listOf("cal-sheet-end-never", "cal-sheet-end-on", "cal-sheet-end-after").map { tr(it) }, end) {
                r = r.copy(until = if (it == 1) r.until ?: "${LocalDate.parse(day).plusMonths(3)}" else null, times = if (it == 2) r.times ?: 10u else null)
            }
            r.until?.let { Box(Modifier.padding(top = 10.dp)) { Chip(dayText(it), "calendar") { picking = true } } }
            r.times?.let { n -> Box(Modifier.padding(top = 6.dp)) { Count(n.toInt(), tr("cal-sheet-end-after"), 999, trOf("cal-sheet-times", "n" to n.toInt())) { r = r.copy(times = it.toUInt()) } } }
            says.first?.let { Text(it, Modifier.padding(top = 14.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
        }
        Row(Modifier.padding(top = 18.dp), Arrangement.spacedBy(10.dp)) {
            Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false, onClick = onClose)
            Btn(tr("mobile-done"), Modifier.weight(1f)) { onDone(says.rule) }
        }
    }
    if (picking) DayPicker(LocalDate.parse(r.until ?: day), { picking = false }) { d -> picking = false; r = r.copy(until = "${maxOf(d, LocalDate.parse(day))}") }
}

private class Some(val day: LocalDate, val events: List<CalEvent>, val tasks: List<Task>)

/** What comes from the day chosen on, day by day. */
@Composable
fun Agenda(phone: Phone, onEvent: (CalEvent) -> Unit, onTask: (Task) -> Unit, modifier: Modifier) {
    val days = remember(phone.events, phone.open, phone.done, phone.day) {
        val tasks = (phone.open + phone.done).distinctBy { it.block }.filter { it.due != null }.groupBy { it.due!!.take(10) }
        val by = HashMap<LocalDate, MutableList<CalEvent>>()
        val last = phone.day.plusDays(59)
        for (e in phone.events) {
            var d = maxOf(LocalDate.parse(e.day), phone.day)
            val z = minOf(LocalDate.parse(e.lastDay), last)
            while (d <= z) { by.getOrPut(d) { mutableListOf() } += e; d = d.plusDays(1) }
        }
        (0L..59L).map { phone.day.plusDays(it) }.map { d -> Some(d, by[d].orEmpty(), tasks["$d"].orEmpty().sortedBy { it.minute ?: 0u }) }.filter { it.events.isNotEmpty() || it.tasks.isNotEmpty() }
    }
    val at = rememberLazyListState()
    LaunchedEffect(phone.day) { at.scrollToItem(0) }
    if (days.isEmpty()) return Box(modifier.fillMaxWidth().padding(28.dp), Alignment.TopCenter) { if (phone.calendarRead > 0) Text(tr("cal-view-empty-period"), color = colors.faint, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyMedium) }
    LazyColumn(modifier, at, PaddingValues(14.dp, 6.dp, 14.dp, 24.dp)) {
        items(days, { "${it.day}" }) { s ->
            Row(Modifier.fillMaxWidth().animateItem().padding(vertical = 7.dp)) {
                val today = s.day == LocalDate.now()
                Column(Modifier.width(46.dp).padding(top = 5.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(s.day.dayOfWeek.getDisplayName(TextStyle.SHORT, tongue()), color = if (today) colors.accent else colors.faint, style = MaterialTheme.typography.labelSmall)
                    Text("${s.day.dayOfMonth}", color = if (today) colors.accent else colors.strong, style = MaterialTheme.typography.titleLarge)
                    // The month, when it is another one.
                    if (s.day.month != LocalDate.now().month) Text(s.day.month.getDisplayName(TextStyle.SHORT, tongue()), color = colors.faint, style = MaterialTheme.typography.labelSmall)
                }
                Column(Modifier.weight(1f).padding(start = 8.dp), Arrangement.spacedBy(6.dp)) {
                    for (e in s.events) Entry(colorOf(e.color), e.title.ifBlank { tr("cal-alarms-event-untitled") }, listOfNotNull(e.at(s.day), e.place.ifBlank { null } ?: e.join, if (e.own) null else e.calendarName).joinToString(" · "), false, { onEvent(e) }) {
                        if (e.joinUrl != null && today) JoinChip(phone, e)
                    }
                    for (t in s.tasks) Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(11.dp)).clickable { onTask(t) }.heightIn(min = 40.dp), verticalAlignment = Alignment.CenterVertically) {
                        Tick(t.done, t.text, Modifier.size(34.dp)) { phone.tick(t) }
                        Text(rich(t.text), Modifier.weight(1f).padding(start = 4.dp), if (t.done) colors.faint else colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(textDecoration = if (t.done) TextDecoration.LineThrough else null))
                        t.minute?.let { Text(minutes(it.toInt()), color = colors.faint, style = MaterialTheme.typography.bodySmall) }
                    }
                }
            }
        }
    }
}

/** The hours of it that are of that day. */
private fun CalEvent.at(d: LocalDate): String = when {
    allDay -> tr("cal-sheet-row-all-day")
    day == lastDay -> spanText(this)
    day == "$d" -> "${minutes(minute.toInt())} –"
    lastDay == "$d" -> "– ${minutes(endMinute.toInt())}"
    else -> tr("cal-sheet-row-all-day")
}

@Composable
private fun Entry(color: Color, title: String, sub: String, faint: Boolean, onClick: () -> Unit, end: @Composable () -> Unit) = Row(
    Modifier.fillMaxWidth().clip(RoundedCornerShape(11.dp)).background(color.copy(alpha = .14f)).clickable(onClick = onClick).heightIn(min = 48.dp).padding(start = 10.dp, end = 8.dp, top = 7.dp, bottom = 7.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Box(Modifier.size(4.dp, 30.dp).clip(RoundedCornerShape(2.dp)).background(color))
    Column(Modifier.weight(1f).padding(horizontal = 10.dp)) {
        Text(title, color = if (faint) colors.faint else colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
        Text(sub, color = colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
    }
    end()
}

/** At the foot of the calendars: those of the phone itself, and taking the notebook's out. */
@Composable
fun CalendarsMore(phone: Phone) {
    val c = LocalContext.current
    var ours by remember { mutableStateOf(false) }
    var asked by remember { mutableStateOf(false) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { ok -> asked = !ok; if (ok) ours = true }
    val sys = tr("mobile-cal-system")
    Item(tr("cal-connect-connect-title"), tr("cal-integ-calendars-desc"), { phone.go(app.folio.Place.CalLinks) }, lead = { Lead("link") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
    if (phone.writes) Item(sys, if (asked) tr("cal-syscal-no-access") else tr("mobile-cal-system-sub"), {
        if (Diary.may(c)) ours = true
        // Refused before, the system does not ask again: only its settings can.
        else if (asked) c.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", c.packageName, null)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        else ask.launch(Diary.MAY)
    }, lead = { Lead("smartphone") })
    fun out(tasks: Boolean) = phone.notebook?.let { n ->
        phone.call(f = { n.calendarFile(tasks, Lent.out(c, "x").parentFile!!.path) }, then = { at -> if (at == null) phone.notice = tr("cal-view-empty-period") else if (!Lent.show(c, File(at), true)) phone.notice = tr("mobile-file-no-app") })
    }
    Item(tr("cal-connect-export-events"), onClick = { out(false) }, lead = { Lead("share-2") })
    Item(tr("cal-connect-export-tasks"), onClick = { out(true) }, lead = { Lead("share-2") })
    if (ours) DeviceSheet(phone) { ours = false }
}

/** Which calendars of the phone are seen in this notebook. */
@Composable
private fun DeviceSheet(phone: Phone, onClose: () -> Unit) {
    val c = LocalContext.current
    val n = phone.notebook ?: return onClose()
    var all by remember { mutableStateOf<List<DeviceCalendar>?>(null) }
    var far by remember { mutableStateOf(false) }
    val on = remember { mutableStateListOf<String>() }
    LaunchedEffect(n) { phone.call(f = { n.deviceShown() to Diary.calendars(c) }, then = { (was, there) -> on += was.calendars; far = was.far; all = there }) }
    val name = tr("mobile-cal-system")
    Sheet(onClose) {
        SheetTitle(name, tr("mobile-cal-system-sub"))
        Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
            val list = all ?: return@Column
            if (list.isEmpty()) Text(tr("mobile-cal-system-none"), Modifier.padding(vertical = 14.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
            for (k in list) Item(k.name.ifBlank { k.account }, k.account.takeIf { it != k.name && k.name.isNotBlank() }, lead = { Box(Modifier.width(26.dp)) { Box(Modifier.size(12.dp).clip(CircleShape).background(Color(android.graphics.Color.parseColor(k.color)))) } }) {
                Toggle(k.id in on, k.name.ifBlank { k.account }) { yes ->
                    if (yes) on += k.id else on -= k.id
                    val now = list.filter { it.id in on }
                    phone.call(f = { n.showDevice(name, now) }, then = { phone.readDiary() })
                }
            }
            AnimatedVisibility(on.isNotEmpty() && phone.sync.look != app.folio.core.SyncLook.LOCAL) {
                Column {
                    Spacer(Modifier.size(10.dp))
                    Switch(tr("cal-acct-share"), tr("cal-acct-share-desc"), far) { yes -> far = yes; phone.call(f = { n.deviceFar(yes) }) }
                }
            }
        }
    }
}
