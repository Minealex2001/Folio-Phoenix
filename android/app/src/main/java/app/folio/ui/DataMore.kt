package app.folio.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TimeInput
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.Data
import app.folio.core.DataAct
import app.folio.core.DataAnswer
import app.folio.core.DataCamera
import app.folio.core.DataCell
import app.folio.core.DataForm
import app.folio.core.DataProp
import app.folio.core.DataRow
import app.folio.core.DataWhen
import app.folio.core.dataPlace
import app.folio.core.dataPlaces
import app.folio.core.dataWhen
import app.folio.core.dataWhenRaw
import app.folio.core.mapFit
import app.folio.core.mapLand
import app.folio.core.mapMoved
import app.folio.core.tr
import app.folio.core.trOf
import java.time.LocalDate
import java.time.LocalTime
import kotlin.math.log2
import kotlin.math.pow
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

// -- cells

/** Somebody named in a cell, with their colour: the same for each name. */
@Composable
internal fun Someone(name: String, size: Dp = 20.dp) = Row(verticalAlignment = Alignment.CenterVertically) {
    Avatar(name, name.fold(0) { a, c -> (a * 31 + c.code) and 0xFFFF }, size)
    Text(name, Modifier.padding(start = 6.dp), colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
}

@Composable
internal fun PersonCell(phone: Phone, page: String, d: Data, r: DataRow, p: DataProp, c: DataCell, act: (DataAct) -> Unit) {
    var more by remember { mutableStateOf(false) }
    var find by remember { mutableStateOf("") }
    fun set(name: String) = act(DataAct.Many(r.id, p.id, if (name in c.list) c.list - name else c.list + name))
    fun add() { find.trim().ifEmpty { null }?.let { n -> if (n !in c.list) set(d.people.firstOrNull { it.equals(n, true) } ?: n) }; find = "" }
    Column(Modifier.fillMaxWidth().animateContentSize()) {
        CellName(p)
        Flow {
            for (n in c.list) Chip(n, "x", true) { set(n) }
            Chip(tr("mobile-add"), "plus", more) { more = !more }
        }
        AnimatedVisibility(more) {
            Column(Modifier.padding(top = 10.dp)) {
                Field(find, tr("editor-db-ui-search-or-add-someone"), onDone = ::add) { find = it }
                for (n in d.people.filter { it !in c.list && it.contains(find.trim(), true) }.take(8)) Item(n, onClick = { set(n); find = "" }, lead = { Box(Modifier.padding(end = 12.dp)) { Avatar(n, n.fold(0) { a, ch -> (a * 31 + ch.code) and 0xFFFF }, 24.dp) } }) { Glyph("plus", null, size = 16.dp, tint = colors.faint) }
                // Which of them is the reader: «Yo» in a filter.
                c.list.singleOrNull()?.takeIf { it !in d.me }?.let { n -> Item(trOf("editor-db-ui-that-is-me", "name" to n), onClick = { phone.call(f = { phone.notebook?.dataMe(page, n) }, then = { phone.look() }) }, lead = { Lead("user") }) }
            }
        }
    }
}

@Composable
internal fun PlaceCell(phone: Phone, r: DataRow, p: DataProp, c: DataCell, act: (DataAct) -> Unit) {
    var find by remember(r.id, p.id) { mutableStateOf<String?>(null) }
    val now = remember(c.raw) { dataPlace(c.raw) }
    fun set(raw: String) { find = null; act(DataAct.Text(r.id, p.id, raw)) }
    Column(Modifier.fillMaxWidth().animateContentSize()) {
        CellName(p)
        Flow {
            Chip(now?.name ?: tr("mobile-add"), if (now == null) "plus" else "map-pin", now != null) { find = if (find == null) now?.name.orEmpty() else null }
            now?.let { n -> Chip(tr("mobile-open"), "external-link") { open(phone, n.id) }; Chip(tr("mobile-remove"), "x") { set("") } }
        }
        find?.let { text ->
            val hits = remember(text) { dataPlaces(text) }
            Column(Modifier.padding(top = 10.dp)) {
                Field(text, tr("editor-db-ui-place-hint"), focus = true, onDone = { set(if (text == now?.name) c.raw else hits.firstOrNull { it.name.equals(text.trim(), true) && it != hits.first() }?.id ?: hits.getOrNull(1)?.takeIf { it.name.substringBefore(",").equals(text.trim(), true) }?.id ?: hits.firstOrNull()?.id.orEmpty()) }) { find = it }
                for (h in hits) Item(h.name, onClick = { set(h.id) }, lead = { Lead("map-pin") })
            }
        }
    }
}

/** A date, with its hour and its end if it has them. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun WhenCell(r: DataRow, p: DataProp, c: DataCell, act: (DataAct) -> Unit) {
    // 1, the day it starts; 2, the day it ends. The same for the hours.
    var day by remember { mutableIntStateOf(0) }
    var hour by remember(r.id, p.id) { mutableIntStateOf(0) }
    val w = remember(c.raw) { dataWhen(c.raw) }
    fun set(n: DataWhen) = act(DataAct.Text(r.id, p.id, dataWhenRaw(n)))
    fun later(time: String, by: Long) = runCatching { LocalTime.parse(time).plusHours(by) }.getOrDefault(LocalTime.of(10, 0)).let { "%02d:%02d".format(it.hour, it.minute) }
    Column(Modifier.fillMaxWidth().animateContentSize()) {
        CellName(p)
        Flow {
            Chip(if (w != null) dayText(w.day) else tr("mobile-pick-day"), "calendar", w != null) { day = 1 }
            if (w != null && w.time.isNotEmpty()) Chip(w.time, "clock", hour == 1) { hour = if (hour == 1) 0 else 1 }
            if (w != null && w.endDay.isNotEmpty()) {
                Chip(dayText(w.endDay), "arrow-right", true) { day = 2 }
                if (w.endTime.isNotEmpty()) Chip(w.endTime, "clock", hour == 2) { hour = if (hour == 2) 0 else 2 }
            }
        }
        if (hour > 0 && w != null) key(hour) {
            val at = (if (hour == 1) w.time else w.endTime).split(":").mapNotNull { it.toIntOrNull() }.takeIf { it.size == 2 } ?: listOf(10, 0)
            val clock = rememberTimePickerState(at[0], at[1], true)
            LaunchedEffect(clock.hour, clock.minute) {
                val t = "%02d:%02d".format(clock.hour, clock.minute)
                delay(400)
                if (hour == 1 && t != w.time) set(w.copy(time = t)) else if (hour == 2 && t != w.endTime) set(w.copy(endTime = t))
            }
            Column(Modifier.fillMaxWidth().padding(top = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) { TimeInput(clock) }
        }
        if (w != null) Box(Modifier.padding(top = 6.dp)) {
            Flow {
                Chip(tr("editor-db-ui-with-time"), "clock", w.time.isNotEmpty()) { hour = 0; val t = "%02d:00".format((LocalTime.now().hour + 1).coerceAtMost(22)); set(if (w.time.isEmpty()) w.copy(time = t, endTime = if (w.endDay.isEmpty()) "" else later(t, 1)) else w.copy(time = "", endTime = "")) }
                Chip(tr("editor-db-ui-end-date"), "arrow-right", w.endDay.isNotEmpty()) { hour = 0; set(if (w.endDay.isEmpty()) w.copy(endDay = w.day, endTime = if (w.time.isEmpty()) "" else later(w.time, 1)) else w.copy(endDay = "", endTime = "")) }
                Chip(tr("mobile-remove-date"), "x") { hour = 0; act(DataAct.Text(r.id, p.id, "")) }
            }
        }
    }
    if (day > 0) DayPicker(runCatching { LocalDate.parse(if (day == 1) w?.day.orEmpty() else w?.endDay.orEmpty()) }.getOrDefault(LocalDate.now()), { day = 0 }) { x ->
        set(if (w == null) DataWhen("$x", "", "", "") else if (day == 1) w.copy(day = "$x") else w.copy(endDay = "$x"))
        day = 0
    }
}

// -- the row a page is of

/** Under the title of a page that is a row: what it has. Touched, all of it, to be changed. */
@Composable
internal fun RowOf(phone: Phone, page: String, writable: Boolean, edited: Any?) {
    val nb = phone.notebook ?: return
    var read by remember { mutableIntStateOf(0) }
    var open by rememberSaveable(page) { mutableStateOf(false) }
    val of by produceState<app.folio.core.DataOfPage?>(null, page, read, phone.edits, edited) { value = withContext(phone.calls) { runCatching { nb.pageRow(page) }.getOrNull() } }
    val o = of ?: return
    val r = o.data.rows.firstOrNull { it.id == o.row } ?: return
    val at = Place.Data(o.page, o.block, writable)
    Column(Modifier.fillMaxWidth().padding(bottom = 12.dp).clip(RoundedCornerShape(14.dp)).background(colors.surface).border(1.dp, colors.line, RoundedCornerShape(14.dp)).clickable(role = Role.Button) { open = true }.padding(14.dp, 11.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Glyph("table", null, size = 15.dp, tint = colors.accentText)
            Text(o.data.title.ifBlank { tr("mobile-kind-database") }, Modifier.weight(1f).padding(start = 8.dp), colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
            Glyph("chevron-right", null, size = 14.dp, tint = colors.faint)
        }
        o.data.props.forEachIndexed { i, p ->
            val c = r.cells[i]
            if (i > 0 && (c.text.isNotBlank() || c.on)) Row(Modifier.fillMaxWidth().padding(top = 8.dp)) {
                Text(p.name, Modifier.weight(.38f).padding(end = 8.dp), colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                Box(Modifier.weight(.62f)) { if (p.people) Column(verticalArrangement = Arrangement.spacedBy(4.dp)) { for (n in c.list.ifEmpty { listOf(c.text) }) Someone(n) } else Text(if (p.kind == "checkbox") tr("mobile-yes") else c.text, color = colors.text, maxLines = 4, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium) }
            }
        }
    }
    if (open) RowSheet(phone, at, o.data, r, writable, { open = false }, { read++; phone.look() }, page) { a -> phone.call(f = { nb.dataAct(o.page, o.block, a) }, then = { read++; phone.look() }) }
}

// -- the map

/** The rows where they are. Two fingers bring it closer; touched, a row opens. */
@Composable
internal fun MapOf(d: Data, onRow: (String) -> Unit) = Column(Modifier.fillMaxSize()) {
    BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().clipToBounds().background(colors.sunken)) {
        val px = LocalDensity.current.density
        val (w, h) = maxWidth.value.toDouble() to maxHeight.value.toDouble()
        var cam by remember(d.view, w, h) { mutableStateOf(mapFit(d.pins, w, h)) }
        // Drawn for where it was a moment ago, and moved with the finger until the new one is ready.
        val land by produceState<Pair<DataCamera, Path>?>(null, cam, w, h) {
            val c = cam
            value = withContext(Dispatchers.Default) {
                val all = Path()
                for (r in mapLand(c, w, h)) { all.moveTo(r[0] * px, r[1] * px); for (i in 2 until r.size step 2) all.lineTo(r[i] * px, r[i + 1] * px); all.close() }
                c to all
            }
        }
        val (ground, line) = colors.raised to colors.lineStrong
        Canvas(Modifier.fillMaxSize().pointerInput(d.view, w, h) { detectTransformGestures { at, by, zoom, _ -> cam = mapMoved(cam, by.x / px.toDouble(), by.y / px.toDouble(), log2(zoom.toDouble()), at.x / px.toDouble(), at.y / px.toDouble(), w, h) } }.pointerInput(d.view, w, h) { detectTapGestures(onDoubleTap = { cam = mapMoved(cam, 0.0, 0.0, 1.0, it.x / px.toDouble(), it.y / px.toDouble(), w, h) }) }) {
            land?.let { (was, path) ->
                val grown = 2.0.pow(cam.zoom - was.zoom)
                val s = 256 * 2.0.pow(cam.zoom)
                withTransform({ translate(((was.x - cam.x) * s * px).toFloat(), ((was.y - cam.y) * s * px).toFloat()); scale(grown.toFloat(), grown.toFloat()) }) {
                    drawPath(path, ground)
                    drawPath(path, line, style = Stroke((1.dp.toPx() / grown).toFloat()))
                }
            }
        }
        val s = 256 * 2.0.pow(cam.zoom)
        val named = ArrayList<Pair<Float, Float>>()
        for (p in d.pins) key(p.row) {
            val (x, y) = ((p.x - cam.x) * s + w / 2).toFloat() to ((p.y - cam.y) * s + h / 2).toFloat()
            if (x > -20 && y > -20 && x < w + 20 && y < h + 20) {
                val free = named.none { kotlin.math.abs(it.first - x) < 120 && kotlin.math.abs(it.second - y) < 20 }
                if (free) named += x to y
                val back = x + 150 > w && x > 150
                val name = p.name.ifBlank { tr("mobile-untitled") }
                Box(Modifier.offset((if (back) x - 176 else x - 20).dp, (y - 20).dp)) {
                    Row(Modifier.size(196.dp, 40.dp), if (back) Arrangement.End else Arrangement.Start, Alignment.CenterVertically) {
                        @Composable fun word() { if (free) Text(name, Modifier.widthIn(max = 140.dp).clip(RoundedCornerShape(6.dp)).background(colors.surface.copy(alpha = .88f)).padding(5.dp, 2.dp), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall) }
                        if (back) word()
                        Box(Modifier.size(40.dp).clip(CircleShape).clickable(onClickLabel = name, role = Role.Button) { onRow(p.row) }, Alignment.Center) { Box(Modifier.size(15.dp).clip(CircleShape).background(colors.accent).border(2.dp, colors.surface, CircleShape)) }
                        if (!back) word()
                    }
                }
            }
        }
        if (d.pins.isEmpty()) Text(tr("editor-db-ui-map-empty"), Modifier.align(Alignment.Center).clip(RoundedCornerShape(10.dp)).background(colors.surface).padding(14.dp, 9.dp), colors.muted)
        else Box(Modifier.align(Alignment.TopEnd).padding(10.dp).clip(CircleShape).background(colors.surface)) { IconBtn("maximize-2", tr("mobile-search")) { cam = mapFit(d.pins, w, h) } }
    }
    if (d.lost.isNotEmpty()) Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(16.dp, 8.dp, 170.dp, 24.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        Text(tr("editor-db-ui-map-lost"), color = colors.faint, style = MaterialTheme.typography.bodySmall)
        for (l in d.lost) Chip(l.name, "map-pin") { onRow(l.id) }
    }
}

// -- the form

/** A row more, asked for thing by thing. */
@Composable
internal fun FormOf(phone: Phone, at: Place.Data, d: Data, form: DataForm, writable: Boolean, onSent: () -> Unit, act: (DataAct) -> Unit) {
    var editing by rememberSaveable(d.view) { mutableStateOf(false) }
    var sent by rememberSaveable(d.view) { mutableStateOf(false) }
    val said = remember(d.view) { mutableStateMapOf<String, DataAnswer>() }
    var missing by remember(d.view) { mutableStateOf(emptyList<String>()) }
    val nothing = DataRow("", "", null, emptyList(), null, null, null, null)
    fun send() = phone.call(f = { phone.notebook!!.dataAnswer(at.page, at.block, d.view, said.values.toList()) }, then = { m -> missing = m; if (m.isEmpty()) { said.clear(); sent = true; onSent() } })
    fun put(prop: String, f: (DataAnswer) -> DataAnswer) { said[prop] = f(said[prop] ?: DataAnswer(prop, "", emptyList(), false)); missing = missing - prop }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp, 4.dp, 16.dp, 110.dp)) {
        if (writable) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(trOf("mobile-data-count", "n" to d.total.toInt()), Modifier.weight(1f), colors.faint, style = MaterialTheme.typography.bodySmall)
            Chip(tr(if (editing) "editor-db-ui-form-done" else "editor-db-ui-form-edit"), if (editing) "check" else "pencil", editing) { editing = !editing }
        }
        AnimatedContent(if (editing) 1 else if (form.closed) 2 else if (sent) 3 else 0, Modifier.padding(top = 10.dp), label = "form") { state ->
            Column(Modifier.fillMaxWidth()) {
                when (state) {
                    1 -> FormEdit(d, form, act)
                    2, 3 -> Column(Modifier.fillMaxWidth().padding(24.dp, 60.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Glyph(if (state == 2) "lock" else "circle-check", null, size = 30.dp, tint = if (state == 2) colors.faint else colors.accent)
                        Text(if (state == 2) tr("editor-db-ui-form-closed") else form.thanks.ifBlank { tr("editor-db-ui-form-thanks") }, Modifier.padding(top = 14.dp), colors.strong, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyLarge)
                        if (state == 3) Btn(tr("editor-db-ui-form-again"), Modifier.padding(top = 18.dp), primary = false) { sent = false }
                    }
                    else -> {
                        Text(form.title, color = colors.strong, style = MaterialTheme.typography.headlineSmall)
                        if (form.intro.isNotBlank()) Text(form.intro, Modifier.padding(top = 6.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
                        if (form.asks.isEmpty()) Note(tr("editor-db-ui-form-empty"))
                        for (q in form.asks) key(q.prop) {
                            val p = d.props.firstOrNull { it.id == q.prop } ?: return@key
                            val a = said[q.prop]
                            Column(Modifier.fillMaxWidth().padding(top = 20.dp)) {
                                One(phone, at, d, nothing, p.copy(name = q.ask + if (q.must) " *" else ""), DataCell(a?.text.orEmpty(), a?.text.orEmpty(), a?.list.orEmpty(), a?.on == true, emptyList(), emptyList()), true) { x ->
                                    when (x) {
                                        is DataAct.Text -> put(q.prop) { it.copy(text = x.text) }
                                        is DataAct.Many -> put(q.prop) { it.copy(list = x.list) }
                                        is DataAct.Check -> put(q.prop) { it.copy(on = x.on) }
                                        else -> {}
                                    }
                                }
                                if (q.help.isNotBlank()) Text(q.help, Modifier.padding(start = 2.dp, top = 5.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
                                Failed(if (q.prop in missing) tr("editor-db-ui-form-missing") else null)
                            }
                        }
                        if (form.asks.isNotEmpty() && writable) Btn(tr("editor-db-ui-form-send"), Modifier.fillMaxWidth().padding(top = 26.dp), onClick = ::send)
                    }
                }
            }
        }
    }
}

@Composable
private fun FormEdit(d: Data, f: DataForm, act: (DataAct) -> Unit) {
    fun words(title: String = f.title, intro: String = f.intro, thanks: String = f.thanks, closed: Boolean = f.closed) = act(DataAct.FormWords(d.view, title, intro, thanks, closed))
    Kept(f.title, { words(title = it) }) { text, done, change -> Field(text, tr("mobile-name"), onDone = done, onChange = change) }
    Box(Modifier.height(12.dp))
    Kept(f.intro, { words(intro = it) }) { text, _, change -> Field(text, tr("editor-db-ui-form-intro"), lines = 2, onChange = change) }
    f.asks.forEachIndexed { i, q ->
        key(q.prop) {
            val p = d.props.firstOrNull { it.id == q.prop }
            fun set(ask: String = q.own, help: String = q.help, must: Boolean = q.must) = act(DataAct.Ask(d.view, q.prop, ask, help, must))
            Card(Modifier.padding(top = 12.dp)) {
                Column(Modifier.padding(14.dp, 12.dp, 6.dp, 6.dp)) {
                    Column(Modifier.padding(end = 8.dp)) {
                        Kept(q.own, { set(ask = it) }) { text, done, change -> Field(text, p?.name.orEmpty(), hint = p?.name.orEmpty(), onDone = done, onChange = change) }
                        Box(Modifier.height(10.dp))
                        Kept(q.help, { set(help = it) }) { text, done, change -> Field(text, tr("editor-db-ui-form-help"), onDone = done, onChange = change) }
                    }
                    Row(Modifier.padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Toggle(q.must, tr("editor-db-ui-form-must")) { set(must = it) }
                        Text(tr("editor-db-ui-form-must"), Modifier.weight(1f).padding(start = 10.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                        IconBtn("chevron-up", "${q.ask}, " + tr("mobile-block-up"), enabled = i > 0) { act(DataAct.MoveAsk(d.view, q.prop, -1)) }
                        IconBtn("chevron-down", "${q.ask}, " + tr("mobile-block-down"), enabled = i < f.asks.lastIndex) { act(DataAct.MoveAsk(d.view, q.prop, 1)) }
                        IconBtn("x", tr("editor-db-ui-form-drop")) { act(DataAct.MoveAsk(d.view, q.prop, null)) }
                    }
                }
            }
        }
    }
    if (f.more.isNotEmpty()) {
        Label(tr("editor-db-ui-form-add"))
        Flow { for (m in f.more) Chip(m.name, FACE[d.props.firstOrNull { it.id == m.id }?.kind]) { act(DataAct.Ask(d.view, m.id, "", "", false)) } }
    }
    Label(tr("editor-db-ui-form-after"))
    Kept(f.thanks, { words(thanks = it) }) { text, _, change -> Field(text, tr("editor-db-ui-form-thanks"), lines = 2, onChange = change) }
    Box(Modifier.height(8.dp))
    Item(tr("editor-db-ui-form-open"), onClick = { words(closed = !f.closed) }) { Toggle(!f.closed, tr("editor-db-ui-form-open")) { words(closed = !it) } }
}
