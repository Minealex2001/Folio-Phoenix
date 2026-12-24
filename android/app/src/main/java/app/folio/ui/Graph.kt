package app.folio.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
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
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.GraphLook
import app.folio.core.GraphSpot
import app.folio.core.tr
import kotlinx.coroutines.withContext

/** The pages and what joins them: moved with a finger, larger with two. Its names come as there is room. */
@Composable
private fun GraphBoard(look: GraphLook, on: String?, modifier: Modifier, fade: Boolean = false, onPick: (GraphSpot?) -> Unit) {
    val c = colors
    val violet = Colors.accents(c.content.red < .5f).getValue("violet")
    val tints = remember(c) { listOf(c.accent, c.info, violet, c.warning, c.danger, Color(0xFF5DB3A2), c.muted) }
    val measure = rememberTextMeasurer(256)
    val family = MaterialTheme.typography.bodySmall.fontFamily
    val dp = LocalDensity.current.density
    var size by remember { mutableStateOf(IntSize.Zero) }
    var k by remember { mutableFloatStateOf(1f) }
    var by by remember { mutableStateOf(Offset.Zero) }
    var least by remember { mutableFloatStateOf(.05f) }
    val out = remember { Animatable(0f) }
    LaunchedEffect(look, size) {
        if (size.width == 0 || look.spots.isEmpty()) return@LaunchedEffect
        val (l, t, r, b) = listOf(look.spots.minOf { it.x - it.radius }, look.spots.minOf { it.y - it.radius }, look.spots.maxOf { it.x + it.radius }, look.spots.maxOf { it.y + it.radius })
        // Room for the names, which go below.
        val (w, h) = size.width - 116 * dp to size.height - 64 * dp
        k = minOf(w / maxOf(r - l, 1f), h / maxOf(b - t, 1f), 1.7f * dp)
        least = k / 2
        by = Offset(size.width / 2f - (l + r) / 2 * k, size.height / 2f - (t + b) / 2 * k)
    }
    LaunchedEffect(look) { out.snapTo(.55f); out.animateTo(1f, tween(420, easing = Ease)) }
    val near = remember(look, on) { if (!fade) null else look.spots.indexOfFirst { it.page == on }.takeIf { it >= 0 }?.let { i -> look.ties.flatMap { if (it.a.toInt() == i) listOf(it.b.toInt()) else if (it.b.toInt() == i) listOf(it.a.toInt()) else emptyList() }.toSet() + i } }
    val pick by rememberUpdatedState(onPick)
    Canvas(
        modifier.clipToBounds().onSizeChanged { size = it }
            .pointerInput(look) { detectTransformGestures { at, pan, zoom, _ -> val to = (k * zoom).coerceIn(least, 6 * dp); by = at - (at - by) * (to / k) + pan; k = to } }
            .pointerInput(look) { detectTapGestures { p -> pick(look.spots.minByOrNull { (Offset(it.x, it.y) * k + by - p).getDistance() - it.radius * k }?.takeIf { (Offset(it.x, it.y) * k + by - p).getDistance() < maxOf(it.radius * k, 24 * dp) }) } },
    ) {
        val mid = Offset(size.width / 2f, size.height / 2f)
        fun at(s: GraphSpot) = mid + (Offset(s.x, s.y) * k + by - mid) * out.value
        for (t in look.ties) {
            val lit = on != null && (look.spots[t.a.toInt()].page == on || look.spots[t.b.toInt()].page == on)
            val color = if (lit) c.accent else c.faint.copy(alpha = .55f)
            drawLine(color.copy(alpha = color.alpha * out.value * if (near != null && !lit) .35f else 1f), at(look.spots[t.a.toInt()]), at(look.spots[t.b.toInt()]), (if (lit) 1.8f else 1.1f) * dp, pathEffect = if (t.folder) PathEffect.dashPathEffect(floatArrayOf(4 * dp, 4 * dp)) else null)
        }
        val seen = Rect(-60 * dp, -20 * dp, size.width + 60 * dp, size.height + 20 * dp)
        look.spots.forEachIndexed { i, s ->
            val p = at(s)
            if (!seen.contains(p)) return@forEachIndexed
            val dim = if (near != null && i !in near) .28f else 1f
            val r = maxOf(s.radius * k, 3 * dp)
            if (s.page == on) drawCircle(c.accent.copy(alpha = .28f), r + 6 * dp, p)
            drawCircle(tints[s.color.toInt().coerceIn(0, 6)].copy(alpha = dim), r, p)
        }
        // The names, the best joined first, where no other is.
        val taken = ArrayList<Rect>()
        for (i in look.spots.indices.sortedByDescending { i -> look.spots[i].let { (if (it.page == on) 2000f else 0f) + (if (near != null && i in near) 1000f else 0f) + (if (it.main) 500f else 0f) + it.radius } }) {
            val s = look.spots[i]
            val p = at(s)
            if (!seen.contains(p) || taken.size > 90) continue
            val dim = near != null && i !in near
            if (dim) continue
            val text = measure.measure(s.title, TextStyle(if (s.page == on || s.main) c.strong else c.second, 11.5.sp, fontFamily = family), TextOverflow.Ellipsis, false, 1, Constraints(maxWidth = (116 * dp).toInt()))
            val box = Rect(Offset(p.x - text.size.width / 2f, p.y + maxOf(s.radius * k, 3 * dp) + 3 * dp), Size(text.size.width.toFloat(), text.size.height.toFloat()))
            if (taken.any { it.overlaps(box) }) continue
            taken += box.inflate(2 * dp)
            drawText(text, topLeft = box.topLeft, alpha = out.value)
        }
    }
}

/** Around a page, in its panel. */
@Composable
fun GraphPart(phone: Phone, page: PageState) {
    val nb = phone.notebook
    var depth by rememberSaveable { mutableIntStateOf(2) }
    var folders by rememberSaveable { mutableStateOf(false) }
    val look by produceState<GraphLook?>(null, page.id, page.edited, depth, folders, phone.edits) { value = withContext(phone.calls) { runCatching { nb?.graph(page.id, depth.toUByte(), folders, false, 1f) }.getOrNull() } ?: value }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) { Label(tr("views-graph-title")) }
        IconBtn("maximize-2", tr("mobile-graph-all"), size = 40.dp) { phone.go(Place.Graph) }
    }
    val g = look ?: return
    val near = g.spots.drop(1)
    GraphBoard(g, page.id, Modifier.fillMaxWidth().height(288.dp).clip(RoundedCornerShape(14.dp)).background(colors.sunken)) { s -> if (s != null && s.page != page.id) phone.go(Place.Page(s.page)) }
    Row(Modifier.padding(top = 10.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        Text(tr("views-graph-depth"), Modifier.weight(1f), colors.muted, style = MaterialTheme.typography.bodySmall)
        for (d in 1..3) Chip("$d", on = depth == d) { depth = d }
    }
    Row(Modifier.padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(tr("views-graph-folder-hier"), Modifier.weight(1f), colors.muted, style = MaterialTheme.typography.bodySmall)
        Toggle(folders, tr("views-graph-folder-hier")) { folders = it }
    }
    if (near.isEmpty()) return Text(tr("views-graph-no-connections"), Modifier.padding(2.dp, 12.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    if (g.total.toInt() > g.spots.size) Text(trOf("views-graph-showing", "shown" to g.spots.size, "total" to g.total), Modifier.padding(top = 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    for (s in near) Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable { phone.go(Place.Page(s.page)) }.heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically) {
        PageIcon(s.icon, 18.dp)
        Text(s.title, Modifier.weight(1f).padding(start = 8.dp), colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
        if (s.hop > 1u) Text("${s.hop}", color = colors.faint, style = MaterialTheme.typography.bodySmall)
    }
}

/** The whole notebook. */
@Composable
fun GraphScreen(phone: Phone) {
    val nb = phone.notebook ?: return
    var folders by rememberSaveable { mutableStateOf(true) }
    var alone by rememberSaveable { mutableStateOf(true) }
    var on by rememberSaveable { mutableStateOf<String?>(null) }
    var opts by rememberSaveable { mutableStateOf(false) }
    val look by produceState<GraphLook?>(null, folders, alone, phone.open, phone.done) { value = withContext(phone.calls) { runCatching { nb.graph(null, 0u, folders, alone, 1f) }.getOrNull() } ?: value }
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("chevron-left", tr("mobile-back")) { phone.goBack() }
            Text(tr("views-graph-title"), Modifier.weight(1f).padding(start = 4.dp), colors.second, style = MaterialTheme.typography.titleSmall)
            look?.let { Text(trOf("views-graph-n-pages", "count" to it.spots.size), Modifier.padding(end = 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
            IconBtn("sliders-horizontal", tr("mobile-graph-look")) { opts = true }
        }
        val g = look
        if (g != null && g.spots.isEmpty()) return@Column Column(Modifier.fillMaxSize().padding(32.dp), Arrangement.Center, Alignment.CenterHorizontally) {
            Text(tr("views-graph-no-links-title"), color = colors.strong, style = MaterialTheme.typography.titleMedium)
            Text(tr("views-graph-empty-desc"), Modifier.padding(top = 6.dp), colors.muted, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyMedium)
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (g != null) GraphBoard(g, on, Modifier.fillMaxSize(), true) { on = it?.page }
            val s = g?.spots?.firstOrNull { it.page == on }
            var last by remember { mutableStateOf<GraphSpot?>(null) }
            if (s != null) last = s
            Column(Modifier.align(Alignment.BottomCenter)) {
                AnimatedVisibility(s != null, enter = slideInVertically { it } + fadeIn(), exit = slideOutVertically { it } + fadeOut()) {
                    last?.let { p ->
                        val shape = RoundedCornerShape(16.dp)
                        Row(Modifier.padding(14.dp).fillMaxWidth().clip(shape).background(colors.raised).border(1.dp, colors.line, shape).padding(14.dp, 10.dp), verticalAlignment = Alignment.CenterVertically) {
                            PageIcon(p.icon, 22.dp)
                            Column(Modifier.weight(1f).padding(horizontal = 10.dp)) {
                                Text(p.title, color = colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                                Text(trOf("views-graph-n-links", "count" to p.links), color = colors.faint, style = MaterialTheme.typography.bodySmall)
                            }
                            Btn(tr("mobile-open-page")) { phone.go(Place.Page(p.page)) }
                        }
                    }
                }
            }
        }
    }
    if (opts) Sheet({ opts = false }) {
        @Composable fun row(id: String, now: Boolean, f: (Boolean) -> Unit) = Row(Modifier.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(tr(id), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyLarge)
            Toggle(now, tr(id), onChange = f)
        }
        row("views-graph-folder-hier", folders) { folders = it }
        row("views-graph-include-orphans", alone) { alone = it }
    }
}
