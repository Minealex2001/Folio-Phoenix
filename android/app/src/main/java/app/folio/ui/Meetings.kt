package app.folio.ui

import android.Manifest
import android.content.pm.PackageManager
import android.view.HapticFeedbackConstants
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.folio.Asked
import app.folio.Phone
import app.folio.Place
import app.folio.Player
import app.folio.SUMMARY
import app.folio.Starting
import app.folio.clock
import app.folio.core.AudioLook
import app.folio.core.EarModel
import app.folio.core.EarVoices
import app.folio.core.Ears
import app.folio.core.Lost
import app.folio.core.MeetingHint
import app.folio.core.MeetingItem
import app.folio.core.MeetingLook
import app.folio.core.MeetingMark
import app.folio.core.MeetingSeen
import app.folio.core.MeetingTalk
import app.folio.core.MeetingVoice
import app.folio.core.Problem
import app.folio.core.RecordLook
import app.folio.core.SavedVoice
import app.folio.core.Summing
import app.folio.core.Turn
import app.folio.core.VoiceLook
import app.folio.core.VoicesBack
import app.folio.core.tr
import app.folio.core.trWith
import app.folio.live
import app.folio.over
import app.folio.said
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.TemporalAdjusters
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private val Red = Color(0xFFE5735F)

/** The bookmarks of the desktop, and what each is drawn with. */
internal val MOMENTS = listOf("important" to "flag", "decision" to "check", "actionItem" to "square-check", "question" to "message-square", "note" to "pencil")

private fun lasted(ms: Long): String {
    val m = (ms + 30_000) / 60_000
    return when {
        ms < 60_000 -> trOf("mobile-meet-seconds", "n" to ms / 1000)
        m < 60 -> trOf("mobile-meet-minutes", "n" to m)
        else -> trOf("mobile-meet-hours", "h" to m / 60, "m" to m % 60)
    }
}

private fun dayOf(ms: Long): LocalDate = Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).toLocalDate()

/** Starts to record, once Android lets it listen. */
@Composable
private fun recorder(phone: Phone, go: () -> Unit): () -> Unit {
    val c = LocalContext.current
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { r ->
        if (r[Manifest.permission.RECORD_AUDIO] == true) go() else phone.notice = tr("mobile-meet-no-permission")
    }
    return {
        if (c.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) go()
        // With its notice it can be paused from anywhere.
        else ask.launch(listOfNotNull(Manifest.permission.RECORD_AUDIO, if (android.os.Build.VERSION.SDK_INT >= 33) Manifest.permission.POST_NOTIFICATIONS else null).toTypedArray())
    }
}

/** What it is called when nobody says. */
fun meetingName(): String = trOf("mobile-meet-default", "day" to dayShort(LocalDate.now()))

private val TONGUES = listOf(null) + LANGUAGES.map { it.first }

/** Where it is transcribed: here, or in Quill Cloud at the end. */
@Composable
private fun Hears(here: String, far: Boolean, line: String, onPick: (Boolean) -> Unit) {
    @Composable fun one(icon: String, name: String, sub: String, on: Boolean, f: () -> Unit) {
        val shape = RoundedCornerShape(16.dp)
        val edge by androidx.compose.animation.animateColorAsState(if (on) colors.accent else colors.line, label = "edge")
        val back by androidx.compose.animation.animateColorAsState(if (on) colors.accentSoft else colors.surface, label = "back")
        Row(Modifier.fillMaxWidth().clip(shape).background(back).border(1.dp, edge, shape).selectable(on, role = Role.RadioButton, onClick = f).heightIn(min = 58.dp).padding(14.dp, 9.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(icon, null, size = 20.dp, tint = if (on) colors.accentText else colors.muted)
            Column(Modifier.weight(1f).padding(horizontal = 13.dp)) {
                Text(name, color = colors.strong, style = MaterialTheme.typography.bodyMedium)
                Text(sub, color = colors.muted, style = MaterialTheme.typography.bodySmall)
            }
            Box(Modifier.size(18.dp).clip(CircleShape).border(if (on) 5.dp else 1.5.dp, if (on) colors.accent else colors.lineStrong, CircleShape))
        }
    }
    Column(Modifier.selectableGroup(), Arrangement.spacedBy(8.dp)) {
        one("smartphone", tr("mobile-far-here"), here, !far) { onPick(false) }
        one("cloud", "Quill Cloud", tr("meet-far-cloud-sub"), far) { onPick(true) }
        AnimatedVisibility(far) { Text(line, Modifier.padding(horizontal = 4.dp), colors.muted, style = MaterialTheme.typography.bodySmall) }
    }
}

/** Before anything of this notebook goes to who draws or who listens. */
@Composable
fun CloudAsk(phone: Phone, a: Asked) {
    val close = { phone.quill.asked = null }
    Sheet(close) {
        if (a.who.isEmpty()) {
            Text(trOf("quillset-consent-title-ask", "name" to a.name), color = colors.strong, style = MaterialTheme.typography.titleLarge)
            Text(a.sent, Modifier.padding(top = 6.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
        } else {
            Text(tr("quillset-cloud-before"), color = colors.strong, style = MaterialTheme.typography.titleLarge)
            Text(a.sent + " " + tr("quillset-cloud-one-of"), Modifier.padding(top = 6.dp, bottom = 8.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
            for (w in a.who) Column(Modifier.padding(vertical = 4.dp)) {
                Text(w.name, color = colors.strong, style = MaterialTheme.typography.labelLarge)
                Text(w.about, color = colors.muted, style = MaterialTheme.typography.bodySmall)
            }
            Text(tr("mobile-quill-cloud-again"), Modifier.padding(top = 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        }
        Btn(tr("mobile-far-allow"), Modifier.padding(top = 16.dp).fillMaxWidth()) { close(); a.yes() }
        TextBtn(tr("mobile-far-not-now"), Modifier.align(Alignment.CenterHorizontally), close)
    }
}

/** An old one: where, and what it takes. */
@Composable
private fun HearSheet(phone: Phone, ready: Boolean, ms: Long, again: Boolean, onClose: () -> Unit, go: (Boolean) -> Unit) {
    val app = phone.getApplication<app.folio.FolioPhone>()
    var far by remember { mutableStateOf(!ready || phone.quill.hears?.on == true) }
    val cost = remember(phone.quill.hears) { app.folio.meetCloudCost(ms) }
    Sheet(onClose) {
        Text(tr(if (again) "mobile-meet-again" else "meet-far-again-go"), Modifier.padding(bottom = 12.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Hears(tr(if (ready) "mobile-far-stays" else "mobile-ear-get"), far, cost) { if (it || ready) far = it else { onClose(); phone.go(Place.Ears) } }
        if (again) Text(tr("meet-far-again-names"), Modifier.padding(top = 10.dp, start = 4.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        Btn(tr("meet-far-again-go"), Modifier.padding(top = 16.dp).fillMaxWidth(), "languages") { onClose(); if (far) phone.far { go(true) } else go(false) }
    }
}

/** Before it is recorded: its name, where it goes and what is spoken. Nothing has to be filled in. */
@Composable
fun MeetingSheet(phone: Phone, s: Starting) {
    val app = phone.getApplication<app.folio.FolioPhone>()
    var name by remember { mutableStateOf("") }
    var on by remember { mutableStateOf(s.on) }
    var picking by remember { mutableStateOf(false) }
    var again by remember { mutableIntStateOf(0) }
    val ears = ears(phone, again)
    val scope = rememberCoroutineScope()
    val close = { phone.meeting = null }
    val cloud = phone.quill.hears
    var picked by remember { mutableStateOf<Boolean?>(null) }
    val far = cloud != null && (picked ?: cloud.on)
    LaunchedEffect(Unit) { phone.quill.look() }
    val record = recorder(phone) { close(); if (far) phone.far { phone.record(name, on, true) } else phone.record(name, on) }
    if (picking) return PagePick(phone, tr("mobile-meet-in"), null, { picking = false }) { on = it.id }
    Sheet(close) {
        Text(tr("mobile-meet-new"), Modifier.padding(bottom = 12.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Field(name, tr("mobile-meet-name"), hint = meetingName()) { name = it }
        Spacer(Modifier.height(10.dp))
        val page = on?.let { id -> phone.tree.firstOrNull { it.id == id } }
        Item(tr("mobile-meet-in"), page?.title?.ifBlank { tr("mobile-untitled") } ?: tr("mobile-meet-own-page"), { picking = true }, lead = { Lead("file-text") }) {
            if (page != null) IconBtn("x", tr("mobile-meet-own-page"), size = 40.dp) { on = null } else Glyph("chevron-right", null, size = 16.dp, tint = colors.faint)
        }
        val hears = ears?.models?.any { it.chosen && it.ready } == true
        if (cloud != null) {
            Label(tr("mobile-far-where"))
            Spacer(Modifier.height(6.dp))
            Hears(tr(if (hears) "mobile-far-live" else "mobile-record-later"), far, cloud.hour) { picked = it; scope.launch(Dispatchers.IO) { app.folio.setMeetCloud(it) } }
            Spacer(Modifier.height(10.dp))
        }
        if (hears || far) {
            Label(tr("mobile-ear-language"))
            Spacer(Modifier.height(6.dp))
            PickOne(listOf(tr("mobile-ear-any")) + LANGUAGES.map { it.second }, TONGUES.indexOf(ears?.language).coerceAtLeast(0)) { i -> scope.launch { withContext(Dispatchers.IO) { app.folio.earLanguage(TONGUES[i]) }; again++ } }
        Heading(tr("meet-settings-keep-audio"))
        val likes = phone.likes
        PickOne(KEPT.map { tr(it.second) }, KEPT.indexOfFirst { it.first == likes.keepSound }) { likes.keepSound(KEPT[it].first) }
        Text(tr(KEPT.first { it.first == likes.keepSound }.second + "-explain"), Modifier.padding(top = 9.dp, start = 2.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        Spacer(Modifier.height(16.dp))
        Card { Switch(tr("meet-page-skip"), null, likes.skipSilence) { likes.skipSilence(it) } }
        } else if (ears?.able == true) Item(tr("mobile-record-later"), tr("mobile-ear-get"), { close(); phone.go(Place.Ears) }, lead = { Lead("download") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
        Btn(tr("mobile-meet-start"), Modifier.padding(top = 16.dp).fillMaxWidth(), "mic", onClick = record)
    }
}

/** How this phone hears, looked at again while something comes down. */
@Composable
private fun ears(phone: Phone, again: Int = 0): Ears? {
    var e by remember { mutableStateOf<Ears?>(null) }
    val app = phone.getApplication<app.folio.FolioPhone>()
    LaunchedEffect(again) {
        while (true) {
            e = withContext(Dispatchers.IO) { app.folio.ears() }
            delay(if (e!!.models.any { it.going }) 400 else 3000)
        }
    }
    return e
}

// ------------------------------------------------------------------ the section

@Composable
fun Meetings(phone: Phone) {
    val ears = ears(phone)
    val soft = RoundedCornerShape(18.dp)
    var ask by remember { mutableStateOf(ANY) }
    var found by remember { mutableStateOf<Set<String>?>(null) }
    LaunchedEffect(ask, phone.meetings) {
        if (ask == ANY) { found = null; return@LaunchedEffect }
        if (ask.text.isNotEmpty()) delay(160)
        withContext(phone.calls) { runCatching { phone.notebook?.meetingsFind(ask) }.getOrNull() }?.let { found = it.toSet() }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp, 14.dp, 16.dp, 90.dp)) {
        item {
            Row(
                Modifier.fillMaxWidth().clip(soft).background(colors.surface).border(1.dp, colors.line, soft).clickable(enabled = phone.writes, role = Role.Button) { phone.newMeeting() }.padding(16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.size(52.dp).clip(CircleShape).background(Red), Alignment.Center) { Glyph("mic", null, size = 24.dp, tint = Color.White) }
                Column(Modifier.weight(1f).padding(start = 14.dp)) {
                    Text(tr("mobile-record"), color = colors.strong, style = MaterialTheme.typography.titleMedium)
                    val hears = ears?.models?.any { it.chosen && it.ready }
                    Text(tr(if (hears == true) "mobile-record-here" else "mobile-record-phone"), Modifier.padding(top = 2.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        if (ears != null && ears.able && ears.models.none { it.ready }) item {
            Spacer(Modifier.height(10.dp))
            val m = ears.models.firstOrNull { it.going }
            Card { Item(tr("mobile-ear-get"), if (m != null) trOf("mobile-ear-coming", "part" to part(m)) else tr("mobile-ear-get-sub"), { phone.go(Place.Ears) }, lead = { Lead("download") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) } }
        }
        if (phone.meetings.isNotEmpty()) item("filters") { MeetingFilters(phone, ask) { ask = it } }
        for (l in phone.lost) item(l.id) { LostCard(phone, l) }
        val now = LocalDate.now()
        val week = now.with(TemporalAdjusters.previousOrSame(DayOfWeek.MONDAY))
        val list = found.let { f -> if (f == null) phone.meetings else phone.meetings.filter { it.block in f } }
        if (list.isEmpty() && phone.meetings.isNotEmpty()) item("no hits") { Text(tr("meet-page-no-hits"), Modifier.padding(top = 22.dp).fillMaxWidth(), colors.faint, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyMedium) }
        val groups = list.groupBy { m ->
            val d = dayOf(m.atMs)
            when {
                d >= week -> tr("mobile-meet-week")
                d >= week.minusWeeks(1) -> tr("mobile-meet-week-before")
                else -> d.format(DateTimeFormatter.ofPattern(if (d.year == now.year) "LLLL" else "LLLL yyyy", tongue())).replaceFirstChar(Char::uppercase)
            }
        }
        for ((name, list) in groups) {
            item(name) { Heading(name) }
            item("$name list") { Card { list.forEachIndexed { i, m -> if (i > 0) Divide(62.dp); Row1(phone, m) } } }
        }
        item {
            Row(Modifier.fillMaxWidth().padding(top = 18.dp).clip(RoundedCornerShape(14.dp)).background(colors.accentSoft).padding(14.dp)) {
                Glyph("info", null, size = 17.dp, tint = colors.accentText)
                Text(tr("mobile-meet-note"), Modifier.padding(start = 11.dp), colors.second, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
private fun Row1(phone: Phone, m: MeetingItem) {
    val going = phone.meets.now?.takeIf { it.block == m.block && !it.look.over }
    var menu by remember { mutableStateOf(false) }
    var naming by remember { mutableStateOf(false) }
    var dropping by remember { mutableStateOf(false) }
    val more = { if (going == null && phone.writes) menu = true }
    Row(Modifier.fillMaxWidth().rightClick(f = more).combinedClickable(onLongClickLabel = tr("mobile-more"), onLongClick = more) { phone.go(if (going != null) Place.Recording else Place.Meeting(m.page, m.block)) }.heightIn(min = 60.dp).padding(14.dp, 9.dp), verticalAlignment = Alignment.CenterVertically) {
        val summed = m.look == MeetingLook.SUMMED
        Box(Modifier.size(34.dp).clip(RoundedCornerShape(11.dp)).background(if (summed) colors.accentSoft else colors.chip), Alignment.Center) { Glyph(if (summed) "sparkles" else "mic", null, size = 16.dp, tint = if (summed) colors.accentText else colors.second) }
        Column(Modifier.weight(1f).padding(horizontal = 13.dp)) {
            Text(m.title.ifBlank { tr("mobile-untitled") }, color = colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
            val how = if (going != null) (if (going.look.live) "mobile-recording" else "mobile-transcribing") else when (m.look) { MeetingLook.EMPTY -> null; MeetingLook.ELSEWHERE -> "mobile-meet-elsewhere"; MeetingLook.AUDIO -> "mobile-meet-audio"; MeetingLook.HEARD -> "mobile-meet-heard"; MeetingLook.SUMMED -> "mobile-meet-summed" }
            Text(listOfNotNull(dayText("${dayOf(m.atMs)}").lowercase(tongue()), m.durationMs.takeIf { it > 0 }?.let(::lasted), how?.let { tr(it).lowercase(tongue()) }).joinToString(" · "), color = colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
        }
        if (going != null || !phone.writes) Glyph("chevron-right", null, size = 16.dp, tint = colors.faint)
        else Box {
            IconBtn("ellipsis", tr("mobile-more"), size = 40.dp, onClick = more)
            DropdownMenu(menu, { menu = false }, containerColor = colors.raised) {
                Choice("common-rename", "pencil") { menu = false; naming = true }
                Choice("mobile-meet-delete", "trash-2", true) { menu = false; dropping = true }
            }
        }
    }
    if (naming) Ask(tr("common-rename"), m.title, { naming = false }) { phone.renameMeeting(m.page, m.block, it) }
    if (dropping) DropMeeting(m.title, { dropping = false }) { phone.dropMeeting(m.page, m.block) }
}

@Composable
private fun Choice(name: String, icon: String, danger: Boolean = false, f: () -> Unit) =
    DropdownMenuItem({ Text(tr(name), color = if (danger) colors.danger else colors.text) }, f, leadingIcon = { Glyph(icon, null, size = 18.dp, tint = if (danger) colors.danger else colors.muted) })

@Composable
private fun DropMeeting(title: String, onClose: () -> Unit, forGood: Boolean = false, f: () -> Unit) = Sheet(onClose) {
    Text(trOf("mobile-meet-delete-ask", "title" to title.ifBlank { tr("mobile-untitled") }), color = colors.strong, style = MaterialTheme.typography.titleLarge)
    Text(tr(if (forGood) "mobile-record-drop-sub" else "mobile-meet-delete-sub"), Modifier.padding(top = 6.dp, bottom = 16.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
    Btn(tr(if (forGood) "mobile-meet-forget" else "mobile-delete"), Modifier.fillMaxWidth(), "trash-2") { onClose(); f() }
}

@Composable
@OptIn(ExperimentalLayoutApi::class)
private fun LostCard(phone: Phone, l: Lost) {
    val go = phone.meets.now?.look.let { it == null || it.over }
    var sure by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(16.dp)
    Column(Modifier.padding(top = 10.dp).fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.warning, shape).padding(16.dp)) {
        Text(tr(if (l.far) "meet-far-kept" else "mobile-meet-lost"), color = colors.strong, style = MaterialTheme.typography.titleSmall)
        Text("${l.title} · ${lasted(l.recordedMs)}", Modifier.padding(top = 4.dp), colors.second, style = MaterialTheme.typography.bodySmall)
        val far = l.far && phone.quill.hears != null
        FlowRow(Modifier.padding(top = 12.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            if (far) Btn(tr("meet-far-go-on"), enabled = go) { phone.far { phone.recover(l, true) } }
            Btn(tr(if (l.far) "mobile-far-finish" else "mobile-meet-recover"), primary = !far, enabled = go) { phone.recover(l) }
            TextBtn(tr(if (sure) "mobile-meet-forget-sure" else "mobile-meet-forget")) { if (sure) phone.forget(l) else sure = true }
        }
    }
}

// ------------------------------------------------------------------ recording

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RecordScreen(phone: Phone) {
    val meets = phone.meets
    // It is still there while the screen leaves.
    var last by remember { mutableStateOf(meets.now) }
    val n = meets.now ?: last
    val view = LocalView.current
    var marking by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var naming by remember { mutableStateOf(false) }
    var dropping by remember { mutableStateOf(false) }
    var helping by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf("") }
    // Opened from an old notice.
    LaunchedEffect(n == null) { if (n == null && phone.place == Place.Recording) phone.goBack() }
    if (n == null) return
    last = n
    if (n.look.live) DisposableEffect(Unit) { view.keepScreenOn = true; onDispose { view.keepScreenOn = false } }
    val faded by rememberInfiniteTransition(label = "live").animateFloat(1f, .25f, infiniteRepeatable(tween(900), RepeatMode.Reverse), label = "dot")
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding(), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button) { phone.goBack() }.heightIn(min = 44.dp).padding(horizontal = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                Glyph("chevron-down", null, size = 20.dp, tint = colors.second)
                Text(tr("mobile-record-hide"), Modifier.padding(start = 6.dp), colors.second, style = MaterialTheme.typography.bodyLarge)
            }
            Spacer(Modifier.weight(1f))
            if (n.look.live && n.hears) IconBtn("quill", tr("meet-page-help")) { helping = true }
            if (n.look.live) Box {
                IconBtn("ellipsis", tr("mobile-more")) { menu = true }
                DropdownMenu(menu, { menu = false }, containerColor = colors.raised) {
                    Choice("common-rename", "pencil") { menu = false; naming = true }
                    Choice("mobile-record-drop", "trash-2", true) { menu = false; dropping = true }
                }
            }
        }
        Text(n.title, Modifier.padding(horizontal = 16.dp).clip(RoundedCornerShape(10.dp)).clickable(n.look.live, tr("common-rename")) { naming = true }.padding(8.dp, 4.dp), colors.strong, textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleLarge.copy(fontFamily = serif))
        FlowRow(Modifier.padding(top = 10.dp, start = 20.dp, end = 20.dp), Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally), Arrangement.spacedBy(6.dp)) {
            if (n.look.live) Chip(tr("mobile-record-mic"), "mic")
            if (n.far) Chip(tr("meet-far-leaves"), "cloud", on = true) else Chip(tr(if (n.hears) "mobile-record-hears" else "mobile-record-later"), on = n.hears)
        }
        Text(clock(n.elapsedMs), Modifier.padding(top = 18.dp), colors.strong, style = MaterialTheme.typography.displayMedium.copy(fontWeight = FontWeight.Light, fontFeatureSettings = "tnum", fontSize = 52.sp, lineHeight = 60.sp))
        Row(Modifier.padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            val on = n.look == RecordLook.RECORDING
            if (n.look.live) Box(Modifier.size(9.dp).graphicsLayer { alpha = if (on && !meets.deaf) faded else 1f }.clip(CircleShape).background(if (!on) colors.faint else if (meets.deaf) colors.warning else Red))
            Text(tr(when { n.look == RecordLook.PAUSED -> "mobile-record-paused"; on && meets.deaf -> "mobile-record-deaf"; on -> "mobile-recording"; n.hears || n.far -> "mobile-transcribing"; else -> "mobile-meet-keeping" }), Modifier.padding(start = 8.dp), if (on && meets.deaf) colors.warning else colors.second, style = MaterialTheme.typography.labelMedium)
        }
        if (n.look.live) Row(Modifier.padding(top = 14.dp).height(66.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            for (l in meets.levels) {
                val h by animateFloatAsState(l, tween(110), label = "level")
                Box(Modifier.size(5.dp, (5 + 58 * h).dp).clip(RoundedCornerShape(3.dp)).background(if (n.look == RecordLook.PAUSED) colors.lineStrong else colors.accent))
            }
        } else {
            val done by animateFloatAsState(n.done, label = "done")
            LinearProgressIndicator({ done }, Modifier.padding(26.dp, 22.dp, 26.dp, 10.dp).fillMaxWidth(), colors.accent, colors.chip)
            if (n.voices) Text(tr("meet-page-step-speakers"), color = colors.second, style = MaterialTheme.typography.labelMedium)
            if (n.far) Text(if (n.parts == 0u) tr("meet-far-starting") else trOf("meet-far-part", "n" to n.part, "of" to n.parts), color = colors.second, style = MaterialTheme.typography.labelMedium)
            Text(tr("mobile-meet-leave"), Modifier.padding(horizontal = 26.dp), colors.faint, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodySmall)
            if (n.far) TextBtn(tr("meet-far-stop")) { meets.stopHearing() }
        }
        n.trouble?.let { if (!n.look.over) Box(Modifier.padding(horizontal = 24.dp)) { Failed(it) } }
        val list = rememberLazyListState()
        LaunchedEffect(meets.lines.size) { if (meets.lines.isNotEmpty()) list.animateScrollToItem(meets.lines.lastIndex) }
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), list, PaddingValues(24.dp, 16.dp)) {
            itemsIndexed(meets.lines) { _, t ->
                Column(Modifier.animateItem().padding(bottom = 12.dp)) {
                    t.startMs?.let { Text(listOf(clock(it), t.speaker).filter { w -> w.isNotEmpty() }.joinToString(" · "), color = colors.faint, style = MaterialTheme.typography.labelSmall) }
                    Text(t.text, color = colors.text, style = MaterialTheme.typography.bodyLarge)
                }
            }
        }
        // A mark of now with these words.
        if (n.look.live) Field(note, tr("mobile-mark-note"), Modifier.padding(horizontal = 24.dp), hint = tr("mobile-meet-note-now"), onDone = { if (note.isNotBlank()) { meets.mark("note", note.trim().replace(Regex("\\s+"), " ")); note = "" } }) { note = it }
        if (n.look.live) Row(Modifier.fillMaxWidth().padding(bottom = 22.dp, top = 8.dp), Arrangement.spacedBy(28.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
            val say = tr("mobile-record-mark")
            Box(Modifier.size(58.dp)) {
                Box(
                    Modifier.fillMaxSize().clip(CircleShape).background(colors.chip).combinedClickable(role = Role.Button, onLongClickLabel = tr("mobile-record-mark-more"), onLongClick = { marking = true }) {
                        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                        meets.mark("important")
                    }.semantics { contentDescription = say },
                    Alignment.Center,
                ) { Glyph("flag", null, size = 23.dp, tint = colors.text) }
                if (n.marks > 0u) Box(Modifier.align(Alignment.TopEnd).heightIn(min = 20.dp).clip(CircleShape).background(colors.accent).padding(horizontal = 7.dp), Alignment.Center) { Text("${n.marks}", color = colors.onAccent, style = MaterialTheme.typography.labelSmall) }
            }
            val stop = tr("mobile-record-stop")
            Box(Modifier.size(78.dp).clip(CircleShape).background(Red).clickable(role = Role.Button) { meets.stop() }.semantics { contentDescription = stop }, Alignment.Center) { Box(Modifier.size(26.dp).clip(RoundedCornerShape(6.dp)).background(Color.White)) }
            val paused = n.look == RecordLook.PAUSED
            val pause = tr(if (paused) "mobile-record-resume" else "mobile-record-pause")
            Box(Modifier.size(58.dp).clip(CircleShape).background(colors.chip).clickable(role = Role.Button) { meets.pause(!paused) }.semantics { contentDescription = pause }, Alignment.Center) { Glyph(if (paused) "mic" else "pause", null, size = 23.dp, tint = colors.text) }
        }
    }
    if (helping && n.look.live) MeetingHelp(phone) { helping = false }
    if (naming) Ask(tr("common-rename"), n.title, { naming = false }) { phone.nameRecording(it) }
    if (dropping) DropMeeting(n.title, { dropping = false }, true) { phone.dropRecording() }
    if (marking) {
        var words by remember { mutableStateOf("") }
        Sheet({ marking = false }) {
            Text(tr("mobile-record-mark"), Modifier.padding(bottom = 12.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
            Field(words, tr("mobile-meet-mark-words")) { words = it }
            Spacer(Modifier.height(8.dp))
            for ((kind, icon) in MOMENTS) Item(tr("mobile-mark-$kind"), onClick = { meets.mark(kind, words); marking = false }, lead = { Lead(icon) })
        }
    }
}

/** While it goes on and something else is seen. */
@Composable
fun Going(phone: Phone, modifier: Modifier) {
    val n = phone.meets.now
    LaunchedEffect(n?.look?.over) { if (n?.look?.over == true) phone.recorded() }
    val shown = n != null && !n.look.over && phone.place != Place.Recording && !phone.palette && !phone.treeOpen
    var last by remember { mutableStateOf(n) }
    if (n != null) last = n
    AnimatedVisibility(shown, modifier.navigationBarsPadding().padding(bottom = if (phone.place.framed && LocalShape.current == Shape.Phone) 80.dp else 20.dp), slideInVertically { it / 2 } + fadeIn(), slideOutVertically { it / 2 } + fadeOut()) {
        val l = last ?: return@AnimatedVisibility
        val shape = RoundedCornerShape(22.dp)
        Row(Modifier.shadow(10.dp, shape).clip(shape).background(colors.raised).border(1.dp, colors.lineStrong, shape).clickable(role = Role.Button) { phone.go(Place.Recording) }.height(44.dp).padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(9.dp).clip(CircleShape).background(if (l.look == RecordLook.RECORDING) Red else colors.faint))
            Text(tr(when (l.look) { RecordLook.RECORDING -> "mobile-recording"; RecordLook.PAUSED -> "mobile-record-paused"; else -> if (l.voices) "meet-page-step-speakers" else if (l.hears || l.far) "mobile-transcribing" else "mobile-meet-keeping" }), Modifier.padding(start = 9.dp), colors.strong, style = MaterialTheme.typography.labelLarge)
            Text(if (l.look.live) clock(l.elapsedMs) else "${(l.done * 100).toInt()} %", Modifier.padding(start = 9.dp), colors.second, style = MaterialTheme.typography.labelLarge.copy(fontFeatureSettings = "tnum"))
        }
    }
}

// ------------------------------------------------------------------ one that was

/** In its page: what it is, and the way in. */
@Composable
fun MeetingCard(phone: Phone, page: app.folio.PageState, block: String) {
    var m by remember { mutableStateOf<MeetingSeen?>(null) }
    LaunchedEffect(block, page.edited, phone.files, phone.meetings) { m = withContext(phone.calls) { runCatching { phone.notebook?.meeting(page.id, block) }.getOrNull() } ?: m }
    val shape = RoundedCornerShape(14.dp)
    val going = phone.meets.now?.takeIf { it.block == block && !it.look.over }
    Column(Modifier.padding(vertical = 6.dp).fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable(role = Role.Button) { phone.go(if (going != null) Place.Recording else Place.Meeting(page.id, block)) }.padding(14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(34.dp).clip(RoundedCornerShape(11.dp)).background(if (going != null) Red else colors.accentSoft), Alignment.Center) { Glyph("mic", null, size = 16.dp, tint = if (going != null) Color.White else colors.accentText) }
            Column(Modifier.weight(1f).padding(start = 12.dp)) {
                Text(m?.title?.ifBlank { null } ?: tr("mobile-meeting"), color = colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                val s = m
                Text(if (going != null) tr("mobile-recording") else if (s == null) "" else listOfNotNull(s.atMs.takeIf { it > 0 }?.let { dayText("${dayOf(it)}") }, s.durationMs.takeIf { it > 0 }?.let(::lasted)).joinToString(" · "), color = colors.faint, maxLines = 1, style = MaterialTheme.typography.bodySmall)
            }
            Glyph("chevron-right", null, size = 16.dp, tint = colors.faint)
        }
        val line = m?.let { it.narrative.ifBlank { it.turns.joinToString(" ") { t -> t.text } } }.orEmpty()
        if (line.isNotBlank()) Text(line, Modifier.padding(top = 10.dp), colors.second, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MeetingScreen(phone: Phone, at: Place.Meeting) {
    val nb = phone.notebook ?: return
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    val ears = ears(phone)
    var m by remember { mutableStateOf<MeetingSeen?>(null) }
    var player by remember { mutableStateOf<Player?>(null) }
    var menu by remember { mutableStateOf(false) }
    var naming by remember { mutableStateOf(false) }
    var silencing by remember { mutableStateOf(false) }
    var consent by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<Int?>(null) }
    var speaker by remember { mutableStateOf<String?>(null) }
    var summing by remember { mutableStateOf<Pair<Summing, Job>?>(null) }
    var part by remember { mutableFloatStateOf(0f) }
    var failed by remember { mutableStateOf<String?>(null) }
    var dropping by remember { mutableStateOf(false) }
    var hearing by remember { mutableStateOf(false) }
    var read by remember { mutableIntStateOf(0) }
    var talk by remember { mutableStateOf(emptyList<MeetingTalk>()) }
    var hints by remember { mutableStateOf(emptyList<MeetingHint>()) }
    var out by remember { mutableStateOf(false) }
    var cutting by remember { mutableStateOf(false) }
    var marking by remember { mutableStateOf<MeetingMark?>(null) }
    var adding by remember { mutableStateOf(false) }
    // What is looked for in the words. `null`: nothing.
    var seek by remember { mutableStateOf<String?>(null) }
    // Until where a sample of a voice is heard.
    var until by remember { mutableStateOf<Pair<String, Long>?>(null) }
    LaunchedEffect(at, read, phone.files, phone.meetings) {
        try {
            val (s, a) = withContext(phone.calls) { nb.meeting(at.page, at.block).let { it to if (it.audio == AudioLook.HERE && player == null) runCatching { nb.meetingAudio(at.page, at.block) }.getOrNull() else null } }
            m = s
            withContext(phone.calls) { runCatching { nb.meetingTalk(at.page, at.block) to nb.meetingHints(at.page, at.block) }.getOrNull() }?.let { talk = it.first; hints = it.second }
            if (a != null) player = Player(c, a, phone.likes.skipSilence)
            if (s.audio != AudioLook.HERE) { player?.pause(); player = null }
        } catch (e: Problem) {
            phone.notice = e.said
            phone.goBack()
        }
    }
    LaunchedEffect(Unit) { phone.quill.look() }
    LaunchedEffect(player?.at, player?.playing) { val u = until; val p = player; if (u != null && p != null) { if (!p.playing) until = null else if (p.at >= u.second) { p.pause(); until = null } } }
    DisposableEffect(Unit) { onDispose { player?.pause(); summing?.first?.cancel() } }
    fun change(f: app.folio.core.Notebook.() -> Unit) = phone.call(f = { nb.f() }, then = { read++; phone.look() })
    fun sum() {
        failed = null
        if (phone.quill.now == null) return phone.go(Place.Quill)
        if (phone.quill.sums == null) { failed = tr("quillset-meet-task-off"); return }
        if (!phone.quill.maySum) { consent = true; return }
        val how = Summing()
        part = 0f
        summing = how to scope.launch {
            val watch = launch { while (true) { part = how.part(); delay(200) } }
            try {
                // Not in the line of the other calls: it may take minutes.
                withContext(Dispatchers.IO) { nb.meetingSum(at.page, at.block, how) }
                // «Al resumir»: what the person chose.
                if (phone.likes.keepSound == "afterSummary") { player?.pause(); player = null; withContext(phone.calls) { nb.meetingSilence(at.page, at.block) } }
                read++
                phone.look()
            } catch (e: Problem) {
                failed = e.said
            } finally {
                watch.cancel()
                summing = null
            }
        }
    }
    val s = m
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("chevron-left", tr("mobile-back")) { phone.goBack() }
            Text(tr("mobile-meeting"), Modifier.weight(1f).padding(start = 4.dp), colors.second, style = MaterialTheme.typography.titleSmall)
            if (s != null && s.turns.isNotEmpty()) IconBtn("search", tr("meet-page-ph-search"), on = seek != null) { seek = if (seek == null) "" else null }
            IconBtn("file-text", tr("mobile-meet-page")) { phone.go(Place.Page(at.page)) }
            if (s != null) Box {
                IconBtn("ellipsis", tr("mobile-more")) { menu = true }
                DropdownMenu(menu, { menu = false }, containerColor = colors.raised) {
                    @Composable fun one(name: String, icon: String, danger: Boolean = false, f: () -> Unit) = DropdownMenuItem({ Text(tr(name), color = if (danger) colors.danger else colors.text) }, { menu = false; f() }, leadingIcon = { Glyph(icon, null, size = 18.dp, tint = if (danger) colors.danger else colors.muted) })
                    one("meet-page-export", "download") { out = true }
                    if (!s.writable) return@DropdownMenu
                    one("common-rename", "pencil") { naming = true }
                    if (player != null) one("meet-page-trim-menu", "scissors") { player?.pause(); cutting = true }
                    if (s.turns.isNotEmpty() && player != null && (phone.quill.hears != null || ears?.models?.any { it.ready } == true)) one("mobile-meet-again", "refresh-cw") { player?.pause(); if (phone.quill.hears != null) hearing = true else phone.hear(at.page, at.block) }
                    if (s.audio != AudioLook.NONE) one("mobile-meet-silence", "trash-2", true) { silencing = true }
                    one("mobile-meet-delete", "trash-2", true) { dropping = true }
                }
            }
        }
        AnimatedVisibility(seek != null) {
            Field(seek.orEmpty(), tr("meet-page-ph-search"), Modifier.padding(16.dp, 4.dp, 16.dp, 8.dp), focus = true) { seek = it }
        }
        val want = seek.orEmpty().trim()
        if (s != null && want.isNotEmpty()) {
            val hits = remember(s, want) { s.turns.indices.filter { fold(s.turns[it].text).contains(fold(want)) } }
            LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(20.dp, 4.dp, 20.dp, 90.dp)) {
                if (hits.isEmpty()) item { Text(tr("meet-page-no-hits"), Modifier.padding(top = 18.dp).fillMaxWidth(), colors.faint, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyMedium) }
                items(hits, { it }) { i -> Said1(s.turns[i], true, player, s.writable, { speaker = s.turns[i].speaker }) { editing = i } }
            }
        } else if (s != null) LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(20.dp, 4.dp, 20.dp, 90.dp)) {
            item {
                Text(s.title.ifBlank { tr("mobile-untitled") }, color = colors.strong, style = MaterialTheme.typography.headlineMedium.copy(fontFamily = serif))
                Text(listOfNotNull(s.atMs.takeIf { it > 0 }?.let { longDay(dayOf(it)) }, s.durationMs.takeIf { it > 0 }?.let(::lasted)).joinToString(" · "), Modifier.padding(top = 5.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                when {
                    player != null -> Sound(player!!) { phone.likes.skipSilence(it) }
                    s.audio == AudioLook.AWAY -> Text(tr("mobile-meet-away"), Modifier.padding(top = 14.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                }
                val puts = s.writable && player != null
                if (s.marks.isNotEmpty() || puts) FlowRow(Modifier.padding(top = 12.dp), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) {
                    for (k in s.marks) Mark(k.kind, clock(k.atMs) + " " + k.label.ifBlank { k.name }, s.writable, { player?.seek(k.atMs) }, { marking = k }) { change { meetingUnmark(at.page, at.block, k.id) } }
                    if (puts) Chip(tr("meet-page-add-marker"), "plus") { player?.pause(); adding = true }
                }
                if (s.look == MeetingLook.ELSEWHERE) Text(tr("mobile-meet-elsewhere-sub"), Modifier.padding(top = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                val got = ears?.models?.any { it.ready }
                if (s.turns.isEmpty() && player != null && s.writable && phone.quill.hears != null) Btn(tr("meet-far-again-go"), Modifier.padding(top = 16.dp).fillMaxWidth(), "languages") { player?.pause(); hearing = true }
                else if (s.turns.isEmpty() && player != null && s.writable && ears?.able == true) Btn(tr(if (got == true) "mobile-meet-hear" else "mobile-ear-get"), Modifier.padding(top = 16.dp).fillMaxWidth(), if (got == true) "languages" else "download") { player?.pause(); if (got == true) phone.hear(at.page, at.block) else phone.go(Place.Ears) }
            }
            if (s.turns.isNotEmpty()) item {
                val on = summing
                if (on != null) Column(Modifier.padding(top = 16.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(tr("mobile-meet-summing"), Modifier.weight(1f), colors.second, style = MaterialTheme.typography.labelMedium)
                        TextBtn(tr("mobile-cancel")) { on.first.cancel(); on.second.cancel(); summing = null }
                    }
                    if (part > 0f) LinearProgressIndicator({ part }, Modifier.fillMaxWidth(), colors.accent, colors.chip) else LinearProgressIndicator(Modifier.fillMaxWidth(), colors.accent, colors.chip)
                } else if (s.look != MeetingLook.SUMMED && s.writable) Btn(tr("mobile-meet-sum"), Modifier.padding(top = 16.dp).fillMaxWidth(), "quill", onClick = ::sum)
                Failed(failed)
            }
            if (s.look == MeetingLook.SUMMED) item { Summary(s, player, ::sum.takeIf { s.writable && summing == null }) { i -> change { meetingTask(at.page, at.block, i.toUInt()) } } }
            if (s.turns.isNotEmpty()) item { AskQuill { phone.quill.about(at.page, it) } }
            if (talk.isNotEmpty()) item { Talk(talk) }
            if (s.voices.isNotEmpty()) item {
                Voices(s, player != null, until?.first, { v ->
                    val p = player ?: return@Voices
                    if (until?.first == v.speaker) p.pause()
                    else { p.pause(); p.seek(v.fromMs ?: 0); p.toggle(); until = v.speaker to (v.toMs ?: 0) }
                }, { speaker = it.label }) { v, yes -> change { when (yes) { true -> voiceYes(at.page, at.block, v.speaker); false -> voiceNo(at.page, at.block, v.speaker); null -> voiceBack(at.page, at.block, v.speaker) } } }
            }
            if (hints.isNotEmpty() && s.writable) item { Hints(hints) { h, yes -> change { meetingHint(at.page, at.block, h.label, yes) } } }
            if (s.turns.isNotEmpty()) item { Heading(tr("mobile-meet-words")) }
            itemsIndexed(s.turns) { i, t -> Said1(t, i == 0 || s.turns[i - 1].speaker != t.speaker, player, s.writable, { speaker = t.speaker }) { editing = i } }
        }
    }
    if (hearing && s != null) HearSheet(phone, ears?.models?.any { it.ready } == true, s.durationMs, s.turns.isNotEmpty(), { hearing = false }) { phone.hear(at.page, at.block, it) }
    if (naming && s != null) Ask(tr("common-rename"), s.title, { naming = false }) { change { meetingRename(at.page, at.block, it) } }
    editing?.let { i -> s?.turns?.getOrNull(i)?.let { t ->
        TurnSheet(t.text, t.speaker, s!!.turns.map { it.speaker }.distinct(), { editing = null }) { text, who ->
            // Who first: with no words the turn goes.
            change { who?.let { meetingSaidBy(at.page, at.block, i.toUInt(), it) }; text?.let { meetingCorrect(at.page, at.block, i.toUInt(), it) } }
        }
    } }
    if (out && s != null) MeetingOut(phone, at, s.title, s.atMs.takeIf { it > 0 }?.let { longDay(dayOf(it)) }, player != null) { out = false }
    if (adding) MarkSheet(null, player?.at ?: 0, { adding = false }) { kind, words -> change { meetingMark(at.page, at.block, player?.at ?: 0, kind, words) } }
    marking?.let { k -> MarkSheet(k, k.atMs, { marking = null }) { kind, words -> change { meetingRemark(at.page, at.block, k.id, kind, words) } } }
    player?.let { p -> if (cutting) CutSheet(p.length, p.at, { cutting = false }) { from, to -> p.pause(); player = null; change { meetingCut(at.page, at.block, from, to) } } }
    speaker?.let { w ->
        val v = s?.voices?.firstOrNull { it.label == w }
        if (v == null) Ask(tr("mobile-meet-who"), w, { speaker = null }) { change { meetingSpeaker(at.page, at.block, w, it) } }
        else WhoSheet(phone, v, { speaker = null }) { name, keep -> change { voiceName(at.page, at.block, v.speaker, name, keep) } }
    }
    if (dropping && s != null) DropMeeting(s.title, { dropping = false }) { player?.pause(); phone.dropMeeting(at.page, at.block) }
    if (silencing) Sheet({ silencing = false }) {
        Text(tr("mobile-meet-silence"), color = colors.strong, style = MaterialTheme.typography.titleLarge)
        Text(tr("mobile-meet-silence-sub"), Modifier.padding(top = 6.dp, bottom = 16.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
        Btn(tr("mobile-delete"), Modifier.fillMaxWidth(), "trash-2") { silencing = false; player?.pause(); player = null; change { meetingSilence(at.page, at.block) } }
    }
    val now = phone.quill.sums
    if (consent && now != null) Sheet({ consent = false }) {
        Text(trOf("quillset-consent-title-ask", "name" to now.name), color = colors.strong, style = MaterialTheme.typography.titleLarge)
        Text(trOf("mobile-quill-consent", "to" to now.place), Modifier.padding(top = 6.dp, bottom = 16.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
        Btn(tr("mobile-meet-sum"), Modifier.fillMaxWidth()) { consent = false; phone.quill.allow(SUMMARY) { phone.quill.maySum = true; sum() } }
    }
}

@Composable
private fun Mark(kind: String, text: String, writable: Boolean, onTap: () -> Unit, onEdit: () -> Unit, onDrop: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    Box {
        Row(Modifier.clip(RoundedCornerShape(14.dp)).background(colors.chip).combinedClickable(role = Role.Button, onLongClickLabel = tr("mobile-more"), onLongClick = { if (writable) menu = true }, onClick = onTap).heightIn(min = 34.dp).padding(horizontal = 11.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(MOMENTS.firstOrNull { it.first == kind }?.second ?: "flag", null, size = 14.dp, tint = colors.accent)
            Text(text, Modifier.padding(start = 6.dp), colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall)
        }
        DropdownMenu(menu, { menu = false }, containerColor = colors.raised) {
            Choice("common-edit", "pencil") { menu = false; onEdit() }
            Choice("mobile-delete", "trash-2", true) { menu = false; onDrop() }
        }
    }
}

@Composable
private fun Sound(p: Player, onSkip: (Boolean) -> Unit) {
    val shape = RoundedCornerShape(18.dp)
    var drag by remember { mutableStateOf<Float?>(null) }
    Row(Modifier.padding(top = 14.dp).fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.line, shape).padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
        val say = tr(if (p.playing) "mobile-record-pause" else "mobile-meet-play")
        Box(Modifier.size(44.dp).clip(CircleShape).background(colors.accent).clickable(role = Role.Button) { p.toggle() }.semantics { contentDescription = say }, Alignment.Center) { Glyph(if (p.playing) "pause" else "play", null, size = 19.dp, tint = colors.onAccent) }
        val place = tr("mobile-meet-where")
        Slider(
            drag ?: p.at.toFloat(), { drag = it }, Modifier.weight(1f).padding(horizontal = 10.dp).semantics { contentDescription = place }, valueRange = 0f..maxOf(1f, p.length.toFloat()),
            onValueChangeFinished = { drag?.let { p.seek(it.toLong()) }; drag = null }, colors = SliderDefaults.colors(thumbColor = colors.accent, activeTrackColor = colors.accent, inactiveTrackColor = colors.chip),
        )
        Text(clock(drag?.toLong() ?: p.at) + " / " + clock(p.length), color = colors.faint, style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"))
        val pace = tr("mobile-meet-pace")
        Box(Modifier.heightIn(min = 44.dp).clip(RoundedCornerShape(12.dp)).clickable(onClickLabel = pace, role = Role.Button) { p.faster() }.padding(horizontal = 10.dp), Alignment.Center) { Text("${"%.2f".format(tongue(), p.speed).trimEnd('0').trimEnd(',', '.')}×", color = colors.accent, style = MaterialTheme.typography.labelMedium) }
    }
    Row(Modifier.padding(top = 8.dp)) { Chip(tr("meet-page-skip"), "chevrons-right", p.skip) { p.skip = !p.skip; onSkip(p.skip) } }
}

/** A question about this meeting, or one of those that are always useful. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AskQuill(onAsk: (String) -> Unit) = Column {
    var text by remember { mutableStateOf("") }
    fun go(t: String) { if (t.isNotBlank()) { text = ""; onAsk(t) } }
    Heading(tr("meet-page-ask-section"))
    Field(text, tr("meet-page-ask"), hint = tr("meet-page-ph-ask"), onDone = { go(text) }) { text = it }
    FlowRow(Modifier.padding(top = 9.dp), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) { for (i in 1..3) tr("meet-page-ask-$i").let { q -> Chip(q) { go(q) } } }
}

@Composable
private fun Summary(s: MeetingSeen, player: Player?, again: (() -> Unit)?, onTask: (Int) -> Unit) = Column {
    Heading(tr("mobile-meet-summary"))
    SelectionContainer { Column {
        if (s.narrative.isNotBlank()) Text(s.narrative, color = colors.text, style = MaterialTheme.typography.bodyLarge)
        for (p in s.points) Row(Modifier.padding(top = 8.dp)) {
            Box(Modifier.padding(top = 9.dp, end = 11.dp).size(5.dp).clip(CircleShape).background(colors.accent))
            Text(p, color = colors.text, style = MaterialTheme.typography.bodyMedium)
        }
    } }
    if (s.decisions.isNotEmpty()) {
        Heading(tr("mobile-meet-decisions"))
        for (d in s.decisions) Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).clickable(player != null && d.atMs != null) { d.atMs?.let { player?.seek(it) } }.padding(vertical = 6.dp)) {
            Glyph("check", null, Modifier.padding(top = 2.dp, end = 10.dp), 17.dp, colors.accent)
            Text(d.text, Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
            d.atMs?.let { Text(clock(it), Modifier.padding(start = 8.dp, top = 2.dp), colors.faint, style = MaterialTheme.typography.labelSmall) }
        }
    }
    if (s.actions.isNotEmpty()) {
        Heading(tr("mobile-meet-actions"))
        Card {
            s.actions.forEachIndexed { i, a ->
                if (i > 0) Divide(14.dp)
                Item(a.title, a.note.ifEmpty { null }) {
                    if (a.task != null) Chip(tr("mobile-meet-is-task"), "check", true)
                    else if (s.writable) TextBtn(tr("mobile-meet-make-task")) { onTask(i) }
                }
            }
        }
    }
    Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(s.by?.let { trWith("mobile-meet-by", "who", it) }.orEmpty(), Modifier.weight(1f), colors.faint, style = MaterialTheme.typography.bodySmall)
        if (again != null) TextBtn(tr("mobile-meet-sum-again"), onClick = again)
    }
}

/** What somebody said. Touched, it is heard; held, it is corrected. */
@Composable
private fun Said1(t: Turn, first: Boolean, player: Player?, writable: Boolean, onWho: () -> Unit, onEdit: () -> Unit) {
    val (from, to) = (t.startMs ?: -1) to (t.endMs ?: t.startMs ?: -1)
    val now = player != null && player.playing && player.at in from..maxOf(to, from)
    val shade by androidx.compose.animation.animateColorAsState(if (now) colors.accentSoft else colors.accentSoft.copy(alpha = 0f), label = "now")
    Column(
        Modifier.bleed(8.dp).clip(RoundedCornerShape(12.dp)).background(shade)
            .rightClick(writable, onEdit).combinedClickable(onLongClickLabel = tr("mobile-meet-edit"), onLongClick = { if (writable) onEdit() }) { if (player != null && t.startMs != null) { player.seek(t.startMs!!); if (!player.playing) player.toggle() } }
            .padding(horizontal = 8.dp, vertical = 6.dp).fillMaxWidth(),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (t.speaker.isNotEmpty() && first) Text(t.speaker, Modifier.clip(RoundedCornerShape(8.dp)).clickable(writable, onClick = onWho).padding(end = 8.dp, top = 4.dp, bottom = 4.dp), colors.accentText, style = MaterialTheme.typography.labelMedium)
            t.startMs?.let { Text(clock(it), color = colors.faint, style = MaterialTheme.typography.labelSmall) }
        }
        Text(t.text, color = colors.text, style = MaterialTheme.typography.bodyLarge)
    }
}

/** Something written over what there was. */
@Composable
private fun Ask(title: String, was: String, onClose: () -> Unit, lines: Int = 1, empty: Boolean = false, onDone: (String) -> Unit) {
    var text by remember { mutableStateOf(was) }
    fun done() { if (empty || text.isNotBlank()) { onClose(); if (text != was) onDone(text) } }
    Sheet(onClose) {
        Field(text, title, focus = true, lines = lines, onDone = ::done) { text = it }
        Btn(tr("common-save"), Modifier.padding(top = 14.dp).fillMaxWidth(), enabled = empty || text.isNotBlank(), onClick = ::done)
    }
}

// ------------------------------------------------------------------ how it hears

private fun part(m: EarModel) = if (m.bytes == 0uL) 0 else (m.done.toDouble() * 100 / m.bytes.toDouble()).toInt()

@Composable
fun EarsScreen(phone: Phone) {
    val app = phone.getApplication<app.folio.FolioPhone>()
    var again by remember { mutableIntStateOf(0) }
    val e = ears(phone, again)
    val scope = rememberCoroutineScope()
    fun act(f: app.folio.core.Folio.() -> Unit) = scope.launch {
        try { withContext(Dispatchers.IO) { app.folio.f() } } catch (p: Problem) { phone.notice = p.said }
        again++
    }
    Screen(tr("mobile-meetings"), phone::goBack) {
        if (e == null) return@Screen
        Heading(tr("mobile-ears"))
        if (!e.able) { Card { Text(tr("mobile-ear-old"), Modifier.padding(16.dp), colors.second, style = MaterialTheme.typography.bodyMedium) }; return@Screen }
        Card {
            e.models.forEachIndexed { i, m ->
                if (i > 0) Divide(14.dp)
                Row(Modifier.fillMaxWidth().clickable(m.ready && !m.chosen) { act { earChoose(m.id) } }.padding(start = 14.dp, end = 6.dp, top = 10.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(m.name, color = colors.text, style = MaterialTheme.typography.bodyMedium)
                            if (m.ready && m.chosen) { Spacer(Modifier.width(8.dp)); Chip(tr("mobile-quill-in-use"), on = true) }
                        }
                        Text(m.trouble ?: m.note, Modifier.padding(top = 2.dp), if (m.trouble != null) colors.danger else colors.faint, style = MaterialTheme.typography.bodySmall)
                        Text(if (m.going) trOf("mobile-ear-coming", "part" to part(m)) else trOf("mobile-ear-size", "n" to m.bytes.toLong() / 1_000_000), color = colors.faint, style = MaterialTheme.typography.bodySmall)
                        AnimatedVisibility(m.going) { LinearProgressIndicator({ part(m) / 100f }, Modifier.padding(top = 8.dp, end = 10.dp).fillMaxWidth(), colors.accent, colors.chip) }
                    }
                    when {
                        m.going -> IconBtn("x", tr("mobile-cancel")) { act { earStop(m.id) } }
                        m.ready -> IconBtn("trash-2", tr("mobile-delete")) { act { earDrop(m.id) } }
                        else -> IconBtn("download", tr("mobile-ear-download")) { act { earGet(m.id) } }
                    }
                }
            }
        }
        Text(tr("mobile-ear-where"), Modifier.padding(top = 10.dp, start = 2.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        VoicesPart(phone, again) { f -> act(f) }
        Heading(tr("mobile-ear-language"))
        PickOne(listOf(tr("mobile-ear-any")) + LANGUAGES.map { it.second }, TONGUES.indexOf(e.language).coerceAtLeast(0)) { act { earLanguage(TONGUES[it]) } }
    }
}

// ------------------------------------------------------------------ who speaks

/** Who was told by the voice: named, asked for or nobody yet. */
@Composable
private fun Voices(s: MeetingSeen, sounds: Boolean, playing: String?, onHear: (MeetingVoice) -> Unit, onName: (MeetingVoice) -> Unit, onSay: (MeetingVoice, Boolean?) -> Unit) = Column {
    Heading(tr("meet-page-voices-title"), s.voices.count { it.look == VoiceLook.KNOWN || it.look == VoiceLook.NAMED }.let { if (it == s.voices.size) tr("meet-page-voices-all-named") else trOf("meet-page-voices-named-of", "named" to it, "total" to s.voices.size) })
    Card {
        s.voices.forEachIndexed { i, v ->
            if (i > 0) Divide(14.dp)
            var menu by remember { mutableStateOf(false) }
            val maybe = v.look == VoiceLook.MAYBE && s.writable
            Column(Modifier.animateContentSize()) {
                val state = tr(when (v.look) {
                    VoiceLook.KNOWN -> "meet-page-voices-st-recognised"
                    VoiceLook.NAMED -> if (v.name != null) "meet-page-voices-st-confirmed" else "meet-page-voices-st-named"
                    VoiceLook.SHORT -> "meet-page-voices-st-short"
                    VoiceLook.MAYBE, VoiceLook.NEW -> "meet-page-voices-st-new"
                })
                Item(v.label, if (maybe) trOf("meet-page-voices-maybe", "name" to v.name.orEmpty()) else state, { if (s.writable) onName(v) }, lead = {
                    val on = playing == v.speaker
                    if (sounds && v.fromMs != null) IconBtn(if (on) "pause" else "play", tr(if (on) "meet-page-voices-tip-stop" else "meet-page-voices-tip-listen") + " · " + v.label, size = 40.dp) { onHear(v) } else Lead("user")
                }) {
                    if (s.writable && (v.undo || v.look == VoiceLook.KNOWN)) Box {
                        IconBtn("ellipsis", tr("mobile-more") + " · " + v.label, size = 40.dp) { menu = true }
                        DropdownMenu(menu, { menu = false }, containerColor = colors.raised) {
                            if (v.look == VoiceLook.KNOWN) Item(trOf("meet-page-voices-not", "name" to v.label), null, { menu = false; onSay(v, false) })
                            if (v.undo) Item(tr("mobile-undo"), null, { menu = false; onSay(v, null) })
                        }
                    }
                }
                if (maybe) Row(Modifier.padding(start = 14.dp, end = 14.dp, bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
                    Btn(tr("meet-page-voices-yes")) { onSay(v, true) }
                    Btn(tr("meet-page-voices-no"), primary = false) { onSay(v, false) }
                    TextBtn(tr("meet-page-voices-other")) { onName(v) }
                }
            }
        }
    }
}

/** Who it is: written, or one of the saved voices. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WhoSheet(phone: Phone, v: MeetingVoice, onClose: () -> Unit, onDone: (String, Boolean) -> Unit) {
    var text by remember { mutableStateOf(if (v.look == VoiceLook.KNOWN || v.look == VoiceLook.NAMED) v.label else "") }
    var keep by remember { mutableStateOf(phone.likes.keepVoices) }
    var saved by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(Unit) { saved = withContext(phone.calls) { runCatching { phone.notebook?.voices().orEmpty().map { it.name }.distinct().take(8) }.getOrDefault(emptyList()) } }
    fun done(t: String) { if (t.isNotBlank()) { onClose(); onDone(t, keep && v.look != VoiceLook.SHORT) } }
    Sheet(onClose) {
        SheetTitle(v.label, if (v.look == VoiceLook.SHORT) tr("meet-page-voices-st-short") else null)
        Field(text, tr("mobile-meet-who"), focus = true, onDone = { done(text) }) { text = it }
        if (saved.isNotEmpty()) FlowRow(Modifier.padding(top = 10.dp), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) { for (n in saved) Chip(n, on = n == text) { text = n } }
        if (v.look != VoiceLook.SHORT) {
            Switch(tr("meet-voices-remember-pop"), null, keep) { keep = it }
            AnimatedVisibility(keep) { Text(tr("meet-voices-privacy-biometric"), color = colors.faint, style = MaterialTheme.typography.bodySmall) }
        }
        Btn(tr("common-save"), Modifier.padding(top = 14.dp).fillMaxWidth(), enabled = text.isNotBlank()) { done(text) }
    }
}

/** Telling who speaks, among how it hears. */
@Composable
private fun VoicesPart(phone: Phone, again: Int, act: (app.folio.core.Folio.() -> Unit) -> Unit) {
    val app = phone.getApplication<app.folio.FolioPhone>()
    val likes = phone.likes
    var e by remember { mutableStateOf<EarVoices?>(null) }
    LaunchedEffect(again) { do { e = withContext(Dispatchers.IO) { app.folio.earVoices() }; delay(500) } while (e?.going == true) }
    Heading(tr("meet-settings-page-speakers"))
    Card {
        Switch(tr("meet-settings-split-speakers"), tr("mobile-ear-split-sub"), likes.splitVoices) { likes.splitVoices(it); if (it && e?.ready == false && e?.going == false) act { earVoicesGet() } }
        val v = e
        AnimatedVisibility(likes.splitVoices && v != null) {
            if (v != null) Column {
                Divide(14.dp)
                val part = if (v.bytes == 0uL) 0 else (v.done.toDouble() * 100 / v.bytes.toDouble()).toInt()
                Item(tr("mobile-ear-split-models"), v.trouble ?: if (v.going) trOf("mobile-ear-coming", "part" to part) else trOf("mobile-ear-size", "n" to v.bytes.toLong() / 1_000_000), lead = { Lead("users") }) {
                    when {
                        v.going -> IconBtn("x", tr("mobile-cancel") + " · " + tr("mobile-ear-split-models")) { act { earVoicesStop() } }
                        v.ready -> IconBtn("trash-2", tr("mobile-delete") + " · " + tr("mobile-ear-split-models")) { act { earVoicesDrop() } }
                        else -> IconBtn("download", tr("mobile-ear-download") + " · " + tr("mobile-ear-split-models")) { act { earVoicesGet() } }
                    }
                }
                AnimatedVisibility(v.going) { LinearProgressIndicator({ part / 100f }, Modifier.padding(14.dp, 0.dp, 14.dp, 12.dp).fillMaxWidth(), colors.accent, colors.chip) }
                if (phone.notebook != null) { Divide(14.dp); Item(tr("meet-voices-section-title"), onClick = { phone.go(Place.Voices) }, lead = { Lead("user") }) { Glyph("chevron-right", null, size = 18.dp, tint = colors.faint) } }
            }
        }
    }
}

/** «Voces conocidas», of the notebook that is open. */
@Composable
fun VoicesScreen(phone: Phone) {
    val nb = phone.notebook ?: return
    val c = LocalContext.current
    val likes = phone.likes
    val scope = rememberCoroutineScope()
    var read by remember { mutableIntStateOf(0) }
    var all by remember { mutableStateOf<List<SavedVoice>?>(null) }
    var one by remember { mutableStateOf<SavedVoice?>(null) }
    var naming by remember { mutableStateOf<SavedVoice?>(null) }
    var merging by remember { mutableStateOf<SavedVoice?>(null) }
    var dropping by remember { mutableStateOf(false) }
    var back by remember { mutableStateOf<Pair<String, VoicesBack>?>(null) }
    var player by remember { mutableStateOf<Player?>(null) }
    var playing by remember { mutableStateOf<SavedVoice?>(null) }
    LaunchedEffect(read, phone.meetings) { all = withContext(phone.calls) { runCatching { nb.voices() }.getOrNull() } }
    LaunchedEffect(back) { if (back != null) { delay(8000); back = null } }
    LaunchedEffect(player?.at, player?.playing) { val p = player; val v = playing; if (p != null && v != null && (!p.playing || p.at >= v.toMs)) { p.pause(); player = null; playing = null } }
    DisposableEffect(Unit) { onDispose { player?.pause() } }
    fun <T> act(f: app.folio.core.Notebook.() -> T, then: (T) -> Unit = {}) = phone.call(f = { nb.f() }, then = { read++; then(it) })
    fun hear(v: SavedVoice) {
        val same = playing?.id == v.id
        player?.pause(); player = null; playing = null
        val (p, b) = (v.page ?: return) to (v.block ?: return)
        if (!same) scope.launch {
            val a = withContext(phone.calls) { runCatching { nb.meetingAudio(p, b) }.getOrNull() } ?: run { phone.notice = app.folio.core.tr("meet-voices-sample-missing"); return@launch }
            player = Player(c, a).also { it.seek(v.fromMs); it.toggle() }
            playing = v
        }
    }
    Screen(tr("meet-voices-section-title"), phone::goBack) {
        Card {
            Switch(tr("meet-voices-recognise"), null, likes.knowVoices) { likes.knowVoices(it) }
            Divide(14.dp)
            Switch(tr("meet-voices-offer"), null, likes.keepVoices) { likes.keepVoices(it) }
            Divide(14.dp)
            Switch(tr("meet-voices-attendees"), null, likes.guestsFirst) { likes.guestsFirst(it) }
        }
        val list = all ?: return@Screen
        Heading(tr("meet-voices-in-notebook"))
        AnimatedVisibility(back != null) {
            back?.let { (say, b) -> Row(Modifier.padding(bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) { Text(say, Modifier.weight(1f), colors.second, style = MaterialTheme.typography.bodyMedium); TextBtn(tr("mobile-undo")) { back = null; act({ voicesRestore(b) }) } } }
        }
        if (list.isEmpty()) Text(tr("meet-voices-empty-body"), Modifier.padding(top = 4.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
        else Card {
            list.forEachIndexed { i, v ->
                if (i > 0) Divide(14.dp)
                Item(v.name, listOfNotNull(tr("meet-voices-learning").takeIf { v.learning }, v.facts, v.heard).joinToString(" · "), { one = v }, lead = {
                    val on = playing?.id == v.id
                    if (v.page != null) IconBtn(if (on) "pause" else "play", tr(if (on) "meet-voices-stop" else "meet-voices-listen") + " · " + v.name, size = 40.dp) { hear(v) } else Lead("user")
                })
            }
        }
        if (list.isNotEmpty()) Btn(tr("meet-voices-forget-all"), Modifier.padding(top = 14.dp), "trash-2", primary = false) { dropping = true }
        Text(tr("meet-voices-privacy-body"), Modifier.padding(top = 16.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        Text(tr("meet-voices-privacy-biometric"), Modifier.padding(top = 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    }
    one?.let { v -> Sheet({ one = null }) {
        SheetTitle(v.name, v.facts)
        Item(tr("meet-voices-m-rename"), onClick = { one = null; naming = v }, lead = { Lead("pencil") })
        if ((all?.size ?: 0) > 1) Item(tr("meet-voices-m-merge"), onClick = { one = null; merging = v }, lead = { Lead("users") })
        val say = trOf("meet-voices-forgotten", "name" to v.name)
        Item(tr("meet-voices-m-forget"), onClick = { one = null; act({ voiceForget(v.id) }) { back = say to it } }, danger = true, lead = { Lead("trash-2") })
    } }
    naming?.let { v -> Ask(tr("meet-voices-m-rename"), v.name, { naming = null }) { act({ voiceRename(v.id, it) }) } }
    merging?.let { v -> Sheet({ merging = null }) {
        SheetTitle(tr("meet-voices-m-merge"), v.name)
        val say = trOf("meet-voices-merged", "name" to v.name)
        for (o in all.orEmpty().filter { it.id != v.id }) Item(o.name, o.facts, { merging = null; act({ voicesMerge(v.id, o.id) }) { back = say to it } }, lead = { Lead("user") })
    } }
    if (dropping) Sheet({ dropping = false }) {
        val what = all.orEmpty().size.let { if (it == 1) tr("meet-voices-confirm-all-one") else trOf("meet-voices-confirm-all-many", "n" to it) }
        SheetTitle(tr("meet-voices-forget-all"), trOf("meet-voices-confirm-all", "what" to what, "nb" to nb.name()))
        Btn(tr("meet-voices-forget-all"), Modifier.fillMaxWidth(), "trash-2") { dropping = false; act({ voicesForgetAll() }) }
    }
}
