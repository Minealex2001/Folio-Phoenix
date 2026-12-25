package app.folio.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.folio.Assistant
import app.folio.Deed
import app.folio.Phone
import app.folio.Seen
import app.folio.Voice
import app.folio.Way
import app.folio.core.tr

/** At the bottom, over whatever there was. Outside of it, it closes. */
@Composable
fun AssistantWindow(a: Assistant) {
    var there by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { there = true }
    val dark by animateFloatAsState(if (there) .45f else 0f, label = "dark")
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = dark))) {
        Box(Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, null, onClickLabel = tr("mobile-close"), onClick = a::close))
        AnimatedVisibility(there, Modifier.align(Alignment.BottomCenter).imePadding().navigationBarsPadding(), enter = if (still()) fadeIn() else slideInVertically { it } + fadeIn()) {
            val shape = RoundedCornerShape(28.dp)
            Column(Modifier.padding(10.dp).widthIn(max = 560.dp).fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.lineStrong, shape).clickable(remember { MutableInteractionSource() }, null) {}.padding(18.dp, 14.dp).animateContentSize()) {
                Top(a)
                val s = a.seen
                if (s != Seen.Typing) Said(a, s == Seen.Listening)
                AnimatedContent(s, transitionSpec = { fadeIn() togetherWith fadeOut() }, label = "seen") { now ->
                    when (now) {
                        Seen.Listening -> Hearing(a)
                        Seen.Typing -> Writing(a)
                        Seen.Thinking -> Spacer(Modifier.height(18.dp))
                        Seen.Answer -> Answering(a)
                        is Seen.Card -> CardOf(a, now)
                    }
                }
            }
        }
    }
}

@Composable
private fun Top(a: Assistant) {
    val busy = a.seen == Seen.Thinking || a.talk.busy
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Mascot(46.dp, thinks = busy || a.seen == Seen.Listening)
        val how = when (a.seen) { Seen.Listening -> "mobile-assist-listening"; Seen.Thinking -> "mobile-assist-moment"; else -> "mobile-quill" }
        Text(a.talk.turns.lastOrNull()?.working?.takeIf { a.seen == Seen.Answer } ?: tr(how), Modifier.weight(1f).padding(horizontal = 11.dp).semantics { liveRegion = LiveRegionMode.Polite }, colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
        IconBtn("x", tr("mobile-close"), size = 42.dp, onClick = a::close)
    }
}

/** The words, large while they are being said. */
@Composable
private fun Said(a: Assistant, large: Boolean) {
    if (a.words.isEmpty()) return
    val t = MaterialTheme.typography
    Text(a.words, Modifier.padding(top = 12.dp, start = 2.dp, end = 2.dp), if (large) colors.strong else colors.second, maxLines = 5, overflow = TextOverflow.Ellipsis, style = if (large) t.titleLarge else t.bodyMedium)
}

@Composable
private fun Hearing(a: Assistant) {
    Row(Modifier.padding(top = 18.dp).fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        IconBtn("type", tr("mobile-assist-write")) { a.type() }
        Loud(a.level, Modifier.weight(1f))
        Round("arrow-up", tr("mobile-quill-send"), onClick = a::enough)
    }
}

/** How loud: the bars of the middle are taller. */
@Composable
fun Loud(now: Float, modifier: Modifier) {
    val level by animateFloatAsState(now, label = "level")
    Row(modifier.height(44.dp), Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
        for (i in -8..8) { val k = 1f - kotlin.math.abs(i) / 9.5f; Box(Modifier.width(4.dp).height((5 + 34 * level * k * (if (i % 2 == 0) 1f else .62f)).dp).clip(CircleShape).background(colors.accent)) }
    }
}

@Composable
fun Round(icon: String, label: String, enabled: Boolean = true, onClick: () -> Unit) =
    Box(Modifier.size(48.dp).clip(CircleShape).background(if (enabled) colors.accent else colors.chip).clickable(enabled, role = Role.Button, onClick = onClick), Alignment.Center) { Glyph(icon, label, size = 21.dp, tint = if (enabled) colors.onAccent else colors.faint) }

@Composable
private fun Writing(a: Assistant) {
    Column(Modifier.padding(top = 12.dp)) {
        a.why?.let { Text(it, Modifier.padding(bottom = 10.dp), colors.second, style = MaterialTheme.typography.bodyMedium) }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { Field(a.words, tr("mobile-assist-hint"), focus = true, onDone = { a.hear(a.words) }) { a.words = it } }
            Spacer(Modifier.width(8.dp))
            if (a.words.isBlank()) Round("mic", tr("mobile-assist-speak"), onClick = a::listen) else Round("arrow-up", tr("mobile-quill-send")) { a.hear(a.words) }
        }
    }
}

@Composable
private fun CardOf(a: Assistant, c: Seen.Card) {
    Column(Modifier.padding(top = 10.dp).semantics { liveRegion = LiveRegionMode.Polite }) {
        c.says?.let { Text(it, Modifier.padding(horizontal = 2.dp), colors.strong, style = MaterialTheme.typography.bodyLarge) }
        if (c.icon != null) Row(Modifier.padding(top = 10.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(colors.raised).heightIn(min = 60.dp).padding(start = 14.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(c.icon, null, size = 20.dp, tint = colors.accent)
            Column(Modifier.weight(1f).padding(horizontal = 13.dp, vertical = 9.dp)) {
                Text(c.title, color = colors.strong, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                c.sub?.let { Text(it, color = colors.muted, style = MaterialTheme.typography.bodySmall) }
            }
            c.undo?.let { TextBtn(it.name, onClick = it.act) }
        }
        Ways(c.ways)
        if (c.deeds.isEmpty()) Foot(a) else Deeds(c.deeds)
    }
}

@Composable
private fun Ways(all: List<Way>) {
    for (w in all) Row(Modifier.padding(top = 8.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(colors.raised).clickable(role = Role.Button, onClick = w.act).heightIn(min = 56.dp).padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph(w.icon, null, size = 19.dp, tint = colors.accent)
        Column(Modifier.weight(1f).padding(horizontal = 13.dp)) {
            Text(w.title, color = colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
            w.sub?.let { Text(it, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall) }
        }
        Glyph("chevron-right", null, size = 16.dp, tint = colors.faint)
    }
}

@Composable
private fun Deeds(all: List<Deed>) = Row(Modifier.padding(top = 16.dp).fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
    all.forEachIndexed { i, d -> Btn(d.name, Modifier.weight(1f), primary = i == all.lastIndex, onClick = d.act) }
}

/** To go on: speak again, or write. */
@Composable
private fun Foot(a: Assistant, folio: Boolean = false) = Row(Modifier.padding(top = 14.dp).fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
    IconBtn("type", tr("mobile-assist-write")) { a.words = ""; a.type() }
    if (folio) TextBtn(tr("mobile-assist-in-folio"), onClick = a::inFolio)
    Spacer(Modifier.weight(1f))
    Round("mic", tr("mobile-assist-speak"), onClick = a::listen)
}

@Composable
private fun Answering(a: Assistant) {
    val t = a.talk.turns.lastOrNull() ?: return Spacer(Modifier.height(18.dp))
    val over = t.working == null && !a.talk.busy
    val aloud = a.app.likes.aloud
    LaunchedEffect(over, a.talk.turns.size) { if (over && aloud && t.text.isNotEmpty() && t.question == a.words) a.say(t.text) }
    Column(Modifier.padding(top = 10.dp)) {
        Column(Modifier.heightIn(max = 380.dp).verticalScroll(rememberScrollState())) {
            for (s in t.steps) s.verdict?.let { Text(it, Modifier.padding(bottom = 4.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
            if (t.text.isNotEmpty()) Answer(t) { link -> t.cites.firstOrNull { "cite:${it.n}" == link }?.page?.let(a::page) ?: link.removePrefix("folio://open/").takeIf { it != link }?.let { a.page(it.substringBefore('#')) } }
            t.card?.let { Permission({ call, w -> a.decide(call, w) }, it) }
            for (c in t.changes) Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) { Glyph("check", null, size = 16.dp, tint = colors.accent); Text(c.summary, Modifier.padding(start = 9.dp), colors.text, style = MaterialTheme.typography.bodyMedium) }
            t.trouble?.let { Text(listOf(it.title, it.body).filter { s -> s.isNotEmpty() }.joinToString("\n"), color = colors.danger, style = MaterialTheme.typography.bodyMedium) }
            if (over) {
                Ways(t.cites.filter { it.page != null }.distinctBy { it.page }.take(3).map { c -> Way("file-text", c.title, null) { a.page(c.page!!) } })
                // It is not in the notes: where it may be.
                if (t.cites.isEmpty() && t.changes.isEmpty()) Ways(remember(t.question) { a.elsewhere() })
                t.went?.let { Row(Modifier.padding(top = 10.dp), verticalAlignment = Alignment.CenterVertically) { Glyph(if (t.left) "cloud" else "smartphone", null, size = 13.dp, tint = colors.faint); Text(it, Modifier.padding(start = 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall) } }
            }
        }
        if (over) Foot(a, a.talk.chat != null) else Spacer(Modifier.height(8.dp))
    }
}

/** Quill as what the button of the phone opens. */
@Composable
fun AssistantSettings(phone: Phone) {
    val c = LocalContext.current
    val likes = phone.likes
    var looked by remember { mutableIntStateOf(0) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { looked++ }
    val on = remember(looked) { Assistant.chosen(c) }
    Screen(tr("mobile-assist"), phone::goBack) {
        Column(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalAlignment = Alignment.CenterHorizontally) { Mascot(96.dp) }
        Card {
            Item(tr("mobile-assist-button"), tr(when (on) { true -> "mobile-assist-chosen"; false -> "mobile-assist-other"; null -> "mobile-assist-look" }), lead = { Lead("smartphone") }) { if (on == true) Glyph("check", null, size = 18.dp, tint = colors.accent) else TextBtn(tr("mobile-assist-pick")) { Assistant.choose(c) } }
        }
        if (on != true) Text(tr("mobile-assist-how"), Modifier.padding(6.dp, 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        Heading(tr("mobile-assist-speaking"))
        Card {
            Item(tr("mobile-assist-at-end")) { Toggle(likes.sendAtEnd, tr("mobile-assist-at-end")) { likes.sendAtEnd(it) } }
            Divide(14.dp)
            Item(tr("mobile-assist-aloud")) { Toggle(likes.aloud, tr("mobile-assist-aloud")) { likes.aloud(it) } }
            Divide(14.dp)
            Item(tr("mobile-assist-when-locked"), tr("mobile-assist-when-locked-sub")) { Toggle(likes.lockedNotes, tr("mobile-assist-when-locked")) { likes.lockedNotes(it) } }
        }
        Heading(tr("mobile-assist-who"))
        Card {
            Item(tr("mobile-assist-voice"), tr(if (remember { Voice.within(c) }) "mobile-assist-voice-here" else "mobile-assist-voice-service"))
            Divide(14.dp)
            Item(tr("mobile-assist-model"), phone.quill.now?.let { listOf(it.model, it.place).filter { s -> s.isNotEmpty() }.distinct().joinToString(" · ") } ?: tr("mobile-quill-none"), phone::goBack)
        }
        Spacer(Modifier.size(30.dp))
    }
}
