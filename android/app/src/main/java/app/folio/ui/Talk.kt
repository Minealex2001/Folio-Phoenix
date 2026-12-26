package app.folio.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Talks
import app.folio.core.Remark
import app.folio.core.Spoken
import app.folio.core.tr
import kotlinx.coroutines.delay

/** Something was said that this person has not read. */
@Composable
fun Dotted(on: Boolean, content: @Composable () -> Unit) = Box {
    content()
    if (on) Box(Modifier.align(Alignment.TopEnd).offset((-9).dp, 9.dp).size(8.dp).clip(CircleShape).background(colors.accent))
}

/** The comments of the page and the chat, in the panel at the side. */
@Composable
fun TalkPart(phone: Phone, onBlock: (String) -> Unit) {
    val talks = phone.talks
    val t = talks.now ?: return
    DisposableEffect(Unit) { talks.seeing = true; onDispose { talks.seeing = false; talks.rest() } }
    Column(Modifier.fillMaxSize().imePadding()) {
        Row(Modifier.padding(14.dp, 12.dp, 14.dp, 8.dp).clip(RoundedCornerShape(12.dp)).background(colors.sunken).padding(3.dp)) {
            Side(tr("cloud-talk-comments"), !talks.chat, t.newHere > 0u) { talks.show(false) }
            Side(tr("cloud-talk-chat"), talks.chat, t.newChat > 0u) { talks.show(true) }
        }
        Box(Modifier.weight(1f)) { if (talks.chat) Chat(phone, t.chat) else Remarks(phone, t.remarks, onBlock) }
        AnimatedVisibility(talks.gone != null) {
            LaunchedEffect(talks.gone) { delay(8000); talks.forget() }
            Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(tr("cloud-talk-deleted"), Modifier.weight(1f), colors.second, style = MaterialTheme.typography.bodySmall)
                TextBtn(tr("common-undo")) { talks.putBack() }
            }
        }
        if (talks.chat) Row(Modifier.fillMaxWidth().padding(14.dp, 6.dp, 6.dp, 10.dp), verticalAlignment = Alignment.Bottom) {
            Words(talks.saying, tr("cloud-talk-say-hint"), Modifier.weight(1f)) { talks.saying = it }
            IconBtn("arrow-up", tr("cloud-talk-send"), on = talks.saying.isNotBlank(), enabled = talks.saying.isNotBlank()) { talks.say() }
        }
    }
}

@Composable
private fun Side(text: String, on: Boolean, new: Boolean, onClick: () -> Unit) {
    val bg by animateColorAsState(if (on) colors.raised else colors.raised.copy(alpha = 0f), label = "side")
    Row(Modifier.clip(RoundedCornerShape(9.dp)).background(bg).clickable(role = Role.Tab, onClick = onClick).semantics { selected = on }.heightIn(min = 38.dp).padding(horizontal = 14.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        Text(text, color = if (on) colors.strong else colors.second, style = MaterialTheme.typography.labelMedium)
        if (new && !on) Box(Modifier.size(7.dp).clip(CircleShape).background(colors.accent))
    }
}

@Composable
private fun Words(value: String, hint: String, modifier: Modifier = Modifier, focus: Boolean = false, onChange: (String) -> Unit) {
    val r = remember { FocusRequester() }
    if (focus) LaunchedEffect(Unit) { r.requestFocus() }
    val style = MaterialTheme.typography.bodyMedium.copy(color = colors.strong)
    BasicTextField(value, onChange, modifier.fillMaxWidth().focusRequester(r).semantics { contentDescription = hint }, textStyle = style, maxLines = 6, cursorBrush = SolidColor(colors.accent)) { inner ->
        Box(Modifier.heightIn(min = 44.dp).clip(RoundedCornerShape(12.dp)).background(colors.sunken).border(1.dp, colors.lineStrong, RoundedCornerShape(12.dp)).padding(12.dp, 10.dp), Alignment.CenterStart) {
            if (value.isEmpty()) Text(hint, color = colors.faint, style = style.copy(color = colors.faint))
            inner()
        }
    }
}

/** Where a comment is written, or changed. */
@Composable
private fun Writing(talks: Talks, change: Boolean = false) = Column {
    Words(talks.draft, tr("cloud-talk-comment-hint"), focus = true) { talks.draft = it }
    Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.End, Alignment.CenterVertically) {
        TextBtn(tr("common-cancel")) { talks.rest() }
        if (talks.draft.isNotBlank()) TextBtn(tr(if (change) "common-save" else "cloud-talk-comment")) { talks.send() }
    }
}

@Composable
private fun Remarks(phone: Phone, all: List<Remark>, onBlock: (String) -> Unit) {
    val talks = phone.talks
    var past by remember { mutableStateOf(false) }
    val (done, open) = all.partition { it.done }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(14.dp, 4.dp, 14.dp, 20.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        (talks.writing as? Talks.Writing.New)?.let { w -> item("new") { Box(Modifier.animateItem()) { Boxed { if (w.quote.isNotEmpty()) Quote(w.quote); Writing(talks) } } } }
        items(open, { it.first.id }) { Box(Modifier.animateItem()) { Thread(phone, it, onBlock) } }
        if (open.isEmpty() && talks.writing == null) item("none") { Text(tr("cloud-talk-nothing"), Modifier.padding(2.dp, 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
        item("page") {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Chip(tr("cloud-talk-page"), "message-square") { talks.write(Talks.Writing.New("", "")) }
                if (done.isNotEmpty()) TextBtn(if (past) tr("cloud-talk-hide-done") else trOf("cloud-talk-see-done", "count" to done.size)) { past = !past }
            }
        }
        if (past) items(done, { it.first.id }) { Box(Modifier.animateItem().alpha(.7f)) { Thread(phone, it, onBlock) } }
    }
}

@Composable
private fun Boxed(onClick: (() -> Unit)? = null, content: @Composable () -> Unit) {
    val shape = RoundedCornerShape(14.dp)
    Column(Modifier.fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.line, shape).then(if (onClick == null) Modifier else Modifier.clickable(onClick = onClick)).padding(12.dp).animateContentSize()) { content() }
}

@Composable
private fun Quote(text: String) = Row(Modifier.padding(bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
    Box(Modifier.size(2.dp, 20.dp).background(colors.warning))
    Text(text, Modifier.padding(start = 8.dp), colors.muted, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
}

@Composable
private fun Thread(phone: Phone, r: Remark, onBlock: (String) -> Unit) {
    val talks = phone.talks
    Boxed(if (r.block.isEmpty()) null else ({ onBlock(r.block) })) {
        if (r.quote.isNotEmpty()) Quote(r.quote)
        for (m in listOf(r.first) + r.answers) One(phone, m)
        if (talks.writing == Talks.Writing.Answer(r.first.id)) Writing(talks)
        else Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            TextBtn(tr("cloud-talk-answer")) { talks.write(Talks.Writing.Answer(r.first.id)) }
            Spacer(Modifier.weight(1f))
            IconBtn(if (r.done) "undo-2" else "check", tr(if (r.done) "cloud-talk-reopen" else "cloud-talk-resolve")) { talks.settle(r.first.id, !r.done) }
        }
    }
}

private fun head(m: Spoken) = ago(m.atMs).replaceFirstChar(Char::uppercase) + if (m.edited) " · ${tr("cloud-talk-edited")}" else ""

/** A comment or an answer. */
@Composable
private fun One(phone: Phone, m: Spoken) = Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), Arrangement.spacedBy(10.dp)) {
    val name = m.who.ifEmpty { tr("cloud-talk-you") }
    Avatar(name, m.color.toInt(), 26.dp)
    Column(Modifier.weight(1f)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(name, Modifier.weight(1f, false), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelLarge)
            Text(head(m), Modifier.padding(start = 6.dp), colors.faint, maxLines = 1, style = MaterialTheme.typography.labelSmall)
        }
        if (phone.talks.writing == Talks.Writing.Again(m.id)) Writing(phone.talks, true)
        else Text(m.text, Modifier.padding(top = 2.dp), colors.text, style = MaterialTheme.typography.bodyMedium)
    }
    if (m.who.isEmpty()) Mine(phone, m) { phone.talks.write(Talks.Writing.Again(m.id), m.text) }
}

/** What can be done with one's own. */
@Composable
private fun Mine(phone: Phone, m: Spoken, onEdit: () -> Unit) = Box {
    var open by remember { mutableStateOf(false) }
    IconBtn("ellipsis", tr("mobile-more"), size = 36.dp) { open = true }
    DropdownMenu(open, { open = false }, shape = RoundedCornerShape(16.dp), containerColor = colors.raised) {
        Column(Modifier.width(200.dp)) {
            Item(tr("cloud-talk-edit"), onClick = { open = false; onEdit() }, lead = { Lead("pencil") })
            Item(tr("common-delete"), onClick = { open = false; phone.talks.delete(m.id) }, danger = true, lead = { Lead("trash-2") })
        }
    }
}

@Composable
private fun Chat(phone: Phone, all: List<Spoken>) {
    val list = rememberLazyListState()
    var asked by remember { mutableStateOf<Spoken?>(null) }
    LaunchedEffect(all.lastOrNull()?.id) { if (all.isNotEmpty()) list.animateScrollToItem(all.size - 1) }
    if (all.isEmpty()) return Text(tr("cloud-talk-chat-empty"), Modifier.padding(16.dp, 12.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    LazyColumn(Modifier.fillMaxSize(), list, PaddingValues(14.dp, 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(all.size, { all[it].id }) { i ->
            val m = all[i]
            val mine = m.who.isEmpty()
            // Those that follow each other, from the same person, under one name.
            val first = i == 0 || all[i - 1].who != m.who || all[i - 1].color != m.color || m.atMs - all[i - 1].atMs > 300_000
            Row(Modifier.fillMaxWidth().animateItem(), if (mine) Arrangement.End else Arrangement.spacedBy(8.dp)) {
                if (!mine) { if (first) Avatar(m.who, m.color.toInt(), 26.dp) else Spacer(Modifier.width(26.dp)) }
                Column(horizontalAlignment = if (mine) Alignment.End else Alignment.Start) {
                    if (first || m.edited) Text(if (mine) head(m) else "${m.who} · ${head(m)}", Modifier.padding(bottom = 4.dp), colors.faint, style = MaterialTheme.typography.labelSmall)
                    Text(
                        m.text,
                        Modifier.widthIn(max = 226.dp).clip(RoundedCornerShape(14.dp)).background(if (mine) colors.accentSoft else colors.surface)
                            .then(if (mine) Modifier.clickable(onClickLabel = tr("mobile-more")) { asked = m } else Modifier).padding(12.dp, 9.dp),
                        colors.text, style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }
        }
    }
    asked?.let { m ->
        var text by remember(m.id) { mutableStateOf(m.text) }
        Sheet({ asked = null }) {
            Field(text, tr("cloud-talk-edit"), lines = 2) { text = it }
            Row(Modifier.fillMaxWidth().padding(top = 14.dp), Arrangement.spacedBy(10.dp)) {
                Btn(tr("common-delete"), Modifier.weight(1f), "trash-2", primary = false) { asked = null; phone.talks.delete(m.id) }
                Btn(tr("common-save"), Modifier.weight(1f), enabled = text.isNotBlank() && text.trim() != m.text) { asked = null; phone.talks.change(m.id, text) }
            }
        }
    }
}
