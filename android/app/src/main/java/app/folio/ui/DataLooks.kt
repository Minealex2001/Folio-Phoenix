package app.folio.ui

import android.view.HapticFeedbackConstants
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.rememberScrollableState
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.core.Data
import app.folio.core.DataAct
import app.folio.core.DataPull
import app.folio.core.DataRow
import app.folio.core.tr
import app.folio.core.trOf
import kotlinx.coroutines.launch
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.time.temporal.TemporalAdjusters
import java.time.temporal.WeekFields
import java.util.Locale
import kotlin.math.floor
import kotlin.math.roundToInt

private const val MONTHS = 1200

// -- calendar

/** The rows by their day: a month, and what the day touched has. */
@Composable
internal fun Days(d: Data, writable: Boolean, onRow: (String) -> Unit, onNew: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val base = remember { YearMonth.now() }
    var text by rememberSaveable { mutableStateOf("${LocalDate.now()}") }
    val day = LocalDate.parse(text)
    val pager = rememberPagerState(MONTHS) { MONTHS * 2 }
    val first = remember { Locale.getDefault().let { if (it.country.isEmpty()) DayOfWeek.MONDAY else WeekFields.of(it).firstDayOfWeek } }
    // One that takes several days is in each of them.
    val by = remember(d) {
        d.rows.flatMap { r ->
            val from = r.day?.let(LocalDate::parse) ?: return@flatMap listOf(null to r)
            val to = r.until?.let(LocalDate::parse) ?: from
            (0..ChronoUnit.DAYS.between(from, to).coerceIn(0, 366)).map { "${from.plusDays(it)}" to r }
        }.groupBy({ it.first }, { it.second })
    }
    val month = base.plusMonths((pager.currentPage - MONTHS).toLong())
    Column {
        Row(Modifier.padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(month.format(DateTimeFormatter.ofPattern("LLLL yyyy", tongue())).replaceFirstChar(Char::uppercase), Modifier.weight(1f).padding(start = 10.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            if (month != base || day != LocalDate.now()) Chip(tr("editor-db-ui-today")) { text = "${LocalDate.now()}"; scope.launch { pager.animateScrollToPage(MONTHS) } }
            IconBtn("chevron-left", tr("cal-view-prev")) { scope.launch { pager.animateScrollToPage(pager.currentPage - 1) } }
            IconBtn("chevron-right", tr("cal-view-next")) { scope.launch { pager.animateScrollToPage(pager.currentPage + 1) } }
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp)) {
            for (i in 0L..6L) Text(DateTimeFormatter.ofPattern("EEEEE", tongue()).format(first.plus(i)), Modifier.weight(1f), colors.faint, textAlign = TextAlign.Center, style = MaterialTheme.typography.labelSmall)
        }
        HorizontalPager(pager, verticalAlignment = Alignment.Top) { p ->
            val m = base.plusMonths((p - MONTHS).toLong())
            val start = m.atDay(1).with(TemporalAdjusters.previousOrSame(first))
            Column(Modifier.padding(horizontal = 10.dp)) {
                for (w in 0L..5L) Row(Modifier.fillMaxWidth()) { for (i in 0L..6L) start.plusDays(w * 7 + i).let { x -> Square(x, x == day, YearMonth.from(x) == m, by["$x"].orEmpty().size, Modifier.weight(1f)) { text = "$x" } } }
            }
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(16.dp, 6.dp, 16.dp, 110.dp)) {
            item("day") {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(longDay(day), Modifier.weight(1f), colors.second, style = MaterialTheme.typography.titleSmall)
                    if (writable) IconBtn("plus", tr("mobile-data-new")) { onNew("$day") }
                }
            }
            items(by["$day"].orEmpty(), { it.id }) { r -> Column(Modifier.animateItem()) { RowLine(d, r) { onRow(r.id) }; Divide(14.dp) } }
            val loose = by[null].orEmpty()
            if (loose.isNotEmpty()) {
                item("loose") { Label(trOf("editor-db-ui-undated", "count" to loose.size)) }
                items(loose, { it.id }) { r -> Column(Modifier.animateItem()) { RowLine(d, r) { onRow(r.id) }; Divide(14.dp) } }
            }
        }
    }
}

@Composable
private fun Square(d: LocalDate, on: Boolean, here: Boolean, n: Int, modifier: Modifier, onClick: () -> Unit) {
    val today = d == LocalDate.now()
    val back by animateColorAsState(if (on) colors.accent else Color.Transparent, label = "day")
    val front by animateColorAsState(if (on) colors.onAccent else if (today) colors.accent else if (here) colors.text else colors.faint, label = "number")
    val say = longDay(d) + if (n > 0) ", " + trOf("mobile-data-count", "n" to n) else ""
    Column(modifier.clip(RoundedCornerShape(14.dp)).clickable(onClick = onClick).semantics(true) { contentDescription = say; selected = on }.padding(vertical = 3.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.size(34.dp).clip(CircleShape).background(back), Alignment.Center) { Text("${d.dayOfMonth}", color = front, style = if (here) MaterialTheme.typography.titleSmall else MaterialTheme.typography.bodyMedium) }
        Row(Modifier.height(8.dp), Arrangement.spacedBy(3.dp), Alignment.CenterVertically) { repeat(n.coerceAtMost(3)) { Box(Modifier.size(4.dp).clip(CircleShape).background(colors.accent)) } }
    }
}

// -- gallery

/** The picture of a card, whole or filling its place. */
@Composable
internal fun Cover(phone: Phone, d: Data, r: DataRow) {
    val seen = pictureOf(phone, r.picture, 700)
    Box(Modifier.fillMaxWidth().height(when (d.look.card) { "small" -> 90.dp; "large" -> 200.dp; else -> 130.dp }).background(colors.sunken), Alignment.Center) {
        if (seen != null) Image(seen, null, Modifier.fillMaxSize(), contentScale = if (d.look.whole) ContentScale.Fit else ContentScale.Crop)
        else if (r.picture != null || r.pictureAt != null) Glyph("image", null, size = 24.dp, tint = colors.faint)
    }
}

@Composable
internal fun Cards(phone: Phone, d: Data, writable: Boolean, onRow: (String) -> Unit, onNew: (String) -> Unit, act: (DataAct) -> Unit) {
    val pictures = d.look.image != null
    LazyVerticalGrid(
        GridCells.Adaptive(when (d.look.card) { "small" -> 105.dp; "large" -> 280.dp; else -> 150.dp }), Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, 110.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        for (part in d.parts()) {
            part.group?.let { g -> item("g:${g.key}", { GridItemSpan(maxLineSpan) }) { GroupHead(d, g, writable, Modifier.animateItem(), onNew, act) } }
            items(part.rows, { "${part.group?.key}/${it.id}" }) { r ->
                val shape = RoundedCornerShape(14.dp)
                Column(Modifier.animateItem().clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable(role = Role.Button) { onRow(r.id) }) {
                    if (pictures) Cover(phone, d, r)
                    Column(Modifier.padding(12.dp, 9.dp)) {
                        Text(r.title.ifBlank { tr("mobile-untitled") }, color = colors.strong, maxLines = if (d.look.wrap) 12 else 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelLarge)
                        val rest = d.props.indices.drop(1).filter { d.props[it].id != d.look.image }.map { d.props[it] to r.cells[it] }.filter { (p, c) -> p.shown && (if (p.kind == "checkbox") c.on else c.text.isNotBlank()) }.take(6)
                        for ((p, c) in rest) Text(if (p.kind == "checkbox") p.name else c.text, Modifier.padding(top = 3.dp), colors.faint, maxLines = if (d.look.wrap) 12 else 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
    }
}

// -- timeline

private val DAY_W = mapOf("day" to 40.dp, "week" to 20.dp, "month" to 8.dp)

private sealed interface Lane {
    data class Of(val name: String) : Lane
    data class Bar(val row: DataRow) : Lane
}

/** The rows as bars, from their first day to their last. A bar held down goes to other days, and so do its ends. */
@Composable
internal fun Timeline(d: Data, writable: Boolean, onRow: (String) -> Unit, act: (DataAct) -> Unit) {
    val today = remember { LocalDate.now() }
    val wide = DAY_W[d.look.zoom] ?: 20.dp
    val px = with(LocalDensity.current) { wide.toPx() }
    val dated = remember(d) { d.rows.filter { it.day != null } }
    val lanes = remember(d) {
        if (d.look.lanes == null) dated.map { Lane.Bar(it) }
        else d.groups.flatMap { g -> dated.filter { it.id in g.rows }.let { l -> if (l.isEmpty()) emptyList() else listOf(Lane.Of(g.name)) + l.map { Lane.Bar(it) } } }
    }
    if (dated.isEmpty()) return Box(Modifier.fillMaxSize().padding(36.dp), Alignment.Center) { Text(tr("editor-db-ui-no-rows-have-a-start-date"), color = colors.faint) }
    // The day at the left edge, in days from today: it starts where there is something to see.
    var from by remember(d.view, d.look.zoom) {
        val days = dated.map { ChronoUnit.DAYS.between(today, LocalDate.parse(it.day)) to ChronoUnit.DAYS.between(today, LocalDate.parse(it.until ?: it.day)) }
        val near = if (days.any { (a, b) -> b >= 0 && a <= 7 }) maxOf(days.filter { it.second >= 0 }.minOf { it.first }, -7L).coerceAtMost(0) else days.minOf { it.first }
        mutableFloatStateOf(near - 24f / wide.value)
    }
    val slide = rememberScrollableState { by -> from -= by / px; by }
    val line = colors.line
    val strong = colors.accent
    BoxWithConstraints(Modifier.fillMaxSize().clipToBounds().scrollable(slide, Orientation.Horizontal)) {
        val shown = maxWidth / wide
        fun marks(): List<Pair<Long, String>> = (floor(from).toLong()..(from + shown).toLong() + 1).mapNotNull { i ->
            val x = today.plusDays(i)
            when (d.look.zoom) {
                "day" -> i to if (x.dayOfMonth == 1) dayShort(x) else "${x.dayOfMonth}"
                "month" -> if (x.dayOfMonth == 1) i to x.format(DateTimeFormatter.ofPattern(if (x.monthValue == 1) "LLL yyyy" else "LLL", tongue())) else null
                else -> if (x.dayOfWeek == DayOfWeek.MONDAY) i to dayShort(x) else null
            }
        }
        val seen = marks()
        Column {
            Box(Modifier.fillMaxWidth().height(28.dp)) {
                for ((i, name) in seen) Text(name, Modifier.offset { androidx.compose.ui.unit.IntOffset(((i - from) * px).roundToInt() + 4.dp.roundToPx(), 0) }, if (i == 0L) colors.accent else colors.faint, maxLines = 1, softWrap = false, style = MaterialTheme.typography.labelSmall)
            }
            Divide(0.dp)
            LazyColumn(
                Modifier.weight(1f).fillMaxWidth().drawBehind {
                    for ((i, _) in seen) drawLine(line, Offset((i - from) * px, 0f), Offset((i - from) * px, size.height))
                    val now = (.5f - from) * px
                    if (now in 0f..size.width) drawLine(strong, Offset(now, 0f), Offset(now, size.height), 1.5.dp.toPx())
                },
                contentPadding = PaddingValues(top = 6.dp, bottom = 110.dp),
            ) {
                items(lanes, { if (it is Lane.Bar) it.row.id else "=" + (it as Lane.Of).name }) { l ->
                    if (l is Lane.Bar) Bar(d, l.row, today, px, { from }, writable, Modifier.animateItem(), { onRow(l.row.id) }, act)
                    else Text((l as Lane.Of).name, Modifier.animateItem().padding(16.dp, 12.dp, 16.dp, 4.dp), colors.muted, style = MaterialTheme.typography.labelMedium)
                }
                if (dated.size < d.rows.size) {
                    item("loose") { Text(trOf("editor-db-ui-undated", "count" to d.rows.size - dated.size), Modifier.fillMaxWidth().background(colors.content).padding(16.dp, 18.dp, 16.dp, 4.dp), colors.muted, style = MaterialTheme.typography.labelMedium) }
                    items(d.rows.filter { it.day == null }, { it.id }) { r -> Box(Modifier.animateItem().background(colors.content).padding(horizontal = 2.dp)) { RowLine(d, r) { onRow(r.id) } } }
                }
            }
        }
    }
}

@Composable
private fun Bar(d: Data, r: DataRow, today: LocalDate, px: Float, from: () -> Float, writable: Boolean, modifier: Modifier, onClick: () -> Unit, act: (DataAct) -> Unit) {
    val view = LocalView.current
    val density = LocalDensity.current
    val a = ChronoUnit.DAYS.between(today, LocalDate.parse(r.day))
    val b = ChronoUnit.DAYS.between(today, LocalDate.parse(r.until ?: r.day))
    var what by remember { mutableStateOf<DataPull?>(null) }
    var by by remember(r.day, r.until) { mutableFloatStateOf(0f) }
    val send by rememberUpdatedState(act)
    val days = (by / px).roundToInt()
    // Drawn where it would be left.
    val (s, e) = when (what) {
        DataPull.START -> minOf(a + days, b) to b
        DataPull.END -> a to maxOf(b + days, a)
        else -> a + days to b + days
    }
    val lift by animateFloatAsState(if (what != null) 1f else 0f, label = "lift")
    val long = ((e - s + 1) * px).coerceAtLeast(with(density) { 10.dp.toPx() })
    val inside = long > with(density) { 96.dp.toPx() }
    val name = r.title.ifBlank { tr("mobile-untitled") }
    val span = dayShort(today.plusDays(s)) + if (e > s) " – " + dayShort(today.plusDays(e)) else ""
    val drag = if (!writable || !d.look.startMoves) Modifier else Modifier.pointerInput(r.id, r.day, r.until, px) {
        detectDragGesturesAfterLongPress({ p ->
            view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            val edge = 26.dp.toPx()
            what = if (!d.look.endMoves || size.width < edge) DataPull.BAR else if (p.x > size.width - edge) DataPull.END else if (p.x < edge && size.width > edge * 2) DataPull.START else DataPull.BAR
            by = 0f
        }, {
            val n = (by / px).roundToInt()
            // It stays where it was left until the row comes back.
            if (n != 0) send(DataAct.Pull(d.view, r.id, what!!, n)) else by = 0f
            if (n == 0) what = null
        }, { what = null; by = 0f }) { c, m -> c.consume(); val was = (by / px).roundToInt(); by += m.x; if ((by / px).roundToInt() != was) view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK) }
    }
    androidx.compose.runtime.LaunchedEffect(r.day, r.until) { what = null }
    val shape = RoundedCornerShape(9.dp)
    Box(modifier.fillMaxWidth().height(46.dp).clipToBounds()) {
        val x = (s - from()) * px
        // Its name does not go away with its beginning.
        val hid = (-x).coerceIn(0f, (long - with(density) { 60.dp.toPx() }).coerceAtLeast(0f))
        Row(
            Modifier.offset { androidx.compose.ui.unit.IntOffset(x.roundToInt(), 5.dp.roundToPx()) }.width(with(density) { long.toDp() }).height(36.dp)
                .graphicsLayer { shadowElevation = lift * 12.dp.toPx(); this.shape = shape; clip = true }
                .background(colors.accentSoft.compositeOver(colors.content)).border(1.dp, if (what != null) colors.accent else colors.accent.copy(alpha = .45f), shape).then(drag)
                .clickable(role = Role.Button, onClickLabel = name, onClick = onClick).padding(horizontal = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) { if (inside) Text(if (what != null) span else name, Modifier.offset { androidx.compose.ui.unit.IntOffset(hid.roundToInt(), 0) }, colors.accentText, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium) }
        if (!inside) Box(Modifier.offset { androidx.compose.ui.unit.IntOffset((x + long).roundToInt() + 8.dp.roundToPx(), 0) }.fillMaxHeight().widthIn(max = 260.dp).clickable(onClick = onClick), Alignment.CenterStart) {
            Text(if (what != null) span else name, color = colors.text, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
        }
    }
}
