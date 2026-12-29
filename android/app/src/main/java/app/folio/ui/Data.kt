package app.folio.ui

import android.view.HapticFeedbackConstants
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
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
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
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
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.ChartHit
import app.folio.core.Data
import app.folio.core.DataAct
import app.folio.core.DataCell
import app.folio.core.DataGroup
import app.folio.core.DataProp
import app.folio.core.DataRow
import app.folio.core.DataTiles
import app.folio.core.DataTotal
import app.folio.core.Problem
import app.folio.core.dataLooks
import app.folio.core.dataTotals
import app.folio.core.tr
import app.folio.core.trOf
import app.folio.said
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

internal val LOOKS = mapOf("table" to "table", "list" to "list", "board" to "layout-grid", "calendar" to "calendar", "gallery" to "image", "timeline" to "activity", "chart" to "chart-pie", "dashboard" to "layout-dashboard", "form" to "list-checks", "map" to "map-pin")

/** What a row says besides its title. */
internal fun Data.about(r: DataRow) = props.indices.drop(1).filter { props[it].shown }.mapNotNull { i ->
    val c = r.cells[i]
    if (props[i].kind == "checkbox") props[i].name.takeIf { c.on } else c.text.ifBlank { null }
}

@Composable
internal fun RowLine(d: Data, r: DataRow, onClick: (() -> Unit)?) = Item(r.title.ifBlank { tr("mobile-untitled") }, d.about(r).joinToString(" · ").ifBlank { null }, onClick) { Glyph("chevron-right", null, size = 15.dp, tint = colors.faint) }

/** A database in a page: its first rows. Touched, all of it. */
@Composable
fun DataCard(phone: Phone, page: PageState, l: Line) {
    val data by produceState<Data?>(null, l.id, page.edited) { value = withContext(phone.calls) { runCatching { phone.notebook?.data(page.id, l.id, null, "") }.getOrNull() } ?: value }
    val d = data ?: return Box(Modifier.height(90.dp))
    val shape = RoundedCornerShape(14.dp)
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable(role = Role.Button) { phone.go(Place.Data(page.id, l.id, page.writable)) }) {
        Row(Modifier.padding(14.dp, 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(LOOKS[d.kind] ?: "table", null, size = 17.dp, tint = colors.accentText)
            Text(d.title.ifBlank { d.name.ifBlank { tr("mobile-kind-database") } }, Modifier.weight(1f).padding(start = 10.dp), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
            Text(trOf("mobile-data-count", "n" to d.rows.size), color = colors.faint, style = MaterialTheme.typography.bodySmall)
        }
        if (d.kind == "chart") ChartOf(phone, page.id, l.id, d.view, "", page.edited, Modifier.padding(14.dp, 0.dp, 14.dp, 14.dp))
        else if (d.kind == "dashboard") Box(Modifier.padding(14.dp, 0.dp, 14.dp, 14.dp)) { Tiles(phone, page.id, l.id, d, "", page.edited, d.tiles.take(1), d.narrow.take(2)) }
        else if (d.kind == "map") Box(Modifier.height(190.dp)) { MapOf(d) { phone.go(Place.Data(page.id, l.id, page.writable)) } }
        else if (d.kind != "form") for (r in d.rows.take(4)) { Divide(14.dp); RowLine(d, r, null) }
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
    var sheet by rememberSaveable { mutableStateOf<String?>(null) }
    var prop by rememberSaveable { mutableStateOf<String?>(null) }
    var touched by remember { mutableStateOf<ChartHit?>(null) }
    var done by remember { mutableIntStateOf(0) }
    // A view of a panel was opened from it, and goes back to it.
    val up = data?.panel?.takeIf { view != null }
    androidx.activity.compose.BackHandler(up != null) { view = up }
    LaunchedEffect(at, view, find, read, phone.edits) {
        try {
            data = withContext(phone.calls) { nb.data(at.page, at.block, view, find) }
        } catch (e: Problem) {
            phone.notice = e.said
            phone.goBack()
        }
    }
    fun act(what: DataAct) = phone.call(f = { nb.dataAct(at.page, at.block, what) }, then = {
        // A view that is new, or gone: the one Folio is left in.
        if (what is DataAct.AddView || what is DataAct.CopyView || what is DataAct.DropView) view = data?.panel
        done++
        read++
        phone.look()
    })
    val d = data
    val writable = at.writable && d?.locked == false
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
            Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                IconBtn("chevron-left", tr("mobile-back")) { phone.goBack() }
                val page = phone.tree.firstOrNull { it.id == at.page }
                Text(d?.title?.ifBlank { null } ?: page?.title?.ifBlank { null } ?: tr("mobile-kind-database"), Modifier.weight(1f).padding(start = 4.dp), colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                IconBtn("search", tr("mobile-search"), on = finding) { finding = !finding; if (!finding) find = "" }
                if (done > 0) IconBtn("undo-2", tr("mobile-undo")) { phone.call(f = { nb.undo(at.page) }, then = { done--; read++; phone.look() }) }
            }
            if (d == null) return@Column
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                for (v in d.views) Chip(v.name, LOOKS[v.kind], v.id == d.view || v.id == d.panel) { view = v.id }
                if (d.panel != null) Chip(d.name, LOOKS[d.kind], true) {}
                if (d.locked && !at.writable) Chip(tr("mobile-data-locked"), "lock")
                if (at.writable) IconBtn("plus", tr("editor-db-ui-new-view"), size = 34.dp) { sheet = "new" }
            }
            if (at.writable) Row(Modifier.horizontalScroll(rememberScrollState()).padding(16.dp, 8.dp, 16.dp, 0.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                if (d.locked) Chip(tr("mobile-data-locked"), "lock", true) { act(DataAct.LockView(d.view, false)) }
                else {
                    val (n, by, hidden) = Triple(d.filter.sumOf { it.tests.size }, d.sorts.size, d.props.count { !it.shown })
                    val whole = d.kind == "dashboard"
                    if (whole) Chip(tr("editor-db-ui-panel-add"), "plus") { sheet = "tile" }
                    else { Chip(if (n > 0) trOf("editor-db-ui-filter-n", "n" to n) else tr("editor-db-ui-filter"), "filter", n > 0) { sheet = "filter" }
                    Chip(if (by > 0) trOf("editor-db-ui-sort-n", "n" to by) else tr("editor-db-ui-sort"), "arrow-down", by > 0) { sheet = "sort" }
                    Chip(if (hidden > 0) trOf("editor-db-ui-props-hidden", "n" to hidden) else tr("editor-db-ui-properties"), "list-checks", hidden > 0) { prop = null; sheet = "props" } }
                    Chip(tr("editor-db-ui-view"), "sliders-horizontal") { sheet = "view" }
                    if (d.kind == "chart") Chip(tr("editor-db-ui-chart-options"), "chart-pie") { sheet = "chart" }
                }
            }
            androidx.compose.animation.AnimatedVisibility(finding) { Box(Modifier.padding(16.dp, 10.dp, 16.dp, 0.dp)) { Seek(find, tr("mobile-search"), focus = true) { find = it } } }
            val kind = d.kind
            val asks = when { kind == "board" && d.look.group == null -> "editor-db-ui-the-board-groups-rows-by-a-select-pr"; kind == "calendar" && d.look.date == null -> "editor-db-ui-the-calendar-places-rows-by-a-date-p"; kind == "timeline" && d.look.start == null -> "editor-db-ui-the-timeline-needs-a-start-date-prop"; kind == "map" && d.look.map == null -> "editor-db-ui-map-needs-a-place"; else -> null }
            androidx.compose.animation.AnimatedContent(d.view to kind, Modifier.weight(1f).padding(top = 12.dp), label = "view") { (_, kind) ->
                Box(Modifier.fillMaxSize()) {
                    if (asks != null) Column(Modifier.align(Alignment.Center).padding(36.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(tr(asks), color = colors.muted, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                        if (writable) Btn(tr("editor-db-ui-view"), Modifier.padding(top = 16.dp), "sliders-horizontal", false) { sheet = "view" }
                    }
                    else if (kind == "board") Groups(phone, d, writable, { row = it }, { making = it }, ::act)
                    else if (kind == "calendar") Days(d, writable, { row = it }) { making = d.look.date to it }
                    else if (kind == "dashboard") Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp, 4.dp, 16.dp, 110.dp)) {
                        if (d.tiles.isEmpty()) Text(tr("editor-db-ui-panel-empty"), Modifier.align(Alignment.CenterHorizontally).padding(36.dp), colors.faint)
                        Tiles(phone, at.page, at.block, d, find, read to phone.edits, d.tiles, d.narrow) { view = it }
                    }
                    else if (kind == "form") d.form?.let { f -> FormOf(phone, at, d, f, writable, { read++; done++; phone.look() }, ::act) }
                    else if (kind == "map") MapOf(d) { row = it }
                    else if (kind == "chart") Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp, 4.dp, 16.dp, 110.dp)) { ChartOf(phone, at.page, at.block, d.view, find, read to phone.edits) { touched = it } }
                    else if (d.rows.isEmpty()) Text(tr(if (d.total > 0u) "editor-db-ui-no-rows-match-the-filter-or-search" else "mobile-data-empty"), Modifier.align(Alignment.Center).padding(36.dp), colors.faint)
                    else if (kind == "table") Rows(d, writable, { row = it }, { making = d.look.rowsBy to it }, ::act)
                    else if (kind == "gallery") Cards(phone, d, writable, { row = it }, { making = d.look.rowsBy to it }, ::act)
                    else if (kind == "timeline") Timeline(d, writable, { row = it }, ::act)
                    else LazyColumn(contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, 110.dp)) {
                        for (p in d.parts()) {
                            p.group?.let { g -> item("g:${g.key}") { GroupHead(d, g, writable, Modifier.animateItem(), { making = d.look.rowsBy to it }, ::act) } }
                            items(p.rows, { "${p.group?.key}/${it.id}" }) { r -> Column(Modifier.animateItem()) { RowLine(d, r) { row = r.id }; Divide(14.dp) } }
                        }
                    }
                }
            }
        }
        if (writable && d?.kind != "dashboard" && d?.kind != "form") Btn(tr("mobile-data-new"), Modifier.align(Alignment.BottomEnd).navigationBarsPadding().padding(16.dp), "plus") { making = null to "" }
    }
    if (d == null) return
    d.rows.firstOrNull { it.id == row }?.let { r -> RowSheet(phone, at, d, r, writable, { row = null }, { read++; done++; phone.look() }, act = ::act) }
    touched?.let { hit ->
        Sheet({ touched = null }) {
            SheetTitle(hit.name.ifBlank { tr("mobile-untitled") }, hit.says)
            LazyColumn(Modifier.heightIn(max = 460.dp)) { items(d.rows.filter { it.id in hit.rows }, { it.id }) { r -> RowLine(d, r) { touched = null; row = r.id } } }
        }
    }
    making?.let { (prop, value) ->
        var name by remember { mutableStateOf("") }
        fun make() { if (name.isBlank()) return; making = null; act(DataAct.AddRow(name.trim(), prop, value, d.view)) }
        Sheet({ making = null }) {
            Field(name, d.props.first().name, hint = tr("mobile-data-new"), focus = true, onDone = ::make) { name = it }
            Btn(tr("mobile-done"), Modifier.fillMaxWidth().padding(top = 14.dp), enabled = name.isNotBlank(), onClick = ::make)
        }
    }
    when (sheet) {
        "new" -> Sheet({ sheet = null }) {
            Text(tr("editor-db-ui-new-view"), Modifier.padding(bottom = 8.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
            for (k in dataLooks()) Item(k.name, onClick = { sheet = null; act(DataAct.AddView(k.id)) }, lead = { Lead(LOOKS[k.id] ?: "table") })
        }
        "tile" -> Sheet({ sheet = null }) {
            Text(tr("editor-db-ui-panel-add"), Modifier.padding(bottom = 8.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
            for (k in dataLooks()) if (k.id != "dashboard") Item(k.name, onClick = { sheet = null; act(DataAct.AddTile(d.view, k.id)) }, lead = { Lead(LOOKS[k.id] ?: "table") })
        }
        "view" -> ViewSheet(d, { sheet = null }, ::act)
        "chart" -> ChartSheet(phone, at, d.view, read to phone.edits, { sheet = null }, ::act)
        "filter" -> FilterSheet(d, { sheet = null }, ::act)
        "sort" -> SortSheet(d, { sheet = null }, ::act)
        "props" -> PropsSheet(phone, at, d, prop, { prop = it }, { sheet = null }, { sheet = "filter" }, ::act)
    }
}

/** The views of a panel, each in its card: a chart as it is; of the others, its first rows. Touched, all of it. */
@Composable
private fun Tiles(phone: Phone, page: String, block: String, d: Data, find: String, edits: Any?, wide: List<DataTiles>, narrow: List<DataTiles>, onOpen: ((String) -> Unit)? = null) = BoxWithConstraints(Modifier.fillMaxWidth()) {
    val rows = if (maxWidth < 560.dp) narrow else wide
    val shape = RoundedCornerShape(16.dp)
    Column(Modifier.animateContentSize(), Arrangement.spacedBy(12.dp)) {
        for (line in rows) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
            for (t in line.all) key(t.view.id) {
                val v = t.view
                Column(Modifier.weight(t.wide.toFloat()).clip(shape).background(colors.surface).border(1.dp, colors.line, shape).then(if (onOpen != null) Modifier.clickable(role = Role.Button) { onOpen(v.id) } else Modifier).padding(bottom = 10.dp)) {
                    Row(Modifier.padding(14.dp, 11.dp, 14.dp, 7.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(v.name, Modifier.weight(1f), colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
                        if (onOpen != null) Glyph("chevron-right", null, size = 14.dp, tint = colors.faint)
                    }
                    if (v.kind == "chart") ChartOf(phone, page, block, v.id, find, edits, Modifier.padding(horizontal = 14.dp))
                    else {
                        val of by produceState<Data?>(null, page, block, v.id, find, edits) { value = withContext(phone.calls) { runCatching { phone.notebook?.data(page, block, v.id, find) }.getOrNull() } ?: value }
                        of?.let { o ->
                            if (o.rows.isEmpty()) Text(tr("mobile-data-empty"), Modifier.padding(14.dp, 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                            for (r in o.rows.take(6)) { Divide(14.dp); RowLine(o, r, null) }
                        }
                    }
                }
            }
        }
    }
}

internal class Bunch(val group: DataGroup?, val rows: List<DataRow>)

/** The rows in their groups, if the view has them; those of a folded one are left out. */
internal fun Data.parts(): List<Bunch> {
    if (look.rowsBy == null || groups.isEmpty()) return listOf(Bunch(null, rows))
    val by = rows.associateBy { it.id }
    return groups.map { g -> Bunch(g, if (g.folded) emptyList() else g.rows.mapNotNull(by::get)) }
}

/** The name of a group. Touched, it folds. */
@Composable
internal fun GroupHead(d: Data, g: DataGroup, writable: Boolean, modifier: Modifier, onNew: (String) -> Unit, act: (DataAct) -> Unit) {
    val turn by animateFloatAsState(if (g.folded) 0f else 90f, label = "fold")
    Row(modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp)).clickable(enabled = writable, role = Role.Button) { act(DataAct.Fold(d.view, g.key)) }.padding(start = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph("chevron-right", null, Modifier.graphicsLayer { rotationZ = turn }, 16.dp, colors.faint)
        Text(g.name, Modifier.weight(1f, false).padding(horizontal = 8.dp), if (g.key.isBlank()) colors.faint else colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
        Text("${g.rows.size}", color = colors.faint, style = MaterialTheme.typography.labelMedium)
        Box(Modifier.weight(1f))
        g.starts?.takeIf { writable }?.let { IconBtn("plus", tr("mobile-data-new"), size = 40.dp) { onNew(it) } }
    }
}

/** The rows and columns of a table view, that slide to both sides. */
@Composable
private fun Rows(d: Data, writable: Boolean, onRow: (String) -> Unit, onNew: (String) -> Unit, act: (DataAct) -> Unit) {
    var sum by remember { mutableStateOf<DataProp?>(null) }
    val lines = if (d.look.wrap) 12 else 2
    val shown = d.props.indices.filter { it == 0 || d.props[it].shown }
    fun wide(i: Int) = if (i == 0) 190.dp else 140.dp
    @Composable fun totals(all: List<DataTotal>, line: Boolean) = Row {
        for (i in shown) {
            val t = all.firstOrNull { it.prop == d.props[i].id }
            Row(Modifier.width(wide(i)).heightIn(min = 40.dp).then(if (line && writable) Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button, onClickLabel = tr("editor-db-ui-calculate")) { sum = d.props[i] } else Modifier).padding(horizontal = 8.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                if (t != null) {
                    Text(t.what, Modifier.weight(1f, false), colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall)
                    Text(t.value, color = colors.text, maxLines = 1, style = MaterialTheme.typography.bodyMedium)
                } else if (line && writable) Text(tr("editor-db-ui-calculate"), color = colors.faint, maxLines = 1, style = MaterialTheme.typography.labelSmall)
            }
        }
    }
    sum?.let { p ->
        Sheet({ sum = null }) {
            SheetTitle(p.name, tr("editor-db-ui-calculate"))
            val now = d.look.sums.firstOrNull { it.id == p.id }?.name
            Flow {
                Chip(tr("editor-db-ui-calculate-none"), on = now == null) { sum = null; act(DataAct.Total(d.view, p.id, null)) }
                for (c in remember(p.kind) { dataTotals(p.kind) }) Chip(c.name, on = now == c.id) { sum = null; act(DataAct.Total(d.view, p.id, c.id)) }
            }
        }
    }
    Box(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        Column(Modifier.width(shown.map(::wide).fold(0.dp) { a, b -> a + b })) {
            Row { for (i in shown) Text(d.props[i].name, Modifier.width(wide(i)).padding(8.dp, 9.dp), colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall) }
            Divide(0.dp)
            LazyColumn(Modifier.fillMaxHeight(), contentPadding = PaddingValues(bottom = 110.dp)) {
                for (part in d.parts()) {
                part.group?.let { g -> item("g:${g.key}") { GroupHead(d, g, writable, Modifier.animateItem(), onNew, act) } }
                items(part.rows, { "${part.group?.key}/${it.id}" }) { r ->
                    Column(Modifier.animateItem().clickable(role = Role.Button) { onRow(r.id) }) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            for (i in shown) Box(Modifier.width(wide(i)).heightIn(min = 46.dp).padding(horizontal = 8.dp, vertical = 9.dp), Alignment.CenterStart) {
                                val c = r.cells[i]
                                when {
                                    i == 0 -> Text(r.title.ifBlank { tr("mobile-untitled") }, color = colors.strong, maxLines = lines, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium))
                                    d.props[i].kind == "checkbox" -> if (c.on) Glyph("check", d.props[i].name, size = 17.dp, tint = colors.accent)
                                    d.props[i].kind == "select" && c.text.isNotBlank() -> Chip(c.text)
                                    d.props[i].people && c.text.isNotBlank() -> Someone(c.text)
                                    d.props[i].kind == "place" && c.text.isNotBlank() -> Row(verticalAlignment = Alignment.CenterVertically) { Glyph("map-pin", null, Modifier.padding(end = 5.dp), 14.dp, colors.accentText); Text(c.text, color = colors.second, maxLines = lines, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium) }
                                    else -> Text(c.text, color = colors.second, maxLines = lines, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                                }
                            }
                        }
                        Divide(0.dp)
                    }
                }
                if (part.group?.folded == false && part.group.totals.isNotEmpty()) item("t:${part.group.key}") { Box(Modifier.animateItem()) { totals(part.group.totals, false) } }
                }
                item("totals") { totals(d.totals, true) }
            }
        }
    }
}

/** The columns of a board. A card held down goes to another. */
@Composable
private fun Groups(phone: Phone, d: Data, writable: Boolean, onRow: (String) -> Unit, onNew: (Pair<String?, String>) -> Unit, act: (DataAct) -> Unit) {
    // Its cards say the column they are in already.
    val by = d.look.group
    val can = writable && d.props.any { it.id == by && !it.computed }
    val view = LocalView.current
    val scroll = rememberScrollState()
    val lanes = remember { mutableStateMapOf<String, Rect>() }
    var whole by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var held by remember { mutableStateOf<Pair<DataRow, IntSize>?>(null) }
    var grip by remember { mutableStateOf(Offset.Zero) }
    var finger by remember { mutableStateOf(Offset.Zero) }
    fun under() = lanes.entries.firstOrNull { (k, r) -> finger.x in r.left..r.right && d.groups.any { it.key == k } }?.key
    LaunchedEffect(held != null) {
        while (held != null) {
            val w = whole?.size?.width?.toFloat() ?: break
            val go = if (finger.x > w * .86f) 1 else if (finger.x < w * .14f) -1 else 0
            if (go != 0) scroll.scrollBy(go * 14f)
            delay(16)
        }
    }
    Box(Modifier.fillMaxSize().onGloballyPositioned { whole = it }) {
        Row(Modifier.fillMaxSize().horizontalScroll(scroll).padding(horizontal = 16.dp), Arrangement.spacedBy(10.dp)) {
            for (g in d.groups) key(g.key) {
                val back by animateColorAsState(if (held != null && under() == g.key) colors.accentSoft else colors.sunken, label = "over")
                Column(Modifier.width(250.dp).onGloballyPositioned { c -> whole?.let { lanes[g.key] = it.localBoundingBoxOf(c, false) } }.clip(RoundedCornerShape(16.dp)).background(back).padding(7.dp)) {
                    Row(Modifier.fillMaxWidth().padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(g.name, Modifier.weight(1f), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
                        Text("${g.rows.size}", Modifier.padding(vertical = 12.dp), colors.faint, style = MaterialTheme.typography.labelMedium)
                        if (writable) IconBtn("plus", tr("mobile-data-new"), size = 40.dp) { onNew(by to g.key) }
                    }
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(7.dp), contentPadding = PaddingValues(bottom = 90.dp)) {
                        items(d.rows.filter { it.id in g.rows }, { it.id }) { r ->
                            var here by remember { mutableStateOf<LayoutCoordinates?>(null) }
                            val now by rememberUpdatedState(r)
                            val send by rememberUpdatedState(act)
                            val moves = if (!can) emptyList() else d.groups.filter { it.key != g.key }.map { to -> CustomAccessibilityAction(trOf("mobile-kanban-to", "name" to to.name)) { act(DataAct.Text(r.id, by!!, to.key)); true } }
                            val drag = if (!can) Modifier else Modifier.semantics { customActions = moves }.pointerInput(r.id, g.key) {
                                detectDragGesturesAfterLongPress({ p ->
                                    view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                                    grip = p
                                    finger = here?.let { whole?.localPositionOf(it, p) } ?: p
                                    held = now to (here?.size ?: IntSize.Zero)
                                }, {
                                    under()?.takeIf { it != g.key }?.let { send(DataAct.Text(now.id, by!!, it)) }
                                    held = null
                                }, { held = null }) { c, m -> c.consume(); finger += m }
                            }
                            Box(Modifier.animateItem().onGloballyPositioned { here = it }.graphicsLayer { alpha = if (held?.first?.id == r.id) .25f else 1f }.then(drag)) { BoardFace(phone, d, r, g.name) { onRow(r.id) } }
                        }
                    }
                }
            }
        }
        held?.let { (r, size) ->
            Box(Modifier.offset { IntOffset((finger.x - grip.x).roundToInt(), (finger.y - grip.y).roundToInt()) }.width(with(LocalDensity.current) { size.width.toDp() }).graphicsLayer { rotationZ = -2.5f; shadowElevation = 14.dp.toPx(); shape = RoundedCornerShape(12.dp); clip = true }.clearAndSetSemantics {}) { BoardFace(phone, d, r, "", true) {} }
        }
    }
}

@Composable
private fun BoardFace(phone: Phone, d: Data, r: DataRow, lane: String, up: Boolean = false, onClick: () -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    Column(Modifier.fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, if (up) colors.accent else colors.line, shape).clickable(role = Role.Button, onClick = onClick)) {
        if (r.picture != null || r.pictureAt != null) Cover(phone, d, r)
        Column(Modifier.padding(12.dp)) {
        Text(r.title.ifBlank { tr("mobile-untitled") }, color = colors.text, style = MaterialTheme.typography.bodyMedium)
        val rest = d.about(r).filter { it != lane }
        if (rest.isNotEmpty()) Text(rest.joinToString(" · "), Modifier.padding(top = 5.dp), colors.faint, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
        }
    }
}

/** A row with all it has, each thing written as what it is. */
@Composable
internal fun RowSheet(phone: Phone, at: Place.Data, d: Data, r: DataRow, writable: Boolean, onClose: () -> Unit, onFile: () -> Unit, from: String? = null, act: (DataAct) -> Unit) = Sheet(onClose) {
    Column(Modifier.heightIn(max = 620.dp).verticalScroll(rememberScrollState())) {
        d.props.forEachIndexed { i, p ->
            val c = r.cells[i]
            // From its page: that already says how it is called.
            if (i == 0 && from != null) return@forEachIndexed
            if (i > 0) Box(Modifier.height(14.dp))
            if (p.kind == "files") FilesCell(phone, at, r, p, c, writable, onFile, act)
            else if (!writable || p.computed) Column(Modifier.fillMaxWidth()) {
                Text(p.name, Modifier.padding(start = 2.dp, bottom = 5.dp), colors.muted, style = MaterialTheme.typography.labelSmall)
                if (c.links.isNotEmpty()) Flow { for (l in c.links) Chip(l.name.ifBlank { tr("mobile-untitled") }, if (l.page != null || l.way != null) "arrow-up-right" else null, true, l.page?.let { x -> { onClose(); phone.go(Place.Page(x)) } } ?: l.way?.let { x -> { open(phone, x) } }) }
                else if (p.people && c.text.isNotBlank()) Column(verticalArrangement = Arrangement.spacedBy(6.dp)) { for (n in c.list.ifEmpty { listOf(c.text) }) Someone(n) }
                else Text(if (p.kind == "checkbox") tr(if (c.on) "mobile-yes" else "mobile-no") else c.text.ifBlank { "—" }, color = colors.text, style = MaterialTheme.typography.bodyLarge)
                if (p.computed && writable) Text(tr("mobile-data-computed"), color = colors.faint, style = MaterialTheme.typography.bodySmall)
            } else One(phone, at, d, r, p, c, act = act)
        }
        if (from != null) Btn(tr("mobile-kind-database"), Modifier.fillMaxWidth().padding(top = 18.dp), "table", false) { onClose(); phone.go(at) }
        else r.page?.let { id -> Btn(tr("mobile-meet-page"), Modifier.fillMaxWidth().padding(top = 18.dp), "file-text", false) { onClose(); phone.go(Place.Page(id)) } }
        if (writable && from == null) {
            Box(Modifier.height(12.dp))
            if (r.page == null) Item(tr("editor-db-ui-open-page"), onClick = { phone.call(f = { phone.notebook?.dataPage(at.page, at.block, r.id) }, then = { id -> onClose(); if (id != null) phone.go(Place.Page(id)) }) }, lead = { Glyph("file-text", null, Modifier.padding(end = 12.dp), 18.dp, colors.second) })
            val i = d.rows.indexOfFirst { it.id == r.id }
            // Where the rows are in the order they were left.
            if (d.sorts.isEmpty()) {
                if (i > 0) Item(tr("mobile-block-up"), onClick = { act(DataAct.MoveRow(r.id, d.rows[i - 1].id, true)) }, lead = { Glyph("arrow-up", null, Modifier.padding(end = 12.dp), 18.dp, colors.second) })
                if (i < d.rows.lastIndex) Item(tr("mobile-block-down"), onClick = { act(DataAct.MoveRow(r.id, d.rows[i + 1].id, false)) }, lead = { Glyph("arrow-down", null, Modifier.padding(end = 12.dp), 18.dp, colors.second) })
            }
            Item(tr("mobile-duplicate"), onClick = { onClose(); act(DataAct.CopyRow(r.id)) }, lead = { Glyph("copy", null, Modifier.padding(end = 12.dp), 18.dp, colors.second) })
        }
        if (writable && from == null) Item(tr("mobile-data-delete"), onClick = { onClose(); act(DataAct.DropRow(r.id)) }, danger = true, lead = { Glyph("trash-2", null, Modifier.padding(end = 12.dp), 18.dp, colors.danger) })
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun One(phone: Phone, at: Place.Data, d: Data, r: DataRow, p: DataProp, c: DataCell, now: Boolean = false, act: (DataAct) -> Unit) {
    var more by remember { mutableStateOf(false) }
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
        "date" -> WhenCell(r, p, c, act)
        "person" -> PersonCell(phone, at.page, d, r, p, c, act)
        "place" -> PlaceCell(phone, r, p, c, act)
        "relation" -> RelationCell(phone, at, d, r, p, c, act = act)
        else -> {
            // Written a moment later, and at once when the sheet goes.
            var text by remember(r.id, p.id) { mutableStateOf(c.raw) }
            var base by remember(r.id, p.id) { mutableStateOf(c.raw) }
            LaunchedEffect(c.raw) { if (text == base) { text = c.raw; base = c.raw } }
            val send by rememberUpdatedState(act)
            fun save() { if (text != base) { base = text; send(DataAct.Text(r.id, p.id, text)) } }
            LaunchedEffect(text) { if (!now) delay(600); save() }
            DisposableEffect(Unit) { onDispose { save() } }
            val way = when { c.raw.isBlank() -> null; p.kind == "email" -> "mailto:${c.raw.trim()}"; p.kind == "phone" -> "tel:" + c.raw.filter { it.isDigit() || it == '+' }; p.kind == "url" -> c.raw.trim().let { if ("://" in it || it.startsWith("mailto:")) it else "https://$it" }; else -> null }
            Row(verticalAlignment = Alignment.Bottom) {
                Box(Modifier.weight(1f)) { Field(text, p.name, email = p.kind == "email", url = p.kind == "url", onDone = ::save) { text = it } }
                if (way != null) IconBtn(when (p.kind) { "email" -> "mail"; "phone" -> "phone"; else -> "external-link" }, tr("mobile-open"), Modifier.padding(start = 6.dp)) { open(phone, way) }
            }
        }
    }
}
