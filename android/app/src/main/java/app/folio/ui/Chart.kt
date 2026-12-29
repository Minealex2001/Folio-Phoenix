package app.folio.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.material3.MaterialTheme
import app.folio.Phone
import app.folio.Place
import app.folio.core.ChartHit
import app.folio.core.ChartInk
import app.folio.core.ChartMark
import app.folio.core.ChartSetup
import app.folio.core.ChartShape
import app.folio.core.DataAct
import app.folio.core.ChartDrawing
import app.folio.core.ChartSpot
import app.folio.core.tr
import kotlinx.coroutines.withContext

/** The chart of a view. What it looks like is decided in Rust (`folio_core::database::chart`): here it is painted. */
@Composable
fun ChartOf(phone: Phone, page: String, block: String, view: String, find: String, edits: Any?, modifier: Modifier = Modifier, onTouch: ((ChartHit) -> Unit)? = null) = BoxWithConstraints(modifier.fillMaxWidth()) {
    val (accent, dark) = colors.accent.toArgb().toUInt() to (colors.content.luminance() < .5f)
    val wide = maxWidth.value
    val now by produceState<ChartDrawing?>(null, page, block, view, find, edits, wide, accent, dark) {
        value = withContext(phone.calls) { runCatching { phone.notebook?.dataChart(page, block, view, find, wide, accent, dark) }.getOrNull() } ?: value
    }
    val d = now ?: return@BoxWithConstraints Box(Modifier.height(240.dp))
    if (!d.some()) return@BoxWithConstraints Box(Modifier.fillMaxWidth().height(160.dp), Alignment.Center) { Note(tr("editor-db-ui-chart-nothing-yet")) }
    val still = still()
    val grown = remember { Animatable(if (still) 1f else 0f) }
    LaunchedEffect(Unit) { grown.animateTo(1f, tween(520, easing = Ease)) }
    val shapes = remember(d, grown.value) { d.shapes(grown.value) }
    var held by remember(d) { mutableStateOf<UInt?>(null) }
    val aside by animateFloatAsState(if (held != null) .35f else 1f, if (still) tween(0) else tween(140), label = "aside")
    val touch by rememberUpdatedState(onTouch)
    val says = remember(d) { d.says() }
    val words = rememberTextMeasurer()
    val letter = MaterialTheme.typography.bodySmall
    val (titles, c) = serif to colors
    Canvas(
        Modifier.fillMaxWidth().height(d.height().dp).semantics { contentDescription = says }.then(
            if (onTouch == null) Modifier else Modifier.pointerInput(d) {
                fun at(o: Offset) = d.hit(o.x / density, o.y / density)
                detectTapGestures(onPress = { held = at(it)?.group; tryAwaitRelease(); held = null }) { at(it)?.let { hit -> touch?.invoke(hit) } }
            },
        ),
    ) {
        fun ink(i: ChartInk) = when (i) { is ChartInk.Strong -> c.strong; is ChartInk.Soft -> c.muted; is ChartInk.Grid -> c.line; is ChartInk.Is -> Color(i.rgb.toInt()) }
        fun dim(g: UInt?) = if (g == null || g == held) 1f else aside
        fun way(points: List<ChartSpot>) = Path().apply { points.forEachIndexed { i, p -> if (i == 0) moveTo(p.x * density, p.y * density) else lineTo(p.x * density, p.y * density) } }
        for (s in shapes) when (s) {
            is ChartShape.Slice -> drawPath(way(s.outline).apply { close() }, Color(s.rgb.toInt()), dim(s.group))
            is ChartShape.Block -> {
                val r = s.round.map { CornerRadius(it * density) }
                val box = Rect(s.x * density, s.y * density, (s.x + s.w) * density, (s.y + s.h) * density)
                drawPath(Path().apply { addRoundRect(RoundRect(box, r[0], r[1], r[2], r[3])) }, Color(s.rgb.toInt()), dim(s.group))
            }
            is ChartShape.Line -> {
                val dash = if (s.dashed) PathEffect.dashPathEffect(floatArrayOf(4 * density, 4 * density)) else null
                drawPath(way(s.points), ink(s.ink), style = Stroke(s.width * density, cap = StrokeCap.Round, join = StrokeJoin.Round, pathEffect = dash))
            }
            is ChartShape.Area -> if (s.points.size > 1) {
                val (from, to) = s.points.minOf { it.y } to s.base
                val shape = way(s.points).apply { lineTo(s.points.last().x * density, to * density); lineTo(s.points.first().x * density, to * density); close() }
                drawPath(shape, Brush.verticalGradient(listOf(Color(s.rgb.toInt()).copy(alpha = .26f), Color(s.rgb.toInt()).copy(alpha = .03f)), from * density, to * density))
            }
            is ChartShape.Dot -> {
                drawCircle(c.surface, (s.r + 2) * density, Offset(s.x * density, s.y * density))
                drawCircle(Color(s.rgb.toInt()), s.r * density, Offset(s.x * density, s.y * density), dim(s.group))
            }
            is ChartShape.Words -> {
                // (in dp, as the place that was left for them)
                val t = words.measure(s.text, letter.merge(TextStyle(ink(s.ink), (s.size / fontScale).sp, fontFamily = if (s.serif) titles else letter.fontFamily, lineHeight = (s.size * 1.2f / fontScale).sp)), maxLines = 1, softWrap = false)
                val x = s.x * density - when (s.side.toInt()) { 0 -> 0f; 1 -> t.size.width / 2f; else -> t.size.width.toFloat() }
                drawText(t, topLeft = Offset(x, s.y * density - t.size.height / 2f), alpha = grown.value * dim(s.group))
            }
        }
    }
}

/** What a chart shows and how. */
@Composable
internal fun ChartSheet(phone: Phone, at: Place.Data, view: String, edits: Any?, onClose: () -> Unit, act: (DataAct) -> Unit) = Tall(onClose, tr("editor-db-ui-chart-options")) {
    val (accent, dark) = colors.accent.toArgb().toUInt() to (colors.content.luminance() < .5f)
    val setup by produceState<ChartSetup?>(null, view, edits) { value = withContext(phone.calls) { runCatching { phone.notebook?.dataChartOptions(at.page, at.block, view, accent, dark) }.getOrNull() } ?: value }
    val s = setup ?: return@Tall
    for (o in s.options) {
        fun set(to: String) { if (to != o.now) act(DataAct.Chart(view, o.what, to)) }
        if (o.choices.isEmpty()) { Switch(o.name, null, o.now == "1") { set(if (it) "1" else "") }; continue }
        Label(o.name)
        Flow {
            for (x in o.choices) {
                val c = x.rgb
                val on = x.id == o.now
                if (c == null) Chip(x.name, KINDS_OF[x.id].takeIf { o.what == "kind" }, on) { set(x.id) }
                else Box(Modifier.size(44.dp).clip(CircleShape).border(2.dp, if (on) colors.strong else Color.Transparent, CircleShape).selectable(on, role = Role.RadioButton) { set(x.id) }.semantics { contentDescription = x.name }, Alignment.Center) {
                    val whole = if (x.id == "colorful") Brush.sweepGradient(COLORFUL) else Brush.linearGradient(listOf(Color(c.toInt()), Color(c.toInt())))
                    Box(Modifier.size(26.dp).clip(CircleShape).background(whole))
                }
            }
        }
    }
    fun words(caption: String = s.caption, marks: List<ChartMark> = s.marks) = act(DataAct.ChartWords(view, caption, marks))
    if (s.axes) {
        Label(tr("editor-db-ui-chart-marks"))
        s.marks.forEachIndexed { i, m ->
            Item(m.label.ifBlank { number(m.value) }, number(m.value).takeIf { m.label.isNotBlank() }) { IconBtn("x", tr("editor-db-ui-chart-mark-drop")) { words(marks = s.marks.filterIndexed { n, _ -> n != i }) } }
        }
        var value by remember { mutableStateOf("") }
        var name by remember { mutableStateOf("") }
        val n = value.replace(',', '.').toDoubleOrNull()
        fun add() { if (n == null) return; words(marks = s.marks + ChartMark(n, name.trim())); value = ""; name = "" }
        Row(verticalAlignment = Alignment.Bottom) {
            Box(Modifier.width(110.dp)) { Field(value, tr("editor-db-ui-chart-mark-value"), last = false, onDone = ::add) { value = it } }
            Box(Modifier.weight(1f).padding(start = 8.dp)) { Field(name, tr("editor-db-ui-chart-mark-label"), onDone = ::add) { name = it } }
            IconBtn("plus", tr("mobile-add"), enabled = n != null, onClick = ::add)
        }
    }
    Box(Modifier.height(16.dp))
    Kept(s.caption, { words(it) }) { text, done, change -> Field(text, tr("editor-db-ui-chart-caption"), onDone = done, onChange = change) }
}

private val KINDS_OF = mapOf("donut" to "donut", "column" to "chart-no-axes-column", "bar" to "chart-bar", "line" to "chart-line", "number" to "hash")
private val COLORFUL = listOf(Color(0xFF5E7A2E), Color(0xFF3F7FB0), Color(0xFFD08A24), Color(0xFF8A5FB5), Color(0xFF5E7A2E))

private fun number(v: Double) = if (v == v.toLong().toDouble()) "${v.toLong()}" else "$v"
