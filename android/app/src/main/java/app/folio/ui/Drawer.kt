package app.folio.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import app.folio.core.tr
import kotlinx.coroutines.launch

/**
 * What is at the left, pulled from anywhere and not only from the edge, which Android keeps for going back. Material's own
 * never hears the finger where something else slides sideways, even when that has nowhere to go.
 */
@Composable
fun Drawer(open: Boolean, onOpen: (Boolean) -> Unit, can: Boolean, side: @Composable () -> Unit, content: @Composable () -> Unit) = BoxWithConstraints(Modifier.fillMaxSize()) {
    val scope = rememberCoroutineScope()
    val still = still()
    val wide = minOf(330.dp, maxWidth * .86f)
    val whole = with(LocalDensity.current) { wide.toPx() }
    val at = remember { Animatable(if (open) 1f else 0f) }
    val now by rememberUpdatedState(open)
    val may by rememberUpdatedState(can)
    val say by rememberUpdatedState(onOpen)
    fun to(v: Boolean) = scope.launch { if (still) at.snapTo(if (v) 1f else 0f) else at.animateTo(if (v) 1f else 0f, spring(dampingRatio = .95f, stiffness = Spring.StiffnessMediumLow)) }
    LaunchedEffect(open) { to(open) }
    fun pull(by: Float) { scope.launch { at.snapTo((at.value + by / whole).coerceIn(0f, 1f)) } }
    // Let go: where it was going, or where it was nearer to.
    fun rest(speed: Float) {
        val v = if (kotlin.math.abs(speed) > 900f) speed > 0 else at.value > if (now) .7f else .3f
        if (v != now) say(v) else to(v)
    }
    val sideways = remember(whole) {
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                if (now || at.value <= 0f || available.x >= 0f || source != NestedScrollSource.UserInput) return Offset.Zero
                pull(available.x)
                return Offset(available.x, 0f)
            }

            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (!may || now || available.x <= 0f || source != NestedScrollSource.UserInput) return Offset.Zero
                pull(available.x)
                return Offset(available.x, 0f)
            }

            override suspend fun onPreFling(available: Velocity): Velocity {
                if (now || at.value <= 0f) return Velocity.Zero
                rest(available.x)
                return available
            }
        }
    }
    // Where nothing slides sideways by itself.
    fun Modifier.slid() = pointerInput(whole) {
        val speed = VelocityTracker()
        var mine = false
        detectHorizontalDragGestures(
            { mine = false; speed.resetTracking() },
            { if (mine) rest(speed.calculateVelocity().x) },
            { if (mine) rest(0f) },
        ) { c, x ->
            speed.addPosition(c.uptimeMillis, c.position)
            if (!mine) mine = now || (may && x > 0)
            if (mine) { c.consume(); pull(x) }
        }
    }
    Box(Modifier.fillMaxSize().nestedScroll(sideways).slid()) {
        content()
        // Android leaves 200 dp of each edge to the app at most: at the height of the thumb. The rest of it goes back.
        if (can && !open) Box(Modifier.align(Alignment.CenterStart).size(28.dp, 200.dp).systemGestureExclusion())
    }
    val shown = at.value > 0f
    if (shown) Box(Modifier.fillMaxSize().graphicsLayer { alpha = at.value }.background(Color.Black.copy(alpha = .55f)).slid().pointerInput(Unit) { detectTapGestures { say(false) } }.semantics { contentDescription = tr("mobile-close"); onClick { say(false); true } })
    // It is always there, with its place in the list, but not on the screen.
    Box(
        Modifier.layout { m, c -> val p = m.measure(c); layout(p.width, p.height) { if (shown) p.place(((at.value - 1f) * whole).toInt(), 0) } }
            .width(wide).fillMaxHeight().background(colors.chrome).slid().pointerInput(Unit) { detectTapGestures { } }.statusBarsPadding().navigationBarsPadding(),
    ) { side() }
}
