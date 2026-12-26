package app.folio.ui

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.folio.PageState
import app.folio.Phone
import app.folio.core.Stencil
import app.folio.core.tr
import java.time.LocalDate

/** A new page from a template: the notebook's own first, then Folio's. */
@Composable
fun StencilSheet(phone: Phone) {
    var list by remember { mutableStateOf<List<Stencil>>(emptyList()) }
    var turn by remember { mutableIntStateOf(0) }
    LaunchedEffect(turn) { phone.notebook?.let { n -> phone.call(f = { n.templates() }, then = { list = it }) } }
    val day = dayShort(LocalDate.now())
    Sheet({ phone.stencils = false }) {
        SheetTitle(tr("tpl-title"))
        LazyColumn(Modifier.fillMaxWidth().heightIn(max = 520.dp)) {
            for (mine in listOf(true, false)) {
                val part = list.filter { it.mine == mine }
                if (part.isEmpty()) continue
                item("title $mine") { Text(tr(if (mine) "tpl-mine" else "tpl-ours"), Modifier.padding(start = 14.dp, top = 8.dp, bottom = 2.dp).animateItem(), colors.muted, style = MaterialTheme.typography.labelSmall) }
                items(part, { "${it.mine} ${it.id}" }) { t ->
                    androidx.compose.foundation.layout.Box(Modifier.animateItem()) {
                        Item(t.name, t.about, onClick = { phone.fromTemplate(t, day) }, lead = { PageIcon(t.icon, 22.dp); Spacer(Modifier.width(12.dp)) }) {
                            if (t.mine) IconBtn("trash-2", tr("mobile-remove"), size = 40.dp) { phone.notebook?.let { n -> phone.call(f = { n.deleteTemplate(t.id) }, then = { turn++ }) } }
                        }
                    }
                }
            }
        }
    }
}

/** Keep the page as a template, with a name. */
@Composable
fun ColumnScope.KeepStencil(phone: Phone, page: PageState, onClose: () -> Unit) {
    var name by remember { mutableStateOf(page.title.orEmpty()) }
    fun keep() {
        val n = phone.notebook ?: return
        if (name.isBlank()) return
        onClose()
        phone.call(f = { n.saveTemplate(page.id, name.trim()) }, then = { phone.notice = tr("tpl-kept") })
    }
    SheetTitle(tr("tpl-save-title"))
    Field(name, tr("tpl-name"), focus = true, onDone = ::keep) { name = it }
    Btn(tr("common-save"), Modifier.fillMaxWidth().padding(top = 16.dp), enabled = name.isNotBlank()) { keep() }
}
