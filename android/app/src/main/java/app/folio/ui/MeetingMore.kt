package app.folio.ui

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RangeSlider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import app.folio.Carry
import app.folio.FolioPhone
import app.folio.Lent
import app.folio.Phone
import app.folio.Place
import app.folio.QUESTIONS
import app.folio.clock
import app.folio.core.HelpNow
import app.folio.core.MeetingAsk
import app.folio.core.MeetingHint
import app.folio.core.MeetingKeys
import app.folio.core.MeetingMark
import app.folio.core.MeetingTalk
import app.folio.core.Problem
import app.folio.core.tr
import app.folio.said
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** How long the audio is kept (`Retention` of the core). */
val KEPT = listOf("always" to "meet-ret-always", "year" to "meet-ret-year", "days90" to "meet-ret-90", "days30" to "meet-ret-30", "afterSummary" to "meet-ret-after-summary")

/** Who talked, and how much. */
@Composable
internal fun Talk(list: List<MeetingTalk>) = Column {
    Heading(tr("meet-page-talk"))
    for (t in list) Column(Modifier.fillMaxWidth().padding(bottom = 14.dp)) {
        Row {
            Text(t.speaker, Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
            Text(t.much, color = colors.second, style = MaterialTheme.typography.bodySmall)
        }
        var full by remember { mutableStateOf(false) }
        LaunchedEffect(Unit) { full = true }
        val part by animateFloatAsState(if (full) t.share else 0f, label = "share")
        LinearProgressIndicator({ part }, Modifier.padding(vertical = 7.dp).fillMaxWidth(), colors.accent, colors.chip)
        Text(t.facts, color = colors.faint, style = MaterialTheme.typography.bodySmall)
    }
}

/** Who the generic ones may be, as Quill thinks. */
@Composable
internal fun Hints(list: List<MeetingHint>, on: (MeetingHint, Boolean) -> Unit) = Column {
    Heading(tr("meet-page-suggests"))
    Card {
        list.forEachIndexed { i, h ->
            if (i > 0) Divide(14.dp)
            Column(Modifier.padding(14.dp, 10.dp, 6.dp, 4.dp)) {
                Text("${h.label} ${tr("meet-page-is")} ${h.name}", color = colors.text, style = MaterialTheme.typography.bodyMedium)
                if (h.why.isNotBlank()) Text(h.why, Modifier.padding(top = 2.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                Row(Modifier.fillMaxWidth(), Arrangement.End) {
                    TextBtn(tr("meet-page-no")) { on(h, false) }
                    TextBtn(tr("meet-page-accept")) { on(h, true) }
                }
            }
        }
    }
}

/** What it is and what it says. */
@Composable
internal fun MarkSheet(was: MeetingMark?, at: Long, onClose: () -> Unit, onDone: (String, String) -> Unit) {
    var words by remember { mutableStateOf(was?.label.orEmpty()) }
    var kind by remember { mutableStateOf(was?.kind ?: "note") }
    Sheet(onClose) {
        SheetTitle(tr("meet-pop-marker"), clock(was?.atMs ?: at))
        Field(words, tr("meet-page-ph-mark"), onDone = { onClose(); onDone(kind, words) }) { words = it }
        Label(tr("meet-pop-marker-type"))
        PickOne(MOMENTS.map { tr("mobile-mark-${it.first}") }, MOMENTS.indexOfFirst { it.first == kind }) { kind = MOMENTS[it].first }
        Btn(tr("common-save"), Modifier.padding(top = 16.dp).fillMaxWidth()) { onClose(); onDone(kind, words) }
    }
}

/** What was said in one turn, and who said that one. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun TurnSheet(was: String, speaker: String, all: List<String>, onClose: () -> Unit, onDone: (String?, String?) -> Unit) {
    var text by remember { mutableStateOf(was) }
    var who by remember { mutableStateOf(speaker) }
    fun done() { onClose(); if (text != was || who != speaker) onDone(text.takeIf { it != was }, who.trim().takeIf { it != speaker }) }
    Sheet(onClose) {
        Field(text, tr("mobile-meet-edit"), lines = 4) { text = it }
        Spacer(Modifier.height(10.dp))
        Field(who, tr("meet-page-who-said"), onDone = ::done) { who = it }
        val others = all.filter { it.isNotEmpty() && it != who }
        AnimatedVisibility(others.isNotEmpty()) { FlowRow(Modifier.padding(top = 10.dp), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) { for (o in others) Chip(o) { who = o } } }
        Btn(tr("common-save"), Modifier.padding(top = 14.dp).fillMaxWidth(), onClick = ::done)
    }
}

/** Only a part of the audio stays. */
@Composable
internal fun CutSheet(length: Long, at: Long, onClose: () -> Unit, onCut: (Long, Long) -> Unit) {
    // As the desktop: from where it is being heard, or up to there when that is past the half.
    var from by remember { mutableStateOf(if (at < length / 2) at else 0L) }
    var to by remember { mutableStateOf(if (at >= length / 2 && at < length) at else length) }
    Sheet(onClose) {
        SheetTitle(tr("meet-page-trim-title"))
        Row {
            Text(tr("meet-page-from") + " " + clock(from), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.titleSmall)
            Text(tr("meet-page-to") + " " + clock(to), color = colors.text, style = MaterialTheme.typography.titleSmall)
        }
        val say = tr("meet-page-trim-title")
        RangeSlider(
            from.toFloat()..to.toFloat(), { from = it.start.toLong(); to = it.endInclusive.toLong() }, Modifier.semantics { contentDescription = say }, valueRange = 0f..maxOf(1f, length.toFloat()),
            colors = SliderDefaults.colors(thumbColor = colors.accent, activeTrackColor = colors.accent, inactiveTrackColor = colors.chip),
        )
        Text(tr("meet-page-trim-warn"), Modifier.padding(vertical = 10.dp), colors.second, style = MaterialTheme.typography.bodySmall)
        Btn(tr("meet-page-trim"), Modifier.fillMaxWidth(), "scissors", enabled = to - from >= 1000 && (from > 0 || to < length)) { onClose(); onCut(from, to) }
    }
}

/** Out of the notebook: its words, or its audio. */
@Composable
internal fun MeetingOut(phone: Phone, at: Place.Meeting, title: String, day: String?, sound: Boolean, onClose: () -> Unit) {
    val nb = phone.notebook ?: return
    val c = LocalContext.current
    val clip = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    var ready by remember { mutableStateOf<File?>(null) }
    var busy by remember { mutableStateOf(false) }
    val kept = tr("mobile-export-kept")
    val lost = tr("mobile-export-lost")
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { to: Uri? ->
        val f = ready
        if (to != null && f != null) scope.launch { phone.notice = if (withContext(Dispatchers.IO) { Carry.save(c, f, to) }) kept else lost; onClose() }
    }
    fun make(audio: Boolean, then: (File) -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                val f = Lent.out(c, title.ifBlank { tr("mobile-meeting") } + if (audio) ".wav" else ".md")
                // An hour of audio takes its time: not in the line of the other calls.
                withContext(Dispatchers.IO) { if (audio) nb.meetingSound(at.page, at.block, f.path) else f.writeText(nb.meetingMarkdown(at.page, at.block, day)) }
                ready = f
                then(f)
            } catch (e: Problem) {
                phone.notice = e.said
            } finally {
                busy = false
            }
        }
    }
    Sheet(onClose) {
        SheetTitle(tr("meet-page-export"))
        if (busy) LinearProgressIndicator(Modifier.padding(bottom = 8.dp).fillMaxWidth(), colors.accent, colors.chip)
        Item(tr("meet-page-export-save"), onClick = { make(false) { save.launch(it.name) } }, lead = { Lead("download") })
        Item(tr("mobile-file-share"), "Markdown", { make(false) { Lent.show(c, it, true); onClose() } }, lead = { Lead("share-2") })
        Item(tr("meet-page-export-copy"), onClick = { phone.call(f = { nb.meetingMarkdown(at.page, at.block, day) }, then = { clip.setText(AnnotatedString(it)); phone.notice = tr("meet-page-md-copied"); onClose() }) }, lead = { Lead("copy") })
        if (sound) Item(tr("meet-page-export-audio"), onClick = { make(true) { save.launch(it.name) } }, lead = { Lead("volume-2") })
    }
}

// ------------------------------------------------------------------ the help while it goes on

@Composable
internal fun MeetingHelp(phone: Phone, onClose: () -> Unit) {
    val r = phone.meets.going ?: return onClose()
    val nb = phone.notebook
    val app = phone.getApplication<FolioPhone>()
    var h by remember { mutableStateOf<HelpNow?>(null) }
    var again by remember { mutableIntStateOf(0) }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    var consent by remember { mutableStateOf<Pair<String, String>?>(null) }
    val scope = rememberCoroutineScope()
    // The agenda may be changed in the page, here or in another device.
    LaunchedEffect(again) { while (true) { h = withContext(phone.calls) { r.help() }; delay(3000) } }
    fun act(f: () -> Unit) = phone.call(f = { f() }, then = { again++; phone.page?.reload() })
    fun ask() {
        if (busy || nb == null) return
        failed = null
        busy = true
        scope.launch {
            try {
                val (by, may) = withContext(phone.calls) { app.folio.quillNowFor(QUESTIONS) to nb.quillAllowedFor(QUESTIONS) }
                if (by == null) { onClose(); phone.go(Place.Quill) }
                else if (!may) consent = by.name to by.place
                else { withContext(Dispatchers.IO) { r.helpAsk() }; again++ }
            } catch (e: Problem) {
                failed = e.said
            } finally {
                busy = false
            }
        }
    }
    Sheet(onClose) {
        Column(Modifier.verticalScroll(rememberScrollState()).animateContentSize()) {
            SheetTitle(tr("meet-page-help"))
            val to = consent
            val now = h
            if (to != null) {
                Text(trOf("quillset-consent-title-ask", "name" to to.first), color = colors.strong, style = MaterialTheme.typography.titleSmall)
                Text(trOf("mobile-quill-consent", "to" to to.second), Modifier.padding(top = 6.dp, bottom = 16.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                Btn(tr("meet-page-help-ask"), Modifier.fillMaxWidth()) { consent = null; phone.quill.allow(QUESTIONS) { ask() } }
                return@Column
            }
            Label(tr("meet-page-help-suggestions"))
            if (now?.suggestions.isNullOrEmpty()) Text(tr(if (now?.asked == true) "meet-page-help-nothing" else "meet-page-help-what"), color = colors.second, style = MaterialTheme.typography.bodyMedium)
            else for (s in now!!.suggestions) Text(s, Modifier.fillMaxWidth().padding(vertical = 4.dp).clip(RoundedCornerShape(12.dp)).background(colors.accentSoft).padding(12.dp, 9.dp), colors.text, style = MaterialTheme.typography.bodyMedium)
            Btn(tr(if (busy) "meet-page-help-thinking" else if (now?.asked == true) "meet-page-help-more" else "meet-page-help-ask"), Modifier.padding(top = 12.dp).fillMaxWidth(), "quill", enabled = !busy, onClick = ::ask)
            Failed(failed)
            Label(tr("meet-page-help-commitments"))
            if (now?.commitments.isNullOrEmpty()) Text(tr("meet-page-help-commitments-none"), color = colors.faint, style = MaterialTheme.typography.bodyMedium)
            else Card {
                now!!.commitments.forEachIndexed { i, k ->
                    if (i > 0) Divide(14.dp)
                    Item(k.title, k.note.ifEmpty { null }) {
                        if (k.made) Chip(tr("mobile-meet-is-task"), "check", true)
                        else {
                            TextBtn(tr("mobile-meet-make-task")) { act { r.helpTask(i.toUInt()) } }
                            IconBtn("x", tr("meet-page-help-drop"), size = 36.dp) { act { r.helpDrop(i.toUInt()) } }
                        }
                    }
                }
            }
            Label(tr("cal-meet-agenda"))
            if (now?.agenda.isNullOrEmpty()) Text(tr("meet-page-help-agenda-none"), color = colors.faint, style = MaterialTheme.typography.bodyMedium)
            else Card {
                now!!.agenda.forEachIndexed { i, p ->
                    if (i > 0) Divide(46.dp)
                    Item(p.text, onClick = { act { r.helpTick(p.id) } }, lead = { Lead(if (p.done) "circle-check" else "circle") })
                }
            }
        }
    }
}

// ------------------------------------------------------------------ those that are wanted

val ANY = MeetingAsk("", false, false, null, null)

/** What is written, and what they have. */
@Composable
internal fun MeetingFilters(phone: Phone, ask: MeetingAsk, onAsk: (MeetingAsk) -> Unit) = Column(Modifier.padding(top = 14.dp)) {
    var keys by remember { mutableStateOf(MeetingKeys(emptyList(), emptyList())) }
    var pick by remember { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(phone.meetings) { withContext(phone.calls) { runCatching { phone.notebook?.meetingsKeys() }.getOrNull() }?.let { keys = it } }
    Field(ask.text, tr("common-search")) { onAsk(ask.copy(text = it)) }
    Row(Modifier.padding(top = 9.dp).horizontalScroll(rememberScrollState()), Arrangement.spacedBy(7.dp)) {
        Chip(tr("meet-hub-open-actions"), on = ask.openActions) { onAsk(ask.copy(openActions = !ask.openActions)) }
        Chip(tr("meet-hub-with-markers"), "flag", ask.marks) { onAsk(ask.copy(marks = !ask.marks)) }
        if (keys.people.isNotEmpty() || ask.person != null) Chip(ask.person ?: tr("meet-hub-person"), "user", ask.person != null) { pick = true }
        if (keys.tags.isNotEmpty() || ask.tag != null) Chip(ask.tag ?: tr("meet-hub-tag"), "tag", ask.tag != null) { pick = false }
    }
    pick?.let { people ->
        val (all, now) = if (people) keys.people to ask.person else keys.tags to ask.tag
        Sheet({ pick = null }) {
            SheetTitle(tr(if (people) "meet-hub-person" else "meet-hub-tag"))
            Box(Modifier.verticalScroll(rememberScrollState())) {
                PickOne(listOf(tr(if (people) "meet-hub-any-person" else "meet-hub-any-tag")) + all, all.indexOf(now) + 1) {
                    val v = all.getOrNull(it - 1)
                    pick = null
                    onAsk(if (people) ask.copy(person = v) else ask.copy(tag = v))
                }
            }
        }
    }
}
