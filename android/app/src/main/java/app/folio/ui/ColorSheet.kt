package app.folio.ui

import android.graphics.Color as Argb
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.folio.core.tr

internal fun hex(argb: Int) = "#%06X".format(argb and 0xFFFFFF)
internal fun paint(hex: String) = runCatching { Color(Argb.parseColor(hex)) }.getOrNull()

/** Seven in a row: from red to violet, and the greys. */
private val PALETTES = listOf(
    "mobile-canvas-vivid" to listOf("#E53935", "#FB8C00", "#FDD835", "#43A047", "#00ACC1", "#1E88E5", "#8E24AA"),
    "mobile-canvas-pastel" to listOf("#F8A5A5", "#FFCC80", "#FFF59D", "#A5D6A7", "#80DEEA", "#90CAF9", "#CE93D8"),
    "mobile-canvas-earth" to listOf("#8D4B32", "#C2703D", "#D9A441", "#7A8B4F", "#4F7A6B", "#3F5F7F", "#6E4A6E"),
    "mobile-canvas-greys" to listOf("#000000", "#37474F", "#607D8B", "#90A4AE", "#BDBDBD", "#E0E0E0", "#FFFFFF"),
)

/** Palettes, those used last, and any colour at all. */
@Composable
fun ColorSheet(first: String, last: List<String>, onClose: () -> Unit, onPick: (String) -> Unit) {
    var own by remember { mutableIntStateOf(if (last.isEmpty()) 0 else 1) }
    val start = remember { FloatArray(3).also { Argb.colorToHSV(runCatching { Argb.parseColor(first) }.getOrDefault(Argb.BLACK), it) } }
    var hue by remember { mutableStateOf(start[0]) }
    var full by remember { mutableStateOf(if (start[2] == 0f) .7f else start[1]) }
    var light by remember { mutableStateOf(if (start[2] == 0f) .85f else start[2]) }
    val now = hex(Argb.HSVToColor(floatArrayOf(hue, full, light)))
    var said by remember { mutableStateOf<String?>(null) }
    @Composable fun row(l: List<String>) = Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
        for (c in l) Box(Modifier.size(44.dp).clip(CircleShape).clickable(role = Role.Button) { onPick(c); onClose() }.semantics { contentDescription = c }.padding(5.dp).clip(CircleShape).background(paint(c) ?: Color.Black).border(1.dp, colors.lineStrong, CircleShape))
        repeat(7 - l.size) { Spacer(Modifier.size(44.dp)) }
    }
    Sheet(onClose) {
        Choose(listOf(tr("mobile-canvas-palettes"), tr("mobile-canvas-custom")), if (own == 2) 1 else 0) { own = if (it == 1) 2 else 1 }
        if (own != 2) {
            if (last.isNotEmpty()) { Heading(tr("mobile-canvas-recent")); row(last.take(7)) }
            for ((name, l) in PALETTES) { Heading(tr(name)); row(l) }
        } else {
            Spacer(Modifier.height(14.dp))
            val shape = RoundedCornerShape(14.dp)
            val square = tr("mobile-canvas-shade")
            Canvas(Modifier.fillMaxWidth().aspectRatio(1.7f).clip(shape).semantics { contentDescription = square }.touched { x, y -> full = x; light = 1 - y; said = null }) {
                drawRect(Brush.horizontalGradient(listOf(Color.White, Color.hsv(hue, 1f, 1f))))
                drawRect(Brush.verticalGradient(listOf(Color.Transparent, Color.Black)))
                ring(Offset(full * size.width, (1 - light) * size.height), 11.dp.toPx())
            }
            Spacer(Modifier.height(14.dp))
            val tone = tr("mobile-canvas-tone")
            Canvas(Modifier.fillMaxWidth().height(30.dp).clip(CircleShape).semantics { contentDescription = tone }.touched { x, _ -> hue = (x * 360).coerceAtMost(359.9f); said = null }) {
                drawRect(Brush.horizontalGradient((0..6).map { Color.hsv(it * 60f % 360, 1f, 1f) }))
                ring(Offset((hue / 360 * size.width).coerceIn(15.dp.toPx(), size.width - 15.dp.toPx()), size.height / 2), 11.dp.toPx())
            }
            Spacer(Modifier.height(14.dp))
            Row(verticalAlignment = Alignment.Bottom) {
                Box(Modifier.size(50.dp).clip(RoundedCornerShape(12.dp)).background(paint(now)!!).border(1.dp, colors.lineStrong, RoundedCornerShape(12.dp)))
                Spacer(Modifier.width(10.dp))
                Field(said ?: now, tr("mobile-canvas-code"), Modifier.weight(1f)) { v ->
                    said = v
                    if (Regex("#?[0-9a-fA-F]{6}").matches(v)) FloatArray(3).let { h ->
                        Argb.colorToHSV(Argb.parseColor("#" + v.removePrefix("#")), h)
                        hue = h[0]; full = h[1]; light = h[2]
                    }
                }
                Spacer(Modifier.width(10.dp))
                Btn(tr("mobile-done")) { onPick(now); onClose() }
            }
        }
    }
}

/** Where it is touched, from 0 to 1. */
private fun Modifier.touched(f: (Float, Float) -> Unit) = pointerInput(Unit) {
    awaitEachGesture {
        fun say(p: Offset) = f((p.x / size.width).coerceIn(0f, 1f), (p.y / size.height).coerceIn(0f, 1f))
        val d = awaitFirstDown()
        d.consume()
        say(d.position)
        drag(d.id) { it.consume(); say(it.position) }
    }
}

private fun androidx.compose.ui.graphics.drawscope.DrawScope.ring(at: Offset, r: Float) {
    drawCircle(Color.Black.copy(alpha = .4f), r + 1.dp.toPx(), at, style = Stroke(4.dp.toPx()))
    drawCircle(Color.White, r, at, style = Stroke(3.dp.toPx()))
}
