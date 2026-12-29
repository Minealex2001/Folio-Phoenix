package app.folio.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Lent
import app.folio.Phone
import app.folio.Place
import app.folio.core.Data
import app.folio.core.DataAct
import app.folio.core.DataCell
import app.folio.core.DataChoice
import app.folio.core.DataFile
import app.folio.core.DataPart
import app.folio.core.DataProp
import app.folio.core.DataRow
import app.folio.core.DataSort
import app.folio.core.DataTakes
import app.folio.core.DataTest
import app.folio.core.DataView
import app.folio.core.Problem
import app.folio.core.dataFunctions
import app.folio.core.dataKinds
import app.folio.core.dataCards
import app.folio.core.dataLooks
import app.folio.core.dataOps
import app.folio.core.dataSteps
import app.folio.core.tr
import app.folio.core.trOf
import app.folio.said
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.LocalDate

internal val FACE = mapOf(
    "text" to "type", "number" to "hash", "select" to "tag", "multiSelect" to "list-checks", "date" to "calendar", "checkbox" to "circle-check", "url" to "globe", "email" to "mail", "phone" to "phone",
    "files" to "paperclip", "relation" to "arrow-up-right", "rollup" to "layers", "formula" to "sigma", "aiGenerated" to "sparkles",
    "person" to "user", "place" to "map-pin", "createdTime" to "clock", "editedTime" to "clock", "createdBy" to "user", "editedBy" to "user", "uniqueId" to "hash",
)

@Composable
internal fun Tall(onClose: () -> Unit, title: String?, content: @Composable ColumnScope.() -> Unit) = Sheet(onClose) {
    Column(Modifier.heightIn(max = 640.dp).verticalScroll(rememberScrollState())) {
        if (title != null) Text(title, Modifier.padding(bottom = 10.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        content()
        Box(Modifier.size(6.dp))
    }
}

@Composable
internal fun Note(text: String) = Text(text, Modifier.padding(2.dp, 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun Flow(content: @Composable () -> Unit) = FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) { content() }

/** One of the properties that serve for something; `none`, if it can go without. */
@Composable
private fun Which(name: String, d: Data, kinds: List<String>?, now: String?, none: String? = null, onPick: (String?) -> Unit) {
    Label(name)
    val fit = d.props.filter { kinds == null || it.kind in kinds }
    if (fit.isEmpty()) Note(tr("editor-db-ui-there-is-no-property-of-that-type"))
    else Flow {
        if (none != null) Chip(none, on = now == null) { onPick(null) }
        for (p in fit) Chip(p.name, FACE[p.kind], now == p.id) { onPick(p.id) }
    }
}

// -- the view

@Composable
internal fun ViewSheet(d: Data, onClose: () -> Unit, act: (DataAct) -> Unit) = Tall(onClose, null) {
    val at = d.views.indexOfFirst { it.id == d.view }
    val v = DataView(d.view, d.name, d.kind)
    val look = d.look
    fun set(part: DataPart, p: String?) = act(DataAct.Look(v.id, part, p))
    key(v.id) { Kept(v.name, { if (it.isNotBlank()) act(DataAct.RenameView(v.id, it.trim())) }) { text, done, change -> Field(text, tr("editor-db-ui-view-name"), onDone = done, onChange = change) } }
    Label(tr("editor-db-ui-view-type"))
    Flow { for (k in dataLooks()) if (d.panel == null || k.id != "dashboard") Chip(k.name, LOOKS[k.id], v.kind == k.id) { if (v.kind != k.id) act(DataAct.KindView(v.id, k.id)) } }
    if (d.panel != null) {
        Label(tr("editor-db-ui-panel-width"))
        val wides = listOf(3, 4, 6, 8, 12)
        Choose(listOf("¼", "⅓", "½", "⅔", "1"), wides.indexOf(d.wide.toInt())) { act(DataAct.Widen(v.id, wides[it].toUInt())) }
    }
    val dates = listOf("date", "createdTime", "editedTime", "formula", "rollup")
    @Composable fun switch(name: String, on: Boolean, set: (Boolean) -> Unit) = Item(name, onClick = { set(!on) }) { Toggle(on, name, set) }
    @Composable fun cards() {
        Label(tr("editor-db-ui-card-size"))
        val sizes = remember { dataCards() }
        Choose(sizes.map { it.name }, sizes.indexOfFirst { it.id == look.card }) { act(DataAct.Card(v.id, sizes[it].id)) }
        Which(tr("editor-db-ui-card-image"), d, listOf("files", "url", "text"), look.image, tr("editor-db-ui-no-image")) { set(DataPart.IMAGE, it) }
        if (look.image != null) switch(tr("editor-db-ui-whole-picture"), look.whole) { act(DataAct.Whole(v.id, it)) }
    }
    when (v.kind) {
        "board" -> { Which(tr("editor-db-ui-group-by"), d, listOf("select"), look.group) { set(DataPart.GROUP, it) }; cards() }
        "map" -> Which(tr("editor-db-ui-map-place"), d, listOf("place", "formula", "rollup"), look.map) { set(DataPart.MAP, it) }
        "calendar" -> Which(tr("editor-db-ui-calendar-date"), d, dates, look.date) { set(DataPart.DATE, it) }
        "gallery" -> {
            cards()
            Which(tr("editor-db-ui-card-title"), d, null, look.title ?: d.props.first().id) { set(DataPart.TITLE, it) }
        }
        "timeline" -> {
            Label(tr("editor-db-ui-scale"))
            val zooms = listOf("day", "week", "month")
            Choose(zooms.map { tr("editor-db-zoom-$it") }, zooms.indexOf(look.zoom)) { act(DataAct.Zoom(v.id, zooms[it])) }
            Which(tr("editor-db-ui-start"), d, dates, look.start) { set(DataPart.START, it) }
            Which(tr("editor-db-ui-end"), d, dates, look.end, tr("editor-db-ui-no-end-date-one-day")) { set(DataPart.END, it) }
            Which(tr("editor-db-ui-group-by"), d, listOf("select", "checkbox", "text"), look.lanes, tr("editor-db-ui-no-grouping")) { set(DataPart.LANES, it) }
        }
    }
    if (v.kind == "table" || v.kind == "list" || v.kind == "gallery") {
        Which(tr("editor-db-ui-group-by"), d, d.props.map { it.kind }.filter { it != "files" }, look.rowsBy, tr("editor-db-ui-no-grouping")) { set(DataPart.ROWS, it) }
        val by = d.props.firstOrNull { it.id == look.rowsBy }?.kind
        if (by == "date") Box(Modifier.padding(top = 10.dp)) { Flow { for (s in remember { dataSteps() }) Chip(s.name, on = look.step == s.id) { act(DataAct.Step(v.id, s.id)) } } }
        if (by == "select" || by == "multiSelect") switch(tr("editor-db-ui-hide-empty"), look.hideEmpty) { act(DataAct.HideEmpty(v.id, it)) }
    }
    if (v.kind == "table" || v.kind == "gallery") switch(tr("editor-db-ui-wrap"), look.wrap) { act(DataAct.Wrap(v.id, it)) }
    if (d.panel == null) Label(tr("editor-db-ui-block-title"))
    if (d.panel == null) Kept(d.title, { act(DataAct.Name(it.trim())) }) { text, done, change -> Field(text, tr("editor-db-ui-block-title"), onDone = done, onChange = change) }
    Box(Modifier.height(14.dp))
    if (at > 0 || d.panel != null) Item(tr("editor-db-ui-move-left"), onClick = { act(DataAct.MoveView(v.id, -1)) }, lead = { Lead("arrow-left") })
    if (at < d.views.lastIndex || d.panel != null) Item(tr("editor-db-ui-move-right"), onClick = { act(DataAct.MoveView(v.id, 1)) }, lead = { Lead("arrow-right") })
    Item(tr("editor-db-ui-duplicate-view"), onClick = { onClose(); act(DataAct.CopyView(v.id)) }, lead = { Lead("copy") })
    Item(tr("mobile-data-lock"), onClick = { onClose(); act(DataAct.LockView(v.id, true)) }, lead = { Lead("lock") })
    if (d.views.size > 1 || d.panel != null) Item(tr("editor-db-ui-delete-view"), onClick = { onClose(); act(DataAct.DropView(v.id)) }, danger = true, lead = { Lead("trash-2") })
}

// -- filter and order

@Composable
internal fun FilterSheet(d: Data, onClose: () -> Unit, act: (DataAct) -> Unit) = Tall(onClose, tr("editor-db-ui-filters-in-this-view")) {
    // Which one has its choices open: its place, and whether they are of the property or of the comparison.
    var open by remember { mutableStateOf<String?>(null) }
    val none = emptyList<UInt>()
    if (d.filter.isEmpty()) Chip(tr("editor-db-ui-add-filter"), "plus") { act(DataAct.AddTest(d.view, none, null)) }
    for (g in d.filter) Column(Modifier.padding(start = 14.dp * g.path.size, bottom = 14.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(tr(if (g.path.isEmpty()) "editor-db-ui-show-rows-that-match" else "editor-db-ui-group-matches"), Modifier.weight(1f), colors.muted, style = MaterialTheme.typography.bodySmall)
            if (g.path.isNotEmpty()) IconBtn("x", tr("mobile-remove"), size = 40.dp) { open = null; act(DataAct.DropTests(d.view, g.path)) }
        }
        if (g.path.isNotEmpty() || g.tests.size > 1 || d.filter.size > 1) Choose(listOf(tr("editor-db-ui-all-and"), tr("editor-db-ui-any-or")), if (g.any) 1 else 0, Modifier.padding(vertical = 8.dp)) { act(DataAct.Any(d.view, g.path, it == 1)) }
        Card(Modifier.padding(top = 4.dp)) {
            g.tests.forEachIndexed { i, t ->
                if (i > 0) Divide(12.dp)
                val at = "${g.path}/$i"
                Test(d, t, open?.takeIf { it.startsWith("$at:") }?.last(), { open = if (it == null || open == "$at:$it") null else "$at:$it" }, { open = null; act(DataAct.DropTest(d.view, g.path, i.toUInt())) }) { act(DataAct.Test(d.view, g.path, i.toUInt(), it)) }
                val eaches = listOf("any", "every", "none")
                t.each?.let { e -> Choose(eaches.map { tr("editor-db-ui-each-$it") }, eaches.indexOf(e), Modifier.padding(12.dp, 0.dp, 12.dp, 12.dp)) { act(DataAct.TestEach(d.view, g.path, i.toUInt(), eaches[it])) } }
            }
        }
        Row(Modifier.padding(top = 8.dp), Arrangement.spacedBy(6.dp)) {
            Chip(tr("editor-db-ui-add-filter"), "plus") { act(DataAct.AddTest(d.view, g.path, null)) }
            if (g.path.size < 2) Chip(tr("editor-db-ui-add-group"), "layers") { act(DataAct.AddTests(d.view, g.path)) }
        }
    }
    if (d.filter.isNotEmpty()) Item(tr("editor-db-ui-remove-all-filters"), onClick = { act(DataAct.DropTests(d.view, none)) }, danger = true, lead = { Lead("trash-2") })
}

/** `open`: `p`, the properties; `o`, the comparisons. */
@Composable
private fun Test(d: Data, t: DataTest, open: Char?, onOpen: (Char?) -> Unit, onDrop: () -> Unit, set: (DataTest) -> Unit) = Column(Modifier.padding(12.dp, 8.dp, 4.dp, 10.dp)) {
    val p = d.props.firstOrNull { it.id == t.prop }
    val ops = remember(p?.kind) { dataOps(p?.kind ?: "text") }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
            Chip(p?.name ?: tr("editor-db-ui-deleted-property"), FACE[p?.kind], open == 'p') { onOpen('p') }
            Chip(ops.firstOrNull { it.id == t.op }?.name ?: t.op, on = open == 'o') { onOpen('o') }
        }
        IconBtn("x", tr("mobile-remove"), size = 40.dp, onClick = onDrop)
    }
    AnimatedVisibility(open != null) {
        Box(Modifier.padding(0.dp, 8.dp, 8.dp, 4.dp)) {
            Flow {
                if (open == 'p') for (q in d.props) Chip(q.name, FACE[q.kind], q.id == t.prop) { onOpen(null); if (q.id != t.prop) set(t.copy(prop = q.id)) }
                if (open == 'o') for (o in ops) Chip(o.name, on = o.id == t.op) { onOpen(null); if (o.id != t.op) set(t.copy(op = o.id)) }
            }
        }
    }
    if (t.takes) Box(Modifier.padding(0.dp, 8.dp, 8.dp, 0.dp)) {
        val all = t.values
        when {
            all != null -> {
                val many = t.op == "inList" || t.op == "notInList"
                // A date that is a day: chosen in the calendar.
                val day = dateOf(t.value)
                val exact = p?.date == true && all.none { it.id == t.value && it.id.isNotEmpty() }
                var picking by remember { mutableStateOf(false) }
                if (all.isEmpty()) Note(tr(if (p?.kind == "relation") "editor-db-ui-there-are-no-other-rows-to-link" else "editor-db-ui-this-property-has-no-options"))
                Flow {
                    for (o in all) {
                        val on = if (many) o.id in t.list else if (o.id.isEmpty()) exact && day != null else o.id == t.value
                        Chip(if (on && o.id.isEmpty()) dayText("$day") else o.name, if (o.id.isEmpty()) "calendar" else null, on) { if (o.id.isEmpty()) picking = true else set(if (many) t.copy(list = if (on) t.list - o.id else t.list + o.id) else t.copy(value = o.id)) }
                    }
                }
                if (picking) DayPicker(day ?: LocalDate.now(), { picking = false }) { picking = false; set(t.copy(value = "$it")) }
            }
            p?.kind == "checkbox" -> Choose(listOf(tr("editor-db-ui-checked"), tr("editor-db-ui-unchecked")), if (t.on) 0 else 1) { set(t.copy(on = it == 0)) }
            else -> key(t.prop, t.op) { Kept(t.value, { set(t.copy(value = it)) }) { text, done, change -> Field(text, tr("editor-db-ui-value"), onDone = done, onChange = change) } }
        }
    }
}

@Composable
internal fun SortSheet(d: Data, onClose: () -> Unit, act: (DataAct) -> Unit) = Tall(onClose, tr("editor-db-ui-sort")) {
    var open by remember { mutableStateOf<Int?>(null) }
    fun set(l: List<DataSort>) = act(DataAct.Sort(d.view, l))
    val rest = d.props.filter { p -> d.sorts.none { it.prop == p.id } }
    if (d.sorts.isEmpty()) Note(tr("editor-db-ui-no-sorting-rows-stay-in-the-order-th"))
    else Card {
        d.sorts.forEachIndexed { i, s ->
            if (i > 0) Divide(12.dp)
            Column(Modifier.padding(12.dp, 6.dp, 4.dp, 6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Row(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                        Chip(d.props.firstOrNull { it.id == s.prop }?.name ?: tr("editor-db-ui-deleted-property"), on = open == i) { open = if (open == i) null else i }
                        Chip(tr(if (s.down) "editor-db-ui-descending" else "editor-db-ui-ascending"), if (s.down) "arrow-down" else "arrow-up") { set(d.sorts.mapIndexed { k, o -> if (k == i) o.copy(down = !o.down) else o }) }
                    }
                    if (i > 0) IconBtn("chevron-up", tr("mobile-block-up"), size = 40.dp) { open = null; set(d.sorts.toMutableList().apply { add(i - 1, removeAt(i)) }) }
                    IconBtn("x", tr("mobile-remove"), size = 40.dp) { open = null; set(d.sorts - s) }
                }
                AnimatedVisibility(open == i) { Box(Modifier.padding(0.dp, 6.dp, 8.dp, 6.dp)) { Flow { for (p in rest) Chip(p.name, FACE[p.kind]) { open = null; set(d.sorts.mapIndexed { k, o -> if (k == i) DataSort(p.id, o.down) else o }) } } } }
            }
        }
    }
    if (rest.isNotEmpty()) Box(Modifier.padding(top = 10.dp)) { Chip(tr("editor-db-ui-add-sort"), "plus") { set(d.sorts + DataSort(rest.first().id, false)) } }
}

// -- the properties

/** What the rows have; one of them, touched, with all that can be said of it. */
@Composable
internal fun PropsSheet(phone: Phone, at: Place.Data, d: Data, on: String?, onProp: (String?) -> Unit, onClose: () -> Unit, onFilter: () -> Unit, act: (DataAct) -> Unit) = Sheet(onClose) {
    AnimatedContent(on, label = "prop") { id ->
        val p = d.props.firstOrNull { it.id == id }
        Column(Modifier.heightIn(max = 640.dp).verticalScroll(rememberScrollState())) {
            if (p != null) OneProp(phone, at, d, p, { onProp(null) }, onFilter, act) else AllProps(d, onProp, act)
            Box(Modifier.size(6.dp))
        }
    }
}

@Composable
private fun ColumnScope.AllProps(d: Data, onProp: (String) -> Unit, act: (DataAct) -> Unit) {
    var making by remember { mutableStateOf(false) }
    var kind by remember { mutableStateOf("text") }
    var name by remember { mutableStateOf("") }
    Text(tr("mobile-data-props"), Modifier.padding(bottom = 10.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
    Card {
        d.props.forEachIndexed { i, p ->
            if (i > 0) Divide(50.dp)
            Item(p.name, p.says, { onProp(p.id) }, lead = { Glyph(FACE[p.kind] ?: "type", null, Modifier.padding(end = 14.dp), 18.dp, colors.second) }) {
                if (i > 0) IconBtn(if (p.shown) "eye" else "eye-off", p.name + ", " + tr(if (p.shown) "editor-db-ui-hide-in-this-view" else "mobile-data-show"), size = 40.dp) { act(DataAct.Show(d.view, p.id, !p.shown)) }
                Glyph("chevron-right", null, size = 15.dp, tint = colors.faint)
            }
        }
    }
    Box(Modifier.padding(vertical = 12.dp)) { Chip(tr("mobile-data-prop-new"), "plus", making) { making = !making } }
    AnimatedVisibility(making) {
        Column {
            val kinds = remember { dataKinds() }
            Kinds(kinds, kind) { kind = it }
            // Without a name, that of its kind.
            fun make() { act(DataAct.AddProp(name.trim().ifEmpty { kinds.first { it.id == kind }.name }, kind)); name = ""; making = false }
            Box(Modifier.padding(top = 12.dp)) { Field(name, tr("mobile-name"), onDone = ::make) { name = it } }
            Btn(tr("mobile-data-prop-new"), Modifier.fillMaxWidth().padding(top = 12.dp), "plus", onClick = ::make)
        }
    }
}

@Composable
private fun Kinds(all: List<DataChoice>, now: String, onPick: (String) -> Unit) = Flow { for (k in all) Chip(k.name, FACE[k.id], k.id == now) { onPick(k.id) } }

@Composable
private fun ColumnScope.OneProp(phone: Phone, at: Place.Data, d: Data, p: DataProp, onBack: () -> Unit, onFilter: () -> Unit, act: (DataAct) -> Unit) {
    var kinds by remember { mutableStateOf(false) }
    val i = d.props.indexOf(p)
    Row(verticalAlignment = Alignment.Bottom) {
        IconBtn("chevron-left", tr("mobile-back"), onClick = onBack)
        Box(Modifier.weight(1f)) { Kept(p.name, { if (it.isNotBlank()) act(DataAct.RenameProp(p.id, it.trim())) }) { text, done, change -> Field(text, tr("mobile-name"), onDone = done, onChange = change) } }
    }
    Label(tr("editor-db-ui-type"))
    Row { Chip(p.says, FACE[p.kind], true) { kinds = !kinds } }
    AnimatedVisibility(kinds) { Box(Modifier.padding(top = 10.dp)) { Kinds(remember { dataKinds() }, p.kind) { kinds = false; if (it != p.kind) act(DataAct.KindProp(p.id, it)) } } }
    when (p.kind) {
        "select", "multiSelect" -> Options(p, act)
        "formula" -> FormulaOf(phone, at, d, p, act)
        "rollup" -> {
            val does = p.does ?: "count"
            Which(tr("editor-db-ui-relation"), d, listOf("relation"), p.follows) { act(DataAct.Sums(p.id, it, p.takes, does)) }
            // Those of the table it follows.
            val of by produceState(emptyList<DataTakes>(), p.follows, phone.edits) { value = p.follows?.let { f -> withContext(phone.calls) { runCatching { phone.notebook?.dataTakes(at.page, at.block, f) }.getOrNull() } } ?: emptyList() }
            if (of.isNotEmpty()) {
                Label(tr("editor-db-ui-property-to-summarize"))
                Flow { for (q in of) Chip(q.name, FACE[q.kind], q.id == p.takes) { act(DataAct.Sums(p.id, p.follows, q.id, if (q.does.any { it.id == does }) does else "count")) } }
                Label(tr("editor-db-ui-calculation"))
                Flow { for (o in (of.firstOrNull { it.id == p.takes } ?: of.first()).does) Chip(o.name, on = o.id == does) { act(DataAct.Sums(p.id, p.follows, p.takes, o.id)) } }
            }
        }
    }
    when (p.kind) {
        "uniqueId" -> { Box(Modifier.height(14.dp)); Kept(p.unit.orEmpty(), { act(DataAct.Unit(p.id, it)) }) { text, done, change -> Field(text, tr("editor-db-ui-id-before"), hint = "TAR", onDone = done, onChange = change) } }
        "number", "formula", "rollup" -> {
            Box(Modifier.height(14.dp))
            Kept(p.unit.orEmpty(), { act(DataAct.Unit(p.id, it)) }) { text, done, change -> Field(text, tr("editor-db-ui-unit"), hint = tr("editor-db-ui-unit-hint"), onDone = done, onChange = change) }
        }
        "relation" -> {
            val nb = phone.notebook
            val all by produceState(emptyList<DataChoice>(), phone.edits) { value = withContext(phone.calls) { runCatching { nb?.dataTables(at.page, at.block) }.getOrNull() } ?: emptyList() }
            val now = p.target ?: all.firstOrNull()?.id
            Label(tr("editor-db-ui-relates-to"))
            Flow { for (t in all) Chip(t.name, "table", t.id == now) { if (t.id != now) phone.call(f = { nb?.dataRelate(at.page, at.block, p.id, t.id) }, then = { phone.look() }) } }
            val name = tr(if (now == all.firstOrNull()?.id) "editor-db-ui-relation-both-here" else "editor-db-ui-relation-both")
            fun both(on: Boolean) = phone.call(f = { nb?.dataBoth(at.page, at.block, p.id, on) }, then = { phone.look() })
            Item(name, onClick = { both(!p.both) }) { Toggle(p.both, name) { both(it) } }
        }
        "aiGenerated" -> Note(tr("editor-db-ui-its-shown-and-edited-as-text-generat"))
    }
    Box(Modifier.height(14.dp))
    Item(tr("editor-db-ui-sort-ascending"), onClick = { act(DataAct.Sort(d.view, listOf(DataSort(p.id, false)))) }, lead = { Lead("arrow-up") })
    Item(tr("editor-db-ui-sort-descending"), onClick = { act(DataAct.Sort(d.view, listOf(DataSort(p.id, true)))) }, lead = { Lead("arrow-down") })
    Item(tr("editor-db-ui-filter-by-this-property"), onClick = { act(DataAct.AddTest(d.view, emptyList(), p.id)); onFilter() }, lead = { Lead("filter") })
    if (i > 0) Item(tr(if (p.shown) "editor-db-ui-hide-in-this-view" else "mobile-data-show"), onClick = { act(DataAct.Show(d.view, p.id, !p.shown)) }, lead = { Lead(if (p.shown) "eye-off" else "eye") })
    if (i > 0) Item(tr("editor-db-ui-move-left"), onClick = { act(DataAct.MoveProp(p.id, -1)) }, lead = { Lead("arrow-left") })
    if (i < d.props.lastIndex) Item(tr("editor-db-ui-move-right"), onClick = { act(DataAct.MoveProp(p.id, 1)) }, lead = { Lead("arrow-right") })
    if (d.props.size > 1) Item(tr("mobile-data-prop-delete"), onClick = { onBack(); act(DataAct.DropProp(p.id)) }, danger = true, lead = { Lead("trash-2") })
}

@Composable
private fun Options(p: DataProp, act: (DataAct) -> Unit) {
    var open by remember { mutableStateOf<String?>(null) }
    var name by remember { mutableStateOf("") }
    Label(tr("editor-db-ui-options"))
    if (p.options.isEmpty()) Note(tr("editor-db-ui-there-are-no-options-yet"))
    else Card {
        p.options.forEachIndexed { i, o ->
            if (i > 0) Divide(14.dp)
            Row(Modifier.fillMaxWidth().clickable(role = Role.Button) { open = if (open == o) null else o }.padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(o, Modifier.weight(1f), colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge)
                IconBtn("chevron-up", "$o, " + tr("mobile-block-up"), size = 40.dp, enabled = i > 0) { act(DataAct.MoveOption(p.id, o, -1)) }
                IconBtn("chevron-down", "$o, " + tr("mobile-block-down"), size = 40.dp, enabled = i < p.options.lastIndex) { act(DataAct.MoveOption(p.id, o, 1)) }
                IconBtn("x", trOf("mobile-data-unlink", "name" to o), size = 40.dp) { act(DataAct.DropOption(p.id, o)) }
            }
            AnimatedVisibility(open == o) {
                var called by remember { mutableStateOf(o) }
                fun done() { open = null; if (called.isNotBlank() && called.trim() != o) act(DataAct.RenameOption(p.id, o, called.trim())) }
                Row(Modifier.padding(14.dp, 0.dp, 8.dp, 10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) { Field(called, tr("editor-db-ui-option"), focus = true, onDone = ::done) { called = it } }
                    IconBtn("check", tr("mobile-done"), onClick = ::done)
                }
            }
        }
    }
    fun add() { if (name.isBlank()) return; act(DataAct.AddOption(p.id, name.trim())); name = "" }
    Row(Modifier.padding(top = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) { Field(name, tr("mobile-data-option"), last = false, onDone = ::add) { name = it } }
        IconBtn("plus", tr("mobile-add"), enabled = name.isNotBlank(), onClick = ::add)
    }
}

@Composable
private fun FormulaOf(phone: Phone, at: Place.Data, d: Data, p: DataProp, act: (DataAct) -> Unit) {
    val nb = phone.notebook ?: return
    Label(tr("editor-db-type-formula"))
    Kept(p.formula.orEmpty(), { act(DataAct.Formula(p.id, it)) }) { text, done, change ->
        // What it gives in the first row, a moment after writing.
        val says by produceState("", text) { delay(250); value = withContext(phone.calls) { runCatching { nb.dataTry(at.page, at.block, text) }.getOrDefault("") } }
        Column {
            Field(text, tr("editor-db-ui-formula-example"), onDone = done, onChange = change)
            if (text.isNotBlank()) Note(says)
            Label(tr("editor-db-ui-properties"))
            Flow { for (q in d.props) if (q.id != p.id) Chip(q.name) { change(text + q.name) } }
            Label(tr("editor-db-ui-functions"))
            Flow { for (f in remember { dataFunctions() }) Chip(f.name) { change(text + f.id) } }
        }
    }
}

// -- cells

@Composable
internal fun CellName(p: DataProp) = Text(p.name, Modifier.padding(start = 2.dp, bottom = 7.dp), colors.muted, style = MaterialTheme.typography.labelSmall)

/** The rows it is linked to. */
@Composable
internal fun RelationCell(phone: Phone, at: Place.Data, d: Data, r: DataRow, p: DataProp, c: DataCell, onNew: () -> Unit = { phone.look() }, act: (DataAct) -> Unit) {
    var more by remember { mutableStateOf(false) }
    var find by remember { mutableStateOf("") }
    val all by produceState<List<DataChoice>>(emptyList(), r.id, phone.edits) { phone.notebook?.let { nb -> value = withContext(phone.calls) { runCatching { nb.dataRelated(at.page, at.block, p.id) }.getOrDefault(emptyList()) } } }
    @Composable fun DataChoice.says() = name.ifBlank { tr("mobile-untitled") }
    fun set(id: String) = act(DataAct.Many(r.id, p.id, if (id in c.list) c.list - id else c.list + id))
    Column(Modifier.fillMaxWidth()) {
        CellName(p)
        Flow {
            for (id in c.list) (all.firstOrNull { it.id == id })?.let { o -> Chip(o.says(), "x", true) { set(id) } }
            Chip(tr("mobile-add"), "plus", more) { more = !more }
        }
        AnimatedVisibility(more) {
            Column(Modifier.padding(top = 10.dp)) {
                val rest = all.filter { it.id != r.id && it.id !in c.list && it.name.contains(find.trim(), true) }
                Seek(find, tr("editor-db-ui-search-rows")) { find = it }
                if (rest.isEmpty() && find.isBlank()) Note(tr("editor-db-ui-there-are-no-other-rows-to-link"))
                for (o in rest.take(8)) Item(o.says(), onClick = { set(o.id) }) { Glyph("plus", null, size = 16.dp, tint = colors.faint) }
                // One that is not there yet, made and linked. (A form has no row to link it to.)
                if (find.isNotBlank() && r.id.isNotEmpty() && all.none { it.name.equals(find.trim(), true) }) Item(trOf("editor-db-ui-create-option", "name" to find.trim()), onClick = { val t = find.trim(); find = ""; phone.call(f = { phone.notebook?.dataRelatedNew(at.page, at.block, p.id, r.id, t) }, then = { onNew() }) }, lead = { Lead("plus") })
            }
        }
    }
}

@Composable
internal fun FilesCell(phone: Phone, at: Place.Data, r: DataRow, p: DataProp, c: DataCell, writable: Boolean, onFile: () -> Unit, act: (DataAct) -> Unit) {
    val x = LocalContext.current
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    val lost = tr("mobile-file-lost")
    val none = tr("mobile-file-no-app")
    val coming = tr("mobile-picture-coming")
    val nb = phone.notebook ?: return
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { l ->
        if (l.isNotEmpty()) scope.launch {
            busy = true
            for (u in l) {
                val f = withContext(Dispatchers.IO) { Lent.take(x, u) }
                if (f == null) { phone.notice = lost; continue }
                try { withContext(phone.calls) { nb.dataFile(at.page, at.block, r.id, p.id, f.path) }; onFile() } catch (e: Problem) { phone.notice = e.said } finally { withContext(Dispatchers.IO) { f.delete() } }
            }
            busy = false
        }
    }
    fun show(f: DataFile) {
        val h = f.hash ?: return f.way?.let { open(phone, it) } ?: Unit
        phone.call(f = { if (nb.file(h)?.here == true) Lent.out(x, f.name).also { nb.fileOut(h, it.path) } else null }, then = { to -> if (to == null) phone.notice = coming else if (!Lent.show(x, to, false)) phone.notice = none })
    }
    Column(Modifier.fillMaxWidth()) {
        CellName(p)
        if (c.files.isNotEmpty()) Card {
            c.files.forEachIndexed { i, f ->
                if (i > 0) Divide(50.dp)
                Item(f.name, onClick = { show(f) }, lead = { Glyph(if (f.image) "image" else if (f.hash == null) "globe" else "paperclip", null, Modifier.padding(end = 14.dp), 18.dp, colors.accentText) }) {
                    if (writable) IconBtn("x", trOf("mobile-data-unlink", "name" to f.name), size = 40.dp) { act(DataAct.Many(r.id, p.id, c.list.filterIndexed { k, _ -> k != i })) }
                }
            }
        } else if (!writable) Text("—", color = colors.text)
        if (writable) Box(Modifier.padding(top = if (c.files.isEmpty()) 0.dp else 8.dp)) { Chip(tr(if (busy) "cal-connect-adding" else "editor-db-ui-choose-a-file"), "plus") { if (!busy) pick.launch(arrayOf("*/*")) } }
    }
}
