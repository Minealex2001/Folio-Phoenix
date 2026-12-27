package app.folio.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.withInfiniteAnimationFrameMillis
import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import java.time.LocalTime
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin

// The landscape of Home, the one of the desktop (`crates/ui/src/hero.rs`): the same land, the same colours mixed of Folio's
// own and the same sun, where the hour puts it. What changes there changes here.

val SCENES = listOf("hills", "mountains", "sea", "dunes")
val TINTS = listOf("accent", "hour", "forest", "coast", "ember", "lavender")

private const val WIDE = 1000f
private const val TALL = 220f
private const val MARGIN = 60f
private const val SEA = 134f
private const val TAU = (2 * PI).toFloat()

/** How far each layer wanders and how long it takes (s), the farthest first. */
private val DRIFT = listOf(14f to 95f, 22f to 75f, 30f to 60f, 36f to 48f)

/** Cubics, one after another: where it starts and then two controls and an end each. */
private val HILLS = listOf(
    floatArrayOf(0f, 150f, 120f, 96f, 230f, 140f, 360f, 112f, 490f, 84f, 620f, 60f, 760f, 104f, 900f, 148f, 930f, 120f, 1000f, 92f),
    floatArrayOf(0f, 176f, 150f, 130f, 290f, 182f, 440f, 148f, 590f, 114f, 720f, 110f, 1000f, 152f),
    floatArrayOf(0f, 190f, 180f, 168f, 320f, 204f, 520f, 178f, 720f, 152f, 800f, 156f, 1000f, 186f),
    floatArrayOf(0f, 208f, 200f, 190f, 420f, 220f, 620f, 202f, 820f, 184f, 880f, 192f, 1000f, 208f),
)

private val PEAKS = listOf(
    floatArrayOf(0f, 150f, 70f, 128f, 130f, 146f, 220f, 114f, 290f, 138f, 380f, 108f, 450f, 126f, 560f, 89f, 620f, 96f, 700f, 46f, 790f, 102f, 850f, 76f, 930f, 118f, 1000f, 98f),
    floatArrayOf(0f, 170f, 110f, 142f, 200f, 166f, 330f, 138f, 450f, 168f, 590f, 118f, 690f, 150f, 800f, 112f, 900f, 150f, 1000f, 130f),
    floatArrayOf(0f, 192f, 160f, 166f, 300f, 190f, 470f, 164f, 640f, 186f, 820f, 158f, 1000f, 184f),
)

/** Troughs and crests in turn; which come first is said apart. */
private val SAND = listOf(
    floatArrayOf(0f, 142f, 210f, 114f, 430f, 140f, 710f, 80f, 1000f, 134f),
    floatArrayOf(0f, 152f, 230f, 178f, 490f, 132f, 710f, 168f, 900f, 126f, 1000f, 146f),
    floatArrayOf(0f, 190f, 260f, 158f, 560f, 196f, 810f, 164f, 1000f, 190f),
)
private val CREST = booleanArrayOf(false, true, false)

/** The height of the hills at each x: finding it is dear and they do not change. */
private val HILL by lazy {
    HILLS.map { h ->
        FloatArray(1001) { i ->
            val x = i.toFloat()
            var s = 0
            while (s + 8 < h.size - 1 && x > h[s + 6]) s += 6
            fun at(t: Float, k: Int): Float { val u = 1 - t; return u * u * u * h[s + k] + 3 * u * u * t * h[s + 2 + k] + 3 * u * t * t * h[s + 4 + k] + t * t * t * h[s + 6 + k] }
            var lo = 0f
            var hi = 1f
            repeat(16) { val mid = (lo + hi) / 2; if (at(mid, 0) < x) lo = mid else hi = mid }
            at((lo + hi) / 2, 1)
        }
    }
}

private fun hill(layer: Int, x: Float): Float { val i = x.toInt().coerceIn(0, 999); val h = HILL[layer]; return h[i] + (h[i + 1] - h[i]) * (x - i) }

/** Height of `layer` at `x`, downwards. [time] only moves water. */
private fun ridge(scene: String, layer: Int, at: Float, time: Float): Float {
    val x = if (scene == "sea") at else at.coerceIn(0f, WIDE)
    fun bump(c: Float, w: Float) = exp(-((x - c) / w).pow(2))
    if (scene == "sea") return when (layer) {
        0 -> SEA - 36 * bump(820f, 105f) - 13 * bump(640f, 70f)
        1 -> SEA
        2 -> 160 + 3 * sin(x / 60 + time * .5f) + 1.5f * sin(x / 23 - time * .4f)
        else -> 188 + 4.5f * sin(x / 85 - time * .35f) + 2 * sin(x / 34 + time * .55f)
    }
    if (layer == 3 || (scene != "mountains" && scene != "dunes")) return hill(layer, x)
    val p = if (scene == "mountains") PEAKS[layer] else SAND[layer]
    var i = 0
    while (i + 4 < p.size && x > p[i + 2]) i += 2
    val u = (x - p[i]) / (p[i + 2] - p[i])
    val k = if (scene == "mountains") u else if ((i / 2 % 2 == 0) != CREST[layer]) u.pow(1.6f) else 1 - (1 - u).pow(2.1f)
    return p[i + 1] + (p[i + 3] - p[i + 1]) * k
}

/** How much of night, dawn, day and dusk there is. */
private fun phases(hour: Float): FloatArray {
    val at = floatArrayOf(0f, 5.5f, 7.5f, 9.5f, 17f, 19.3f, 21.5f, 24f)
    val of = intArrayOf(0, 0, 1, 2, 2, 3, 0, 0)
    val h = hour.mod(24f)
    var i = 0
    while (i < at.size - 2 && h > at[i + 1]) i++
    val u = (h - at[i]) / (at[i + 1] - at[i])
    return FloatArray(4).also { it[of[i]] += 1 - u; it[of[i + 1]] += u }
}

/** `k` of [a] over [b], as the desktop mixes them. */
private fun mix(a: Color, b: Color, k: Float) = Color(a.red * k + b.red * (1 - k), a.green * k + b.green * (1 - k), a.blue * k + b.blue * (1 - k))

private fun weigh(c: List<Color>, w: FloatArray): Color {
    fun of(f: (Color) -> Float) = c.indices.sumOf { (f(c[it]) * w[it]).toDouble() }.toFloat().coerceIn(0f, 1f)
    return Color(of { it.red }, of { it.green }, of { it.blue })
}

private class Lights(val top: Color, val low: Color, val land: List<Color>, val sun: Color, val moon: Color, val snow: Color, val cloud: Color, val star: Color)

private fun lights(c: Colors, tint: String, hour: Float): Lights {
    val dark = c.content.red < .5f
    val w = phases(hour)
    fun half(a: Color, b: Color) = mix(a, b, .5f)
    val window = if (c.content == Color.Black) Color.Black else if (dark) Color(0xFF111210) else Color(0xFFE9E8E1)
    val blue = if (dark) Color(0xFF8FB6D9) else Color(0xFF2F6F9F)
    val amber = if (dark) Color(0xFFD9A066) else Color(0xFFA86A1C)
    val red = if (dark) Color(0xFFE5735F) else Color(0xFFC2412D)
    val green = if (dark) Color(0xFFA9C06A) else Color(0xFF5F7A2E)
    val violet = if (dark) Color(0xFFB9A5E6) else Color(0xFF6B53B5)
    val (far, near) = when (tint) {
        "hour" -> weigh(listOf(half(blue, violet), half(amber, red), blue, half(red, violet)), w) to weigh(listOf(blue, half(green, amber), green, violet), w)
        "forest" -> mix(green, blue, .65f) to green
        "coast" -> blue to mix(green, blue, .65f)
        "ember" -> red to amber
        "lavender" -> violet to mix(blue, violet, .65f)
        else -> c.accent to c.accent
    }
    fun over(x: Color, k: Float) = mix(x, c.content, k)
    val (night, _, day) = w.toList()
    val heat = if (tint == "hour") 1.5f else 1f
    val low = over(far, if (dark) .22f else .2f)
    val top = if (dark) listOf(mix(half(blue, far), window, .09f), over(half(violet, far), .12f), over(far, .06f), over(half(violet, far), .15f))
    else listOf(over(half(blue, far), .36f), over(half(violet, far), .16f), over(far, .09f), over(half(violet, far), .24f))
    val bottom = listOf(over(half(blue, far), if (dark) .17f else .24f), mix(half(amber, red), low, .16f * heat), over(far, if (dark) .24f else .22f), mix(red, low, .18f * heat))
    val amount = if (dark) listOf(.32f, .19f, .11f, .055f).map { it * (1 - .2f * night) } else listOf(.36f, .52f, .71f, .90f)
    val land = List(4) { over(mix(near, far, it / 3f), amount[it]) }
    val sun = if (dark) mix(half(c.accent, amber), c.strong, .5f) else mix(amber, c.surface, .07f)
    return Lights(
        weigh(top, w), weigh(bottom, w), land,
        mix(half(amber, red), sun, .35f * (1 - day - night).coerceIn(0f, 1f)),
        if (dark) mix(c.accent, c.strong, .10f) else c.surface,
        if (dark) mix(c.strong, land[0], .42f) else mix(c.surface, land[0], .8f),
        if (dark) c.strong.copy(alpha = .02f + .05f * (1 - night)) else c.surface.copy(alpha = .15f + .35f * (1 - night)),
        (if (dark) c.strong else c.surface).copy(alpha = night * if (dark) .85f else 1f),
    )
}

/** Always the same number for the same [n], from 0 to 1. */
private fun noise(n: Int): Float { val x = sin(n * 127.1f + 311.7f) * 43758.547f; return x - kotlin.math.floor(x) }

private fun DrawScope.scene(l: Lights, scene: String, hour: Float, time: Float, up: Float, small: Boolean) {
    val (w, h) = size.width to size.height
    val k = max(w / if (small) 420f else WIDE, h / TALL)
    // Where the land is the highest, at the right.
    val left = (if (small) 640f else 560f) - w / k / 2
    fun y(v: Float) = h - (TALL - v) * k
    drawRect(Brush.verticalGradient(listOf(l.top, l.low)))
    val moon = hour.mod(24f).let { it < 7 || it >= 20 }
    val along = if (moon) (hour - 20).mod(24f) / 11 else (hour - 7) / 13
    val arc = sin(along * PI.toFloat())
    val body = if (small) Offset((520 + along * 240 - left) * k, y(if (moon) 84 - arc * 34 else 118 - arc * 70)) else Offset(w * .68f + (w * .27f - 12.dp.toPx()) * along, y((if (moon) 84 - arc * 34 else 118 - arc * 60) + 80 * (1 - up)))
    val color = if (moon) l.moon else l.sun
    if (l.star.alpha > .02f) for (n in 0 until if (small) 8 else 30) {
        val at = Offset(noise(n * 5) * w, (6 + noise(n * 5 + 1) * 104) * k)
        // Not behind the words.
        if (!small && at.x < w * .64f && at.y < h * .62f) continue
        val beat = .5f + .5f * sin(time * (.5f + noise(n * 5 + 2) * 1.1f) + noise(n * 5 + 3) * TAU)
        drawCircle(l.star.copy(alpha = l.star.alpha * (.2f + .8f * beat) * up), (.6f + noise(n * 5 + 4) * .6f).dp.toPx(), at)
    }
    drawCircle(color.copy(alpha = .85f * up), (if (moon) 17f else 24f) * k, body)
    if (l.cloud.alpha > .02f) for ((x0, v, by, speed) in listOf(listOf(330f, 34f, .8f, 2.6f), listOf(640f, 58f, 1.15f, 3.6f), listOf(930f, 26f, .7f, 2f))) {
        val x = ((x0 + time * speed + 120).mod(WIDE + 240) - 120 - left) * k
        val s = by * k
        val p = Path().apply {
            for ((c, r) in listOf(-38f to 13f, -12f to 22f, 16f to 17f, 40f to 10f)) addArc(Rect(Offset(x + c * s, v * k), r * s), 180f, 180f)
        }
        drawPath(p, l.cloud.copy(alpha = l.cloud.alpha * up))
    }
    val step = 3.dp.toPx()
    for (layer in 0..3) {
        val moved = if (scene == "sea") 0f else DRIFT[layer].let { (far, long) -> far * sin(time * TAU / long) }
        val rise = ((up * 1.45f - layer * .15f).coerceIn(0f, 1f)).let { 1 - (1 - it).pow(3) }
        val drop = 70 * (1 - rise)
        fun land(px: Float) = MARGIN + (left + px / k) * (WIDE - 2 * MARGIN) / WIDE + moved
        // A sharp corner has to be drawn exactly where it is.
        val marks = when { layer == 3 -> null; scene == "mountains" -> PEAKS[layer]; scene == "dunes" -> SAND[layer]; else -> null }
        val xs = ArrayList<Float>()
        var x = 0f
        while (x < w + step) { xs += x; x += step }
        marks?.let { m -> for (i in m.indices step 2) (((m[i] - moved - MARGIN) * WIDE / (WIDE - 2 * MARGIN) - left) * k).let { if (it > 0 && it < w) xs += it }; xs.sort() }
        fun shape(upper: (Float) -> Float, lower: (Float) -> Float) = Path().apply {
            moveTo(0f, upper(0f))
            for (q in xs) lineTo(q, upper(q))
            for (q in xs.asReversed()) lineTo(q, lower(q))
            close()
        }
        val top = { q: Float -> y(ridge(scene, layer, land(q), time) + drop) }
        drawPath(shape(top) { h }, l.land[layer])
        if (scene == "mountains" && layer == 0) {
            val line = { q: Float -> val u = land(q) / 15; y(80 + 7 * abs(2 * (u - kotlin.math.floor(u)) - 1) + drop) }
            drawPath(shape({ minOf(top(it), line(it)) }, line), l.snow)
        }
        if (scene == "sea" && layer == 1) for (i in 0..6) {
            val wide = (9 + i * 4) * (.75f + .25f * sin(time * (.9f + .13f * i) + i * 1.7f)) * k
            drawRoundRect(color.copy(alpha = (.34f - .035f * i) * up), Offset(body.x - wide + 3 * sin(time * .5f + i) * k, y(SEA + 3 + i * 4.2f)), Size(wide * 2, 1.4f * k), CornerRadius(.7f * k))
        }
    }
}

/** [small]: a still thumbnail, to choose it. */
@Composable
fun Landscape(scene: String, tint: String, modifier: Modifier = Modifier, moving: Boolean = false, small: Boolean = false) {
    val c = colors
    val go = moving && !small && !still()
    val hour = remember { mutableFloatStateOf(now()) }
    val time = remember { mutableFloatStateOf(0f) }
    var seen by remember { mutableStateOf(true) }
    val enter = remember { Animatable(if (small) 1f else 0f) }
    val rest = still()
    LaunchedEffect(Unit) { if (rest) enter.snapTo(1f) else enter.animateTo(1f, tween(1100, easing = FastOutSlowInEasing)) }
    LaunchedEffect(go, seen) {
        var last = -1L
        while (seen) withInfiniteAnimationFrameMillis { ms ->
            if (last < 0) last = ms
            // Twenty times a second are enough for something this slow.
            if (ms - last >= 50) {
                if (go) time.floatValue += minOf(ms - last, 200L) / 1000f
                if (abs(now() - hour.floatValue) > .05f) hour.floatValue = now()
                last = ms
            }
        }
    }
    val shade = remember(c, tint, hour.floatValue) { lights(c, tint, hour.floatValue) }
    Canvas(modifier.onGloballyPositioned { seen = it.boundsInWindow().height > 0 }) { scene(shade, scene, hour.floatValue, time.floatValue, enter.value, small) }
}

/** For the pictures of the tests, which have to be the same at any hour. */
var forcedHour: Float? = null
private fun now(): Float = forcedHour ?: LocalTime.now().let { it.hour + it.minute / 60f }

/** A picture of the person's in its place, with a veil under the words. [framing]: which part is seen, from its top (0) to its bottom (1). */
@Composable
fun Framed(b: ImageBitmap, framing: Float, modifier: Modifier) {
    val base = colors.content
    val dark = base.red < .5f
    Canvas(modifier) {
        val k = max(size.width / b.width, size.height / b.height)
        val (w, h) = b.width * k to b.height * k
        drawImage(b, dstOffset = IntOffset(((size.width - w) / 2).roundToInt(), ((size.height - h) * framing).roundToInt()), dstSize = IntSize(w.roundToInt(), h.roundToInt()))
        drawRect(Brush.horizontalGradient(.6f to base.copy(alpha = if (dark) .68f else .66f), 1f to base.copy(alpha = if (dark) .12f else .06f)))
    }
}
