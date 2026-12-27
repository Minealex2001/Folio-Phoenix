package app.folio.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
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
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import app.folio.PageState
import app.folio.core.PropAct
import app.folio.core.PropRow
import app.folio.core.propKinds
import app.folio.core.propSeen
import app.folio.core.tr
import app.folio.core.trWith

private val KIND_ICONS = mapOf("text" to "align-left", "number" to "hash", "date" to "calendar", "select" to "chevron-down", "status" to "activity", "checkbox" to "square-check", "url" to "link", "multi_select" to "tag")

/** The properties of a page: all of them, or the one being changed. */
@Composable
fun PropsSheet(page: PageState) {
    val asking = page.asking ?: return
    var adding by remember { mutableStateOf(false) }
    fun act(a: PropAct) = page.set { propAct(page.id, a) }
    Sheet({ page.asking = null }) {
        AnimatedContent(asking to adding, label = "props") { (id, add) ->
            val p = page.props.firstOrNull { it.id == id }
            Column(Modifier.fillMaxWidth().heightIn(max = 560.dp).verticalScroll(rememberScrollState())) {
                if (add) {
                    SheetTitle(tr("editor-header-prop-type"))
                    for (k in remember { propKinds() }) Item(k.name, onClick = { adding = false; act(PropAct.Add(k.id)) }, lead = { Lead(KIND_ICONS[k.id] ?: "tag") })
                } else if (p != null) One(p, page.props.first().id == p.id, page.props.last().id == p.id, ::act) { page.asking = "" }
                else {
                    SheetTitle(tr("mobile-page-props"))
                    for (q in page.props) Item(q.name, q.said ?: tr("editor-header-empty"), { page.asking = q.id }, lead = { Lead(KIND_ICONS[q.kind] ?: "tag") })
                    Item(tr("editor-header-add-property"), onClick = { adding = true }, lead = { Lead("plus") })
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun One(p: PropRow, first: Boolean, last: Boolean, act: (PropAct) -> Unit, onBack: () -> Unit) {
    var kinds by remember { mutableStateOf(false) }
    val go = LocalUriHandler.current
    Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        IconBtn("arrow-left", tr("mobile-back"), onClick = onBack)
        Text(p.name, Modifier.weight(1f).padding(horizontal = 6.dp), colors.strong, maxLines = 1, style = MaterialTheme.typography.titleMedium)
        IconBtn("arrow-up", tr("editor-header-move-up"), enabled = !first) { act(PropAct.Step(p.id, true)) }
        IconBtn("arrow-down", tr("editor-header-move-down"), enabled = !last) { act(PropAct.Step(p.id, false)) }
    }
    when (p.kind) {
        "checkbox" -> Switch(p.name, null, p.on) { act(PropAct.Tick(p.id, it)) }
        "date" -> DayChip(p.day) { act(PropAct.Day(p.id, it)) }
        "select", "status", "multi_select" -> {
            var made by remember { mutableStateOf("") }
            val seen = p.options.filter { it.contains(made.trim(), true) }
            val put = { if (made.isNotBlank()) { val o = p.options.firstOrNull { it.equals(made.trim(), true) } ?: made.trim(); if (o !in p.chosen) act(PropAct.Choose(p.id, o)); made = "" } }
            Field(made, tr("editor-header-option-ph"), onDone = put) { made = it }
            FlowRow(Modifier.fillMaxWidth().padding(vertical = 12.dp), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) {
                for (o in seen) Chip(o, if (o in p.chosen) "check" else null, o in p.chosen) { act(PropAct.Choose(p.id, o)) }
                if (made.isNotBlank() && p.options.none { it.equals(made.trim(), true) }) Chip(trWith("editor-header-add-option", "name", made.trim()), "plus", onClick = put)
            }
        }
        else -> {
            Kept(p.text, { act(PropAct.Write(p.id, it)) }) { text, done, change -> Field(text, tr(if (p.kind == "number") "editor-header-type-number-ph" else "editor-header-type-text-ph"), url = p.kind == "url", onDone = done, onChange = change) }
            if (p.kind == "url" && p.text.isNotBlank()) TextBtn(tr("editor-header-open-link")) { runCatching { go.openUri(p.text) } }
        }
    }
    Spacer(Modifier.height(14.dp))
    Kept(p.name, { act(PropAct.Rename(p.id, it)) }) { text, done, change -> Field(text, tr("editor-header-prop-name-ph"), onDone = done, onChange = change) }
    Label(tr("editor-header-visibility"))
    FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) { for (v in remember { propSeen() }) Chip(v.name, on = v.id == p.seen) { act(PropAct.Seen(p.id, v.id)) } }
    Label(tr("editor-header-type"))
    FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) {
        Chip(p.kindName, KIND_ICONS[p.kind], true) { kinds = !kinds }
        if (kinds) for (k in remember { propKinds() }) if (k.id != p.kind) Chip(k.name, KIND_ICONS[k.id]) { kinds = false; act(PropAct.Kind(p.id, k.id)) }
    }
    Item(tr("editor-header-delete-prop"), onClick = { act(PropAct.Delete(p.id)); onBack() }, danger = true, lead = { Lead("trash-2") })
}
