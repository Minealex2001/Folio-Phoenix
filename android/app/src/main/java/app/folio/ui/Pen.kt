package app.folio.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.EDITOR
import app.folio.Pen
import app.folio.Phone
import app.folio.core.WriterLook
import app.folio.core.WriterState
import app.folio.core.WriterWhat
import app.folio.core.tr
import app.folio.core.writerLanguages

private val PIECE = Regex("<b n=\"\\d+\">|</b>|<[^>]*$")

/** Quill inside a page: what to ask, and what it proposes. Nothing is written until it is accepted. */
@Composable
fun PenSheet(phone: Phone, pen: Pen) = Sheet({ phone.quill.penAway() }) {
    val q = phone.quill
    val stage = if (pen.waiting != null && pen.by != null) 2 else if (pen.now != null) 1 else 0
    AnimatedContent(stage, label = "pen") { s ->
        when (s) {
            2 -> Consent(phone, q, { q.penAway() }, pen.by) { q.allow(EDITOR) { pen.waiting?.let(q::write) } }
            1 -> pen.now?.let { Proposal(phone, pen, it) }
            else -> PenAsk(phone, pen)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PenAsk(phone: Phone, pen: Pen) {
    val q = phone.quill
    var ask by remember { mutableStateOf("") }
    var into by remember { mutableStateOf(pen.whole) }
    if (pen.waiting != null && pen.by == null) return Column {
        Text(tr("quillset-service-no-provider"), Modifier.padding(bottom = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
        Btn(tr("mobile-quill-settings"), Modifier.fillMaxWidth()) { q.penAway(); phone.go(app.folio.Place.Quill) }
    }
    AnimatedContent(into, label = "pen-into") { languages ->
        if (languages) LazyColumn(Modifier.heightIn(max = 520.dp)) {
            item { Text(tr(if (pen.whole) "quillui-inline-translate-page-to" else "quillui-inline-translate"), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleMedium) }
            items(writerLanguages(), { it.id }) { l -> Item(l.name.replaceFirstChar { it.titlecase() }, onClick = { q.write(if (pen.whole) WriterWhat.TranslatePage(l.id) else WriterWhat.Translate(l.id)) }) }
        } else Column {
            val go = { if (ask.isNotBlank()) q.write(if (pen.blank) WriterWhat.Write(ask.trim()) else WriterWhat.Custom(ask.trim())) }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { Field(ask, tr(if (pen.blank) "mobile-quill-write" else "quillui-inline-ph-selection"), focus = pen.blank, onDone = go) { ask = it } }
                IconBtn("arrow-up", tr("mobile-quill-send"), Modifier.padding(top = 20.dp), on = ask.isNotBlank(), enabled = ask.isNotBlank(), onClick = go)
            }
            if (pen.blank) FlowRow(Modifier.padding(top = 14.dp), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) {
                for (i in pen.ideas) Chip(i, "sparkles") { q.write(WriterWhat.Write(i)) }
            } else {
                Spacer(Modifier.size(8.dp))
                Item(tr("quillui-inline-improve"), onClick = { q.write(WriterWhat.Improve) }, lead = { Lead("sparkles") })
                Item(tr("quillui-inline-shorter"), onClick = { q.write(WriterWhat.Shorter) }, lead = { Lead("scissors") })
                Item(tr("quillui-inline-translate"), onClick = { into = true }, lead = { Lead("languages") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
                Item(tr("quillui-inline-tasks"), onClick = { q.write(WriterWhat.Tasks) }, lead = { Lead("list-checks") })
                Item(tr("quillui-inline-explain"), onClick = { q.write(WriterWhat.Explain) }, lead = { Lead("info") })
                Item(tr("mobile-quill-in-chat"), onClick = {
                    val said = pen.page.lines.filter { it.id in pen.blocks }.joinToString("\n") { l -> if (pen.from < pen.to) l.text.substring(pen.from.coerceAtMost(l.text.length), pen.to.coerceAtMost(l.text.length)) else l.text }
                    q.penAway(); q.show("«${said.trim()}»\n")
                }, lead = { Lead("message-square") })
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Proposal(phone: Phone, pen: Pen, l: WriterLook) {
    val q = phone.quill
    var change by remember { mutableStateOf<String?>(null) }
    Column {
        Row(Modifier.padding(bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph("quill", null, size = 18.dp, tint = colors.accent)
            Text(l.name, Modifier.weight(1f).padding(start = 9.dp), colors.strong, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
            if (l.state == WriterState.WORKING) Beat()
        }
        Column(Modifier.heightIn(max = 400.dp).verticalScroll(rememberScrollState()).animateContentSize()) {
            l.old?.takeIf { it.isNotBlank() }?.let { Text(it.replace("**", ""), Modifier.padding(bottom = 10.dp), colors.faint, maxLines = 8, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(textDecoration = TextDecoration.LineThrough)) }
            if (l.text.isBlank() && l.state == WriterState.WORKING) Text(l.doing, color = colors.muted, style = MaterialTheme.typography.bodyMedium)
            else if (l.text.isNotBlank()) Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.accentSoft).padding(12.dp)) { Marked(l.text.replace(PIECE, ""), emptySet()) { open(phone, it) } }
        }
        Failed(l.why)
        if (l.cut) Text(tr("quillui-inline-cut"), Modifier.padding(top = 8.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
        if (l.by.isNotEmpty()) Row(Modifier.padding(top = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(if (l.local) "smartphone" else "cloud", null, size = 13.dp, tint = colors.faint)
            Text(l.by, Modifier.padding(start = 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        }
        AnimatedVisibility(change != null && l.state == WriterState.DONE) {
            val go = { change?.takeIf { it.isNotBlank() }?.let { q.penAdjust(it.trim()); change = null } }
            Row(Modifier.padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { Field(change.orEmpty(), tr("quillui-inline-ph-adjust"), focus = true, onDone = { go() }) { change = it } }
                IconBtn("arrow-up", tr("mobile-quill-send"), Modifier.padding(top = 20.dp), enabled = !change.isNullOrBlank()) { go() }
            }
        }
        FlowRow(Modifier.padding(top = 14.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
            when (l.state) {
                WriterState.WORKING -> Btn(tr("quillui-inline-stop"), primary = false) { q.penStop() }
                WriterState.DONE -> {
                    Btn(tr(if (pen.whole) "quillui-inline-insert-translations" else if (l.old != null) "quillui-inline-replace" else "quillui-inline-accept")) { q.penAccept(false) }
                    if (l.old != null) Btn(tr("quillui-inline-insert-below"), primary = false) { q.penAccept(true) }
                    if (change == null && !pen.whole) Btn(tr("quillui-inline-adjust"), primary = false) { change = "" }
                    Btn(tr("quillui-inline-retry"), primary = false) { q.penAgain() }
                }
                else -> Btn(tr("quillui-inline-retry")) { q.penAgain() }
            }
        }
    }
}
