package app.folio.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.Data
import app.folio.core.DataAct
import app.folio.core.DataCell
import app.folio.core.DataProp
import app.folio.core.DataRow
import app.folio.core.Problem
import app.folio.core.tr
import app.folio.core.trOf
import app.folio.said
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.time.LocalDate

private val LOOKS = mapOf("table" to "table", "list" to "list", "board" to "layout-grid", "calendar" to "calendar", "gallery" to "image", "timeline" to "activity")

/** The kinds a property made here can be. */
private val KINDS_OF = listOf("text", "number", "select", "multiSelect", "date", "checkbox", "url", "email", "phone")

/** What a row says besides its title. */
private fun Data.about(r: DataRow) = props.indices.drop(1).filter { props[it].shown }.mapNotNull { i ->
    val c = r.cells[i]
    if (props[i].kind == "checkbox") props[i].name.takeIf { c.on } else c.text.ifBlank { null }
}

@Composable
private fun RowLine(d: Data, r: DataRow, onClick: (() -> Unit)?) = Item(r.title.ifBlank { tr("mobile-untitled") }, d.about(r).joinToString(" · ").ifBlank { null }, onClick) { Glyph("chevron-right", null, size = 15.dp, tint = colors.faint) }

/** A database in a page: its first rows. Touched, all of it. */
@Composable
fun DataCard(phone: Phone, page: PageState, l: Line) {
    val data by produceState<Data?>(null, l.id, page.edited) { value = withContext(phone.calls) { runCatching { phone.notebook?.data(page.id, l.id, null, "") }.getOrNull() } ?: value }
    val d = data ?: return Box(Modifier.height(90.dp))
    val shape = RoundedCornerShape(14.dp)
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable(role = Role.Button) { phone.go(Place.Data(page.id, l.id, page.writable)) }) {
        Row(Modifier.padding(14.dp, 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(LOOKS[d.views.firstOrNull { it.id == d.view }?.kind] ?: "table", null, size = 17.dp, tint = colors.accentText)
            Text(d.views.firstOrNull { it.id == d.view }?.name ?: tr("mobile-kind-database"), Modifier.weight(1f).padding(start = 10.dp), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
            Text(trOf("mobile-data-count", "n" to d.rows.size), color = colors.faint, style = MaterialTheme.typography.bodySmall)
        }
        for (r in d.rows.take(4)) { Divide(14.dp); RowLine(d, r, null) }
    }
}

@Composable
fun DataScreen(phone: Phone, at: Place.Data) {
    val nb = phone.notebook ?: return
    var read by remember { mutableIntStateOf(0) }
    var view by rememberSaveable { mutableStateOf<String?>(null) }
    var find by rememberSaveable { mutableStateOf("") }
    var finding by rememberSaveable { mutableStateOf(false) }
    var data by remember { mutableStateOf<Data?>(null) }
    var row by rememberSaveable { mutableStateOf<String?>(null) }
    var making by remember { mutableStateOf<Pair<String?, String>?>(null) }
    var props by remember { mutableStateOf(false) }
    LaunchedEffect(at, view, find, read, phone.edits) {
        try {
            data = withContext(phone.calls) { nb.data(at.page, at.block, view, find) }
        } catch (e: Problem) {
            phone.notice = e.said
            phone.goBack()
        }
    }
    fun act(what: DataAct) = phone.call(f = { nb.dataAct(at.page, at.block, what) }, then = { read++; phone.look() })
    val d = data
    val writable = at.writable && d?.locked == false
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
            Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                IconBtn("chevron-left", tr("mobile-back")) { phone.goBack() }
                val page = phone.tree.firstOrNull { it.id == at.page }
                Text(page?.title?.ifBlank { null } ?: tr("mobile-kind-database"), Modifier.weight(1f).padding(start = 4.dp), colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                IconBtn("search", tr("mobile-search"), on = finding) { finding = !finding; if (!finding) find = "" }
                if (at.writable) IconBtn("sliders-horizontal", tr("mobile-data-props")) { props = true }
            }
            if (d == null) return@Column
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                for (v in d.views) Chip(v.name, LOOKS[v.kind], v.id == d.view) { view = v.id }
                if (d.locked) Chip(tr("mobile-data-locked"), "lock")
            }
            androidx.compose.animation.AnimatedVisibility(finding) { Box(Modifier.padding(16.dp, 10.dp, 16.dp, 0.dp)) { Field(find, tr("mobile-search"), focus = true) { find = it } } }
            val kind = d.views.firstOrNull { it.id == d.view }?.kind
            Box(Modifier.weight(1f).padding(top = 12.dp)) {
                if (kind == "board" && d.groups.isNotEmpty()) Groups(d, writable, { row = it }) { making = it }
                else if (d.rows.isEmpty()) Text(tr("mobile-data-empty"), Modifier.align(Alignment.Center), colors.faint)
                else if (kind == "table") Rows(d) { row = it }
                else LazyColumn(contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, 110.dp)) { items(d.rows, { it.id }) { r -> Column(Modifier.animateItem()) { RowLine(d, r) { row = r.id }; Divide(14.dp) } } }
            }
        }
        if (writable) Btn(tr("mobile-data-new"), Modifier.align(Alignment.BottomEnd).navigationBarsPadding().padding(16.dp), "plus") { making = null to "" }
    }
    if (d == null) return
    d.rows.firstOrNull { it.id == row }?.let { r -> RowSheet(phone, d, r, writable, { row = null }, ::act) }
    making?.let { (prop, value) ->
        var name by remember { mutableStateOf("") }
        fun make() { if (name.isBlank()) return; making = null; act(DataAct.AddRow(name.trim(), prop, value)) }
        Sheet({ making = null }) {
            Field(name, d.props.first().name, hint = tr("mobile-data-new"), focus = true, onDone = ::make) { name = it }
            Btn(tr("mobile-done"), Modifier.fillMaxWidth().padding(top = 14.dp), enabled = name.isNotBlank(), onClick = ::make)
        }
    }
    if (props) PropsSheet(d, { props = false }, ::act)
}

/** The rows and columns of a table view, that slide to both sides. */
@Composable
private fun Rows(d: Data, onRow: (String) -> Unit) {
    val shown = d.props.indices.filter { it == 0 || d.props[it].shown }
    fun wide(i: Int) = if (i == 0) 190.dp else 140.dp
    Box(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        Column(Modifier.width(shown.map(::wide).fold(0.dp) { a, b -> a + b })) {
            Row { for (i in shown) Text(d.props[i].name, Modifier.width(wide(i)).padding(8.dp, 9.dp), colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall) }
            Divide(0.dp)
            LazyColumn(Modifier.fillMaxHeight(), contentPadding = PaddingValues(bottom = 110.dp)) {
                items(d.rows, { it.id }) { r ->
                    Column(Modifier.animateItem().clickable(role = Role.Button) { onRow(r.id) }) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            for (i in shown) Box(Modifier.width(wide(i)).heightIn(min = 46.dp).padding(horizontal = 8.dp, vertical = 9.dp), Alignment.CenterStart) {
                                val c = r.cells[i]
                                when {
                                    i == 0 -> Text(r.title.ifBlank { tr("mobile-untitled") }, color = colors.strong, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium))
                                    d.props[i].kind == "checkbox" -> if (c.on) Glyph("check", d.props[i].name, size = 17.dp, tint = colors.accent)
                                    d.props[i].kind == "select" && c.text.isNotBlank() -> Chip(c.text)
                                    else -> Text(c.text, color = colors.second, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                                }
                            }
                        }
                        Divide(0.dp)
                    }
                }
            }
        }
    }
}

@Composable
private fun Groups(d: Data, writable: Boolean, onRow: (String) -> Unit, onNew: (Pair<String?, String>) -> Unit) {
    // Its cards say the column they are in already.
    val by = d.props.firstOrNull { p -> p.kind == "select" && d.groups.any { it.key in p.options } }?.id
    Row(Modifier.fillMaxSize().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(10.dp)) {
        for (g in d.groups) Column(Modifier.width(250.dp).clip(RoundedCornerShape(16.dp)).background(colors.sunken).padding(7.dp)) {
            Row(Modifier.fillMaxWidth().padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(g.name, Modifier.weight(1f), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
                Text("${g.rows.size}", Modifier.padding(vertical = 12.dp), colors.faint, style = MaterialTheme.typography.labelMedium)
                if (writable) IconBtn("plus", tr("mobile-data-new"), size = 40.dp) { onNew(by to g.key) }
            }
            LazyColumn(verticalArrangement = Arrangement.spacedBy(7.dp), contentPadding = PaddingValues(bottom = 90.dp)) {
                items(d.rows.filter { it.id in g.rows }, { it.id }) { r ->
                    val shape = RoundedCornerShape(12.dp)
                    Column(Modifier.animateItem().fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable(role = Role.Button) { onRow(r.id) }.padding(12.dp)) {
                        Text(r.title.ifBlank { tr("mobile-untitled") }, color = colors.text, style = MaterialTheme.typography.bodyMedium)
                        val rest = d.about(r).filter { it != g.name }
                        if (rest.isNotEmpty()) Text(rest.joinToString(" · "), Modifier.padding(top = 5.dp), colors.faint, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
    }
}

/** A row with all it has, each thing written as what it is. */
@Composable
private fun RowSheet(phone: Phone, d: Data, r: DataRow, writable: Boolean, onClose: () -> Unit, act: (DataAct) -> Unit) = Sheet(onClose) {
    Column(Modifier.heightIn(max = 620.dp).verticalScroll(rememberScrollState())) {
        d.props.forEachIndexed { i, p ->
            val c = r.cells[i]
            if (i > 0) Box(Modifier.height(14.dp))
            if (!writable || p.computed || p.kind == "files" || p.kind == "relation") Column(Modifier.fillMaxWidth()) {
                Text(p.name, Modifier.padding(start = 2.dp, bottom = 5.dp), colors.muted, style = MaterialTheme.typography.labelSmall)
                Text(if (p.kind == "checkbox") tr(if (c.on) "mobile-yes" else "mobile-no") else c.text.ifBlank { "—" }, color = colors.text, style = MaterialTheme.typography.bodyLarge)
                if (p.computed) Text(tr("mobile-data-computed"), color = colors.faint, style = MaterialTheme.typography.bodySmall)
            } else One(d, r, p, c, act)
        }
        r.page?.let { id -> Btn(tr("mobile-meet-page"), Modifier.fillMaxWidth().padding(top = 18.dp), "file-text", false) { onClose(); phone.go(Place.Page(id)) } }
        if (writable) Item(tr("mobile-data-delete"), onClick = { onClose(); act(DataAct.DropRow(r.id)) }, danger = true, lead = { Glyph("trash-2", null, Modifier.padding(end = 12.dp), 18.dp, colors.danger) })
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun One(d: Data, r: DataRow, p: DataProp, c: DataCell, act: (DataAct) -> Unit) {
    var more by remember { mutableStateOf(false) }
    var day by remember { mutableStateOf(false) }
    @Composable fun name() = Text(p.name, Modifier.padding(start = 2.dp, bottom = 7.dp), colors.muted, style = MaterialTheme.typography.labelSmall)
    when (p.kind) {
        "checkbox" -> Row(verticalAlignment = Alignment.CenterVertically) {
            Text(p.name, Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyLarge)
            Toggle(c.on, p.name) { act(DataAct.Check(r.id, p.id, it)) }
        }
        "select", "multiSelect" -> Column(Modifier.fillMaxWidth()) {
            name()
            val many = p.kind == "multiSelect"
            val on = if (many) c.list else listOf(c.raw)
            fun set(o: String) = act(if (many) DataAct.Many(r.id, p.id, if (o in on) on - o else on + o) else DataAct.Text(r.id, p.id, if (o in on) "" else o))
            FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) {
                for (o in (p.options + on.filter { it.isNotBlank() }).distinct()) Chip(o, on = o in on) { set(o) }
                Chip(tr("mobile-data-option"), "plus", more) { more = !more }
            }
            androidx.compose.animation.AnimatedVisibility(more) {
                var text by remember { mutableStateOf("") }
                Box(Modifier.padding(top = 10.dp)) { Field(text, tr("mobile-data-option"), focus = true, onDone = { if (text.isNotBlank() && text.trim() !in on) set(text.trim()); more = false }) { text = it } }
            }
        }
        "date" -> Column(Modifier.fillMaxWidth()) {
            name()
            val now = runCatching { LocalDate.parse(c.raw.take(10)) }.getOrNull()
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Chip(if (now != null) dayText("$now") else c.text.ifBlank { tr("mobile-pick-day") }, "calendar", now != null) { day = true }
                if (c.raw.isNotBlank()) Chip(tr("mobile-remove-date"), "x") { act(DataAct.Text(r.id, p.id, "")) }
            }
            if (day) DayPicker(now ?: LocalDate.now(), { day = false }) { day = false; act(DataAct.Text(r.id, p.id, "$it")) }
        }
        else -> {
            // Written a moment later, and at once when the sheet goes.
            var text by remember(r.id, p.id) { mutableStateOf(c.raw) }
            var base by remember(r.id, p.id) { mutableStateOf(c.raw) }
            LaunchedEffect(c.raw) { if (text == base) { text = c.raw; base = c.raw } }
            val send by rememberUpdatedState(act)
            fun save() { if (text != base) { base = text; send(DataAct.Text(r.id, p.id, text)) } }
            LaunchedEffect(text) { delay(600); save() }
            DisposableEffect(Unit) { onDispose { save() } }
            Field(text, p.name, email = p.kind == "email", url = p.kind == "url", onDone = ::save) { text = it }
        }
    }
}

/** What the rows have: made, called another way and taken away. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PropsSheet(d: Data, onClose: () -> Unit, act: (DataAct) -> Unit) = Sheet(onClose) {
    var open by remember { mutableStateOf<String?>(null) }
    var kind by remember { mutableStateOf("text") }
    var name by remember { mutableStateOf("") }
    Column(Modifier.heightIn(max = 620.dp).verticalScroll(rememberScrollState())) {
        Text(tr("mobile-data-props"), Modifier.padding(bottom = 10.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Card {
            d.props.forEachIndexed { i, p ->
                if (i > 0) Divide(14.dp)
                Item(p.name, p.says, { open = if (open == p.id) null else p.id }) { Glyph("pencil", null, size = 15.dp, tint = colors.faint) }
                androidx.compose.animation.AnimatedVisibility(open == p.id) {
                    var called by remember { mutableStateOf(p.name) }
                    Column(Modifier.padding(14.dp, 0.dp, 14.dp, 12.dp)) {
                        Field(called, tr("common-rename"), onDone = { if (called.isNotBlank() && called != p.name) act(DataAct.RenameProp(p.id, called.trim())); open = null }) { called = it }
                        // The first is the name of the rows.
                        if (i > 0) Item(tr("mobile-data-prop-delete"), onClick = { open = null; act(DataAct.DropProp(p.id)) }, danger = true)
                    }
                }
            }
        }
        Label(tr("mobile-data-prop-new"))
        FlowRow(Modifier.fillMaxWidth().padding(bottom = 12.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) { for (k in KINDS_OF) Chip(tr("editor-db-type-${k.lowercase()}"), on = kind == k) { kind = k } }
        fun make() { if (name.isBlank()) return; act(DataAct.AddProp(name.trim(), kind)); name = "" }
        Field(name, tr("mobile-name"), onDone = ::make) { name = it }
        Btn(tr("mobile-data-prop-new"), Modifier.fillMaxWidth().padding(top = 12.dp), "plus", enabled = name.isNotBlank(), onClick = ::make)
        Box(Modifier.size(4.dp))
    }
}
