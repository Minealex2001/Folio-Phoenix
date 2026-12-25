package app.folio.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.Dp
import kotlinx.coroutines.delay
import kotlin.random.Random

// Quill, line by line the one of `crates/ui/src/mascot/render.rs`: change it there and here.
private fun path(d: String): Path = PathParser().parsePathString(d).toPath()
private val leafPath by lazy { path("M116 70 C110 44 128 22 172 12 C170 34 160 56 142 66 L148 74 C140 76 128 78 116 70 Z") }
private val ribPath by lazy { path("M120 68 C130 52 144 38 158 28") }
private val bodyPath by lazy { path("M98 52 C126 52 146 68 156 90 C168 114 178 132 176 150 C173 172 148 181 99 181 C52 181 27 172 24 150 C22 128 37 100 52 78 C63 62 78 52 98 52 Z") }
private val browPath by lazy { path("M79 92 C83 86 91 85 98 89") }
private val browRight by lazy { path("M106 100 C110 94 118 93 125 97") }
private val mouthPath by lazy { path("M92 131 C94 141 106 146 113 138 C106 139 98 137 92 131 Z") }

private val ink = Color(0xFF1C1C19)
private val skin = Color(0xFFFBF8F5)
private val green = Color(0xFF95A866)

private fun DrawScope.line(p: Path, w: Float) = drawPath(p, ink, style = Stroke(w, cap = StrokeCap.Round, join = StrokeJoin.Round))

/** He breathes and blinks; while he [thinks] he sways and looks up. Still when the phone asks for no motion. */
@Composable
fun Mascot(size: Dp, modifier: Modifier = Modifier, thinks: Boolean = false) {
    val still = still()
    val blink = remember { Animatable(1f) }
    if (!still) LaunchedEffect(Unit) {
        while (true) {
            delay(Random.nextLong(2400, 6000))
            blink.animateTo(0.08f, tween(70))
            blink.animateTo(1f, tween(120))
        }
    }
    val move = rememberInfiniteTransition(label = "quill")
    val breath by move.animateFloat(0f, 1f, infiniteRepeatable(tween(if (thinks) 620 else 1900), RepeatMode.Reverse), label = "breath")
    val up by animateFloatAsState(if (thinks) 1f else 0f, spring(Spring.DampingRatioMediumBouncy, Spring.StiffnessLow), label = "up")
    Canvas(modifier.size(size)) {
        val b = if (still) 0.5f else breath
        // Drawn over a 200 by 200 box with a little air for the leaf.
        val k = this.size.minDimension / 196f
        withTransform({ scale(k, k, Offset.Zero); translate(-2f, 6f) }) {
            withTransform({ rotate((b - 0.5f) * 5f * up, Offset(100f, 181f)); scale(1f + 0.012f * (1 - b), 0.985f + 0.03f * b, Offset(100f, 181f)) }) {
                rotate((b - 0.5f) * (4f + 10f * up), Offset(118f, 68f)) {
                    scale(1.3f, Offset(118f, 68f)) {
                        drawPath(leafPath, green)
                        line(leafPath, 7f)
                        line(ribPath, 4f)
                    }
                }
                drawPath(bodyPath, skin)
                line(bodyPath, 7f)
                translate(0f, -5f * up) {
                    line(browPath, 4.5f)
                    line(browRight, 4.5f)
                }
                translate(3f * up, -5f * up) {
                    for ((x, y) in listOf(88f to 110f, 112f to 118f)) rotate(18f, Offset(x, y)) {
                        val h = 12f * blink.value
                        drawOval(ink, Offset(x - 6f, y - h), Size(12f, 2 * h))
                    }
                    drawPath(mouthPath, ink)
                }
            }
        }
    }
}
