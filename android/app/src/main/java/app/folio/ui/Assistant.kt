package app.folio.ui

import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.RadialGradient
import android.graphics.Shader
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.withInfiniteAnimationFrameNanos
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.folio.Assistant
import app.folio.Deed
import app.folio.Letter
import app.folio.Mouth
import app.folio.Phone
import app.folio.Place
import app.folio.Seen
import app.folio.Way
import app.folio.core.City
import app.folio.core.QuillWeb
import app.folio.core.ShutWhy
import app.folio.core.Via
import app.folio.core.tr
import app.folio.core.weatherCities
import app.folio.core.weatherChoice
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.sin

// The window of the assistant, as in crates/ui/mockup/asistente/index.html: a bar that only grows to answer.

private val Out = CubicBezierEasing(.16f, 1f, .3f, 1f)
private val Spring = CubicBezierEasing(.3f, 1.35f, .45f, 1f)
private val BAR = 66.dp
/** How far down it has to be pulled to go, in dp. */
private const val DOWN = 84f
/** What the bar and its body leave at each side. */
private val EDGE = 10.dp

enum class Mode { Rest, Listen, Think, Speak }

/** What Quill does while this is seen. */
private class Act(val pose: Pose, val prop: Prop? = null, val badge: String? = null)

private fun Assistant.mode() = when (val s = seen) {
    Seen.Listening -> Mode.Listen
    is Seen.Thinking -> Mode.Think
    Seen.Answer -> if (mouth.on && !turn?.text.isNullOrEmpty()) Mode.Speak else if (talk.busy && !tall(s)) Mode.Think else Mode.Rest
    else -> Mode.Rest
}

private fun Assistant.act(): Act = when (val s = seen) {
    Seen.Idle -> Act(Pose.Idle)
    Seen.Listening -> Act(Pose.Listen)
    Seen.Typing, is Seen.Towns -> Act(Pose.Write, Prop.Pencil)
    is Seen.Thinking -> Act(Pose.Think, s.prop)
    Seen.Answer -> {
        val t = turn
        val step = t?.steps?.lastOrNull()?.kind
        when {
            t?.trouble != null -> Act(Pose.Fail)
            t?.card != null -> Act(Pose.Ask)
            mouth.on && !t?.text.isNullOrEmpty() -> Act(Pose.Speak)
            talk.busy -> when (step) {
                "web-search", "web-read" -> Act(Pose.Search)
                "notes", "memory" -> Act(Pose.Think, Prop.Book)
                "calendar" -> Act(Pose.Think, Prop.Calendar)
                "tasks" -> Act(Pose.Think, Prop.Check)
                else -> Act(if (t?.text.isNullOrEmpty()) Pose.Think else Pose.Speak)
            }
            else -> Act(Pose.Idle)
        }
    }
    is Seen.Done -> Act(Pose.Done, s.prop, s.icon)
    is Seen.Several -> Act(Pose.Done, s.rows.firstOrNull()?.prop)
    is Seen.Sure -> Act(Pose.Call, Prop.Phone)
    is Seen.Asks -> Act(Pose.Ask, s.prop)
    is Seen.Draft -> Act(Pose.Ask, Prop.Plane)
    is Seen.Locked -> Act(Pose.Sleep)
    is Seen.Failed -> Act(Pose.Fail)
}

/** What moves by itself: Quill, the light below, which follows who speaks, and the ring. */
class Life {
    val rig = Rig()
    var level = .05f
        private set
    private var t = 0f
    private var pace = .7f
    /** Where the ring is. */
    var turn = 0f
        private set

    fun step(dt: Float, mode: Mode, mic: Float) {
        shine(dt, mode, mic)
        rig.step(dt, level)
    }

    /** With no movement. */
    fun settle(mode: Mode) { level = if (mode == Mode.Rest) .05f else .4f; rig.settle() }

    private fun shine(dt: Float, mode: Mode, mic: Float) {
        t += dt
        turn = (turn + dt * if (mode == Mode.Think) 240 else 72) % 360
        pace = if (mode == Mode.Think) 2.1f else .7f
        val aim = when (mode) { Mode.Listen -> .25f + .75f * mic; Mode.Speak -> .35f + .4f * abs(sin(t * 6.4f) * cos(t * 1.7f)); Mode.Think -> .4f; Mode.Rest -> .05f }
        level += (aim - level) * (1 - exp(-dt * 9f))
    }

    private var of: Hues? = null
    private val lights = arrayOfNulls<RadialGradient>(4)
    private val paint = Paint().apply { xfermode = PorterDuffXfermode(PorterDuff.Mode.ADD) }
    private val m = Matrix()

    /** Four lights that come and go along the edge below, over [w] by [h]. [k]: a dp. */
    fun draw(c: android.graphics.Canvas, hues: Hues, w: Float, h: Float, k: Float) {
        if (of !== hues) {
            of = hues
            // The middle of each is a third of its heart.
            for (i in 0..3) { val v = intArrayOf(hues.a, hues.c, hues.d, hues.b)[i]; lights[i] = RadialGradient(0f, 0f, 1f, intArrayOf(v, (v and 0xFFFFFF) or (0x62 shl 24), v and 0xFFFFFF), floatArrayOf(0f, .5f, 1f), Shader.TileMode.CLAMP) }
        }
        val r = (165 + 125 * level) * k
        paint.alpha = (255 * (.24f + .47f * level)).toInt()
        for (i in 0..3) {
            val off = OFF[i]
            m.setScale(r, r)
            m.postTranslate(w * (AT[i] + .2f * sin(t * pace + off)), h - (10 + 18 * level * sin(t * 1.9f + off)) * k)
            lights[i]!!.setLocalMatrix(m)
            paint.shader = lights[i]
            c.drawRect(0f, 0f, w, h, paint)
        }
    }

    private companion object {
        val AT = floatArrayOf(.2f, .42f, .62f, .84f)
        val OFF = floatArrayOf(0f, 1.7f, 3.1f, 4.6f)
    }
}

/** Comes in from a little below, each after the one before. */
private fun Modifier.enter(turn: Int = 0) = composed {
    if (still()) return@composed this
    val a = remember { Animatable(0f) }
    LaunchedEffect(Unit) { delay(turn * 55L); a.animateTo(1f, tween(420, easing = Out)) }
    graphicsLayer { alpha = a.value; translationY = (1 - a.value) * 10.dp.toPx() }
}

/** The screen stays on while there is something going on or to read, and never for ever. */
@Composable
private fun Stays(a: Assistant) {
    val v = LocalView.current
    val long = a.lit()
    LaunchedEffect(a.seen, a.kept, a.words, a.turn?.text?.length, a.nudges, a.mouth.on, long) {
        v.keepScreenOn = long > 0
        delay(long)
        v.keepScreenOn = false
    }
    DisposableEffect(v) { onDispose { v.keepScreenOn = false } }
}

/** At the bottom, over whatever there was. A touch outside closes it, or tells it to if there is something there (`Assistant.outside`). */
@Composable
fun AssistantWindow(a: Assistant, life: Life = remember { Life() }) {
    val still = still()
    val scope = rememberCoroutineScope()
    val rig = life.rig
    val accent = colors.accent
    val name = a.app.likes.accent
    val hues = remember(name, accent) { Hues.of(name, accent) }
    val mode by remember(a) { derivedStateOf { a.mode() } }
    val now by rememberUpdatedState(mode)
    Lives(life, still, a) { now }
    Gestures(a, rig, still)
    Stays(a)
    LaunchedEffect(a) { a.arrived() }
    val nudge = remember { Animatable(0f) }
    LaunchedEffect(a.nudges) {
        if (a.nudges == 0 || still) return@LaunchedEffect
        rig.poke()
        for (to in listOf(1f, -.7f, .4f, 0f)) nudge.animateTo(to, tween(75))
    }
    val there = remember { Animatable(if (still) 1f else 0f) }
    LaunchedEffect(Unit) { there.animateTo(1f, tween(500, easing = Spring)) }
    val lit by animateFloatAsState(if (there.targetValue > 0f || there.value > 0f) 1f else 0f, if (still) snap() else tween(350), label = "lit")
    val dark = if (a.locked) Brush.verticalGradient(listOf(Color(0x88000000), Color(0x88000000))) else Brush.verticalGradient(.45f to Color.Transparent, 1f to Color(0x77000000))
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth
        val high = maxHeight
        Box(Modifier.fillMaxSize().graphicsLayer { alpha = lit }.background(dark)
            .pointerInput(a) { detectTapGestures { a.outside() } }.semantics { onClick(tr("mobile-close")) { a.close(); true } })
        val insets = WindowInsets.ime.union(WindowInsets.navigationBars)
        val below = with(LocalDensity.current) { WindowInsets.ime.getBottom(this).toDp() }
        // On a wide screen, the light is as wide as what it is under, and ends softly.
        val span = minOf(wide, 760.dp)
        Canvas(Modifier.align(Alignment.BottomCenter).padding(bottom = below).width(span).height(420.dp).graphicsLayer { alpha = lit; compositingStrategy = CompositingStrategy.Offscreen }.then(if (wide <= 760.dp) Modifier else Modifier.drawWithContent {
            drawContent()
            drawRect(Brush.horizontalGradient(0f to Color.Transparent, .28f to Color.Black, .72f to Color.Black, 1f to Color.Transparent), blendMode = BlendMode.DstIn)
        })) {
            rig.tick
            drawIntoCanvas { life.draw(it.nativeCanvas, hues, size.width, size.height, 1.dp.toPx()) }
        }
        val room = high - WindowInsets.statusBars.asPaddingValues().calculateTopPadding() - insets.asPaddingValues().calculateBottomPadding() - EDGE - 24.dp
        val pull = remember { Animatable(0f) }
        val k = LocalDensity.current.density
        Box(Modifier.align(Alignment.BottomCenter).windowInsetsPadding(insets).padding(start = EDGE, end = EDGE, bottom = EDGE).widthIn(max = 560.dp).fillMaxWidth().graphicsLayer {
            alpha = (there.value * 2.5f).coerceIn(0f, 1f)
            translationY = (1 - there.value) * 130.dp.toPx() + pull.value
            translationX = nudge.value * 9.dp.toPx()
        }) {
            Pill(a, life, hues, mode, room, still, { there.value }) { d, over ->
                if (!over) scope.launch { pull.snapTo((pull.value + d).coerceAtLeast(-8 * k)) }
                else if (pull.value > DOWN * k) a.close() else scope.launch { pull.animateTo(0f, tween(300, easing = Out)) }
            }
            Face(a, rig, hues, still)
        }
    }
}

/** It moves while it is seen, and only then. */
@Composable
private fun Lives(life: Life, still: Boolean, a: Assistant, mode: () -> Mode) {
    if (still) return LaunchedEffect(mode(), a.seen) { life.settle(mode()) }
    val seen = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(Unit) {
        seen.repeatOnLifecycle(Lifecycle.State.STARTED) {
            var last = withInfiniteAnimationFrameNanos { it }
            while (true) withInfiniteAnimationFrameNanos {
                val dt = ((it - last) / 1e9f).coerceIn(0f, .05f)
                last = it
                life.step(dt, mode(), a.level)
            }
        }
    }
}

@Composable
private fun Gestures(a: Assistant, rig: Rig, still: Boolean) {
    val act = a.act()
    LaunchedEffect(a.seen, act.pose, act.prop) {
        rig.to(act.pose, act.pose == Pose.Done || act.pose == Pose.Fail)
        rig.take(act.prop)
        if (still) rig.settle()
        // Of several, he takes out one after the other.
        (a.seen as? Seen.Several)?.rows?.drop(1)?.forEach { delay(1900); rig.to(Pose.Done, true); rig.take(it.prop); if (still) rig.settle() }
    }
    LaunchedEffect(a.words.length) { if (a.seen == Seen.Typing) rig.typed(a.words.length) }
}

private fun Prop?.out() = this != null

/** Over the bar, and never cut by it. */
@Composable
private fun androidx.compose.foundation.layout.BoxScope.Face(a: Assistant, rig: Rig, hues: Hues, still: Boolean) {
    val act = a.act()
    val big by animateFloatAsState(if (act.prop.out()) 1.28f else 1f, if (still) snap() else tween(400, easing = Spring), label = "big")
    Box(Modifier.align(Alignment.BottomStart).padding(start = 9.dp, bottom = 9.dp).size(52.dp).graphicsLayer { scaleX = big; scaleY = big; transformOrigin = TransformOrigin(0f, 1f); clip = false }
        .clickable(remember { MutableInteractionSource() }, null, onClickLabel = tr("mobile-quill"), role = Role.Button) { if (!still) rig.poke() }) {
        Quill(rig, hues, Modifier.fillMaxSize())
        val badge = act.badge.takeIf { !act.prop.out() }
        var last by remember { mutableStateOf("check") }
        if (badge != null) last = badge
        val on by animateFloatAsState(if (badge != null) 1f else 0f, if (still) snap() else tween(350, 280, Spring), label = "badge")
        if (on > 0f) Box(Modifier.align(Alignment.BottomEnd).offset(3.dp, 2.dp).graphicsLayer { scaleX = on; scaleY = on }.size(28.dp).clip(CircleShape).background(colors.surface).padding(2.5.dp).clip(CircleShape).background(colors.accent), Alignment.Center) { Glyph(last, null, size = 13.dp, tint = colors.onAccent) }
    }
}

/** The bar, and over it what there is to read: as tall as that, up to half the screen, and to all of it if it is pulled. */
@Composable
private fun Pill(a: Assistant, life: Life, hues: Hues, mode: Mode, room: Dp, still: Boolean, there: () -> Float, pull: (Float, Boolean) -> Unit) {
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val body = a.body
    val card = body != null
    var full by remember { mutableStateOf(false) }
    if (!card && full) full = false
    var content by remember { mutableIntStateOf(0) }
    val want = with(density) { if (!card) BAR else minOf(content.toDp() + BAR, if (full) room else minOf(room, maxOf(room * .57f, 260.dp))).coerceAtLeast(BAR) }
    val high = remember { Animatable(BAR.value) }
    var held by remember { mutableStateOf(false) }
    LaunchedEffect(want, held) { if (!held) high.animateTo(want.value, if (still) snap() else tween(460, easing = Out)) }
    BackHandler(full) { full = false }
    var from by remember { mutableFloatStateOf(0f) }
    fun drag(px: Float) {
        held = true
        if (card) scope.launch { high.snapTo((high.value - px / density.density).coerceIn(BAR.value, room.value)) } else pull(px, false)
    }
    fun drop() {
        if (!held) return
        held = false
        if (!card) return pull(0f, true)
        val by = high.value - from
        // Closing what is being read takes more than a move of the hand.
        if (by > 40) full = true else if (full) { if (by < -60) full = false } else if (by < -maxOf(DOWN, from * .35f)) a.close()
    }
    val corner by animateDpAsState(if (card) 30.dp else 33.dp, label = "corner")
    val ring by animateFloatAsState(if (mode == Mode.Rest) 0f else 1f, if (still) snap() else tween(500), label = "ring")
    val (c1, c2, c3) = Triple(Color(hues.a), Color(hues.b), Color(hues.c))
    val c4 = Color(hues.d)
    val sweep = remember(hues) { Brush.sweepGradient(0f to c1.copy(alpha = 0f), .12f to c2, .24f to c1, .40f to c3.copy(alpha = .2f), .58f to c4, .72f to c1, .90f to c3.copy(alpha = 0f), 1f to c1.copy(alpha = 0f)) }
    val shape = RoundedCornerShape(corner)
    val scroll = rememberScrollState()
    // Pulled down from its first line, it is the window that comes down.
    val nested = remember(full) { object : NestedScrollConnection {
        override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset { if (held && available.y < 0 && source == NestedScrollSource.UserInput) { drag(available.y); return available }; return Offset.Zero }
        override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
            if (!full || available.y <= 0 || source != NestedScrollSource.UserInput) return Offset.Zero
            if (!held) from = high.value
            drag(available.y)
            return available
        }
        override suspend fun onPreFling(available: Velocity): Velocity { if (!held) return Velocity.Zero; drop(); return available }
    } }
    val line = colors.lineStrong
    Box(Modifier.fillMaxWidth().graphicsLayer { scaleX = .5f + .5f * there() }.height(high.value.dp).shadow(18.dp, shape).clip(shape).drawBehind {
        drawRect(line)
        if (ring > 0f) { life.rig.tick; rotate(life.turn) { drawCircle(sweep, size.maxDimension, alpha = ring) } }
    }.padding(1.5.dp).clip(RoundedCornerShape(corner - 1.5.dp)).background(colors.surface)
        .draggable(rememberDraggableState { drag(it) }, Orientation.Vertical, onDragStarted = { from = high.value }, onDragStopped = { drop() })
        .clickable(remember { MutableInteractionSource() }, null, enabled = false) {}
        .semantics { paneTitle = "Quill" }) {
        Column(Modifier.fillMaxSize()) {
            Box(Modifier.weight(1f).fillMaxWidth()) {
                if (body != null) Box(Modifier.nestedScroll(nested)) {
                    Column(Modifier.fillMaxWidth().verticalScroll(scroll, full).onSizeChanged { content = it.height }.padding(start = 20.dp, end = 20.dp, top = 30.dp).semantics { liveRegion = LiveRegionMode.Polite }) {
                        key(body, if (body == Seen.Answer) a.turn?.question else null) { Body(a, body, full) }
                    }
                    LaunchedEffect(body) { scroll.scrollTo(0) }
                    val surface = colors.surface
                    Box(Modifier.fillMaxWidth().height(22.dp).background(Brush.verticalGradient(.7f to surface, 1f to surface.copy(alpha = 0f))).clickable(remember { MutableInteractionSource() }, null, onClickLabel = tr(if (full) "assist-smaller" else "assist-larger"), role = Role.Button) { full = !full }, Alignment.Center) {
                        Box(Modifier.size(34.dp, 4.dp).clip(CircleShape).background(colors.lineStrong))
                    }
                    Shut(a, Modifier.align(Alignment.TopEnd))
                }
            }
            Bar(a, life.rig)
        }
    }
}

// -- the bar

@Composable
private fun Bar(a: Assistant, rig: Rig) {
    val s = a.seen
    val prop = a.act().prop.out()
    val gap by animateDpAsState(if (prop) 78.dp else 46.dp, if (still()) snap() else tween(350, easing = Out), label = "gap")
    Row(Modifier.fillMaxWidth().height(BAR - 3.dp).padding(start = 12.dp, end = 8.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        Spacer(Modifier.width(gap))
        when (s) {
            Seen.Idle -> { Hint(tr("assist-ask-else"), a::type0); Mic(a) }
            Seen.Listening -> { Heard(a); Keys(a); Send(a, rig) }
            Seen.Typing -> Write(a)
            is Seen.Towns -> { Line(a.words, tr("assist-write-city"), Modifier.weight(1f), {}) { a.words = it } }
            is Seen.Thinking -> { Two(a.words, s.step ?: tr("mobile-assist-moment")) }
            Seen.Answer -> when {
                a.mouth.on && a.tall(s) && a.turn?.card == null -> { Hint(tr("assist-tap-hush"), a::hush); Big("volume-x", tr("assist-hush"), onClick = a::hush) }
                !a.tall(s) -> { Two(a.words, a.turn?.working ?: tr("mobile-assist-moment")) }
                a.talk.busy && a.turn?.card == null -> { Hint(a.turn?.working ?: tr("mobile-assist-moment")) }
                a.turn?.card != null -> { Hint(tr(if (a.turn?.card?.forever == true) "assist-by-button" else "assist-say-or-tap")); Mic(a, true) }
                else -> { Hint(tr("assist-ask-else"), a::type0); Mic(a) }
            }
            is Seen.Done -> { Two(s.title, s.sub); s.undo?.let { Small(it.name) { a.undo(s) } } ?: Mic(a, quiet = true) }
            is Seen.Several -> { Hint(tr("assist-ask-else"), a::type0); Mic(a) }
            is Seen.Sure -> { Two(s.who, s.kind); Small(tr("mobile-no"), onClick = a::rest); Small(tr("mobile-assist-call"), true, s.yes) }
            is Seen.Asks -> { Hint(s.hint ?: tr("mobile-quill")); if (s.mic) Mic(a, true) }
            is Seen.Draft -> { val say = a.app.likes.bySaying; Hint(tr(if (!say) "assist-press" else if (s.again) "assist-yes-or-no" else if (s.it.via == Via.SMS) "assist-send-ask" else "assist-open-ask")); if (say) Mic(a, true) }
            is Seen.Locked -> { Two(tr("assist-unlock-to-see")); Big("fingerprint", tr("mobile-assist-unlock"), onClick = s.open) }
            is Seen.Failed -> { Two(s.why, lines = 2); Mic(a, quiet = true) }
        }
        // Always one: with something to read, it is over it.
        if (a.body == null) Shut(a)
    }
}

private fun Assistant.type0() { touched(true); words = ""; type() }

@Composable
private fun Mic(a: Assistant, goesOn: Boolean = false, quiet: Boolean = false) =
    if (quiet) IconBtn("mic", tr("mobile-assist-speak")) { a.touched(); a.listen() } else Big("mic", tr("mobile-assist-speak")) { a.touched(); a.listen(goesOn || a.seen == Seen.Idle || a.seen == Seen.Answer) }

@Composable
private fun Keys(a: Assistant) = IconBtn("keyboard", tr("mobile-assist-write")) { a.type0() }

@Composable
private fun Shut(a: Assistant, modifier: Modifier = Modifier) = IconBtn("x", tr("mobile-close"), modifier, onClick = a::close)

/** Round and of the accent. */
@Composable
private fun Big(icon: String, label: String, modifier: Modifier = Modifier, onClick: () -> Unit) =
    Box(modifier.size(44.dp).clip(CircleShape).background(colors.accent).clickable(role = Role.Button, onClick = onClick), Alignment.Center) { Glyph(icon, label, size = 20.dp, tint = colors.onAccent) }

/** The one that sends what is being said: it grows with the voice. */
@Composable
private fun Send(a: Assistant, rig: Rig) = Box(contentAlignment = Alignment.Center) {
    val c = colors.accent
    Box(Modifier.size(44.dp).graphicsLayer { rig.tick; val k = 1 + a.level * .42f; scaleX = k; scaleY = k; alpha = .3f }.clip(CircleShape).background(c))
    Big("arrow-up", tr("mobile-quill-send"), onClick = a::enough)
}

@Composable
private fun Small(text: String, primary: Boolean = false, onClick: () -> Unit) =
    Box(Modifier.heightIn(min = 40.dp).clip(CircleShape).background(if (primary) colors.accent else colors.chip).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 14.dp, vertical = 8.dp), Alignment.Center) { Text(text, color = if (primary) colors.onAccent else colors.text, maxLines = 1, style = MaterialTheme.typography.labelMedium.copy(fontSize = 14.sp)) }

@Composable
private fun androidx.compose.foundation.layout.RowScope.Hint(text: String, onClick: (() -> Unit)? = null) =
    Box(Modifier.weight(1f).heightIn(min = 44.dp).then(if (onClick != null) Modifier.clip(CircleShape).clickable(role = Role.Button, onClick = onClick) else Modifier).padding(horizontal = 8.dp), Alignment.CenterStart) { Text(text, color = colors.muted, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge.copy(lineHeight = 20.sp)) }

/** What it is about and, smaller, what more there is to say. */
@Composable
private fun androidx.compose.foundation.layout.RowScope.Two(one: String, two: String? = null, lines: Int = 1) = Column(Modifier.weight(1f).padding(horizontal = 8.dp).semantics { liveRegion = LiveRegionMode.Polite }) {
    Text(one, color = colors.strong, maxLines = lines, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge.copy(lineHeight = 21.sp))
    if (two != null) AnimatedContent(two, transitionSpec = { fadeIn(tween(220)) togetherWith fadeOut(tween(90)) }, label = "two") { Text(it, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall) }
}

/** What is being said, in one line: its end is what is seen. */
@Composable
private fun androidx.compose.foundation.layout.RowScope.Heard(a: Assistant) {
    if (a.words.isEmpty()) return Hint(tr("mobile-assist-listening"))
    val at = rememberScrollState()
    LaunchedEffect(a.words, at.maxValue) { at.scrollTo(at.maxValue) }
    Box(Modifier.weight(1f).graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
        drawContent()
        if (at.value > 0) drawRect(Brush.horizontalGradient(0f to Color.Transparent, 1f to Color.Black, endX = 34.dp.toPx()), blendMode = BlendMode.DstIn)
    }.padding(horizontal = 8.dp).horizontalScroll(at, false)) { Text(a.words, color = colors.strong, maxLines = 1, softWrap = false, style = MaterialTheme.typography.bodyLarge) }
}

@Composable
private fun androidx.compose.foundation.layout.RowScope.Write(a: Assistant) {
    Line(a.words, tr("mobile-assist-hint"), Modifier.weight(1f), { a.hear(a.words) }) { a.words = it }
    if (a.words.isBlank()) Mic(a, true) else Big("arrow-up", tr("mobile-quill-send")) { a.hear(a.words) }
}

/** What is written, with no box of its own. */
@Composable
private fun Line(text: String, hint: String, modifier: Modifier, onDone: () -> Unit, onChange: (String) -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    val style = MaterialTheme.typography.bodyLarge.copy(color = colors.strong)
    // What it starts with is gone on with: from its end.
    var at by remember { mutableStateOf(TextRange(text.length)) }
    BasicTextField(TextFieldValue(text, TextRange(minOf(at.start, text.length), minOf(at.end, text.length))), { at = it.selection; if (it.text != text) onChange(it.text) }, modifier.padding(horizontal = 8.dp).focusRequester(focus).semantics { contentDescription = hint }, textStyle = style, singleLine = true, cursorBrush = SolidColor(colors.accent),
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Send), keyboardActions = KeyboardActions(onAny = { onDone() })) { field ->
        Box { if (text.isEmpty()) Text(hint, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = style.copy(color = colors.muted)); field() }
    }
}

// -- what there is to read

@Composable
private fun ColumnScope.Body(a: Assistant, s: Seen, full: Boolean) {
    a.why?.takeIf { a.seen == Seen.Typing }?.let { Text(it, Modifier.padding(bottom = 8.dp), colors.muted, style = MaterialTheme.typography.bodySmall) }
    when (s) {
        Seen.Answer -> Answered(a, full)
        is Seen.Several -> {
            You(a.words)
            s.rows.forEachIndexed { i, d ->
                var back by remember { mutableStateOf(false) }
                Row(Modifier.enter(i + 1).fillMaxWidth().heightIn(min = 54.dp).padding(vertical = 8.dp), Arrangement.spacedBy(13.dp), Alignment.CenterVertically) {
                    Glyph(d.icon, null, size = 20.dp, tint = colors.accent)
                    Words(if (back) d.undo?.then?.title ?: tr("mobile-assist-undone") else d.title, d.sub.takeIf { !back })
                    if (!back) d.undo?.let { u -> Small(u.name) { back = u.then != null; u.act() } }
                }
                if (i < s.rows.lastIndex) Divide(0.dp)
            }
        }
        is Seen.Asks -> {
            s.you?.let { You(it) }
            s.says?.let { Text(it, Modifier.enter(1).padding(bottom = 6.dp), colors.strong, style = said()) }
            s.item?.let { d ->
                Row(Modifier.enter(2).fillMaxWidth().heightIn(min = 54.dp).padding(vertical = 8.dp), Arrangement.spacedBy(13.dp), Alignment.CenterVertically) { Glyph(d.icon, null, size = 20.dp, tint = colors.accent); Words(d.title, d.sub) }
            }
            Ways(s.ways, if (s.says == null) 0 else 2)
            Deeds(s.deeds, 4)
        }
        is Seen.Draft -> Written(a, s.it)
        is Seen.Towns -> Towns(a, a.words) { s.pick(it.name) }
        is Seen.Failed -> {
            Ways(s.ways, 1)
            s.deed?.let { Deeds(listOf(it), 2) }
        }
        else -> {}
    }
    // With what he takes out, he comes up more.
    Spacer(Modifier.height(if (a.act().prop.out()) 18.dp else 8.dp))
}

@Composable
private fun said() = MaterialTheme.typography.bodyLarge.copy(fontSize = 16.5.sp, lineHeight = 24.7.sp)

@Composable
private fun You(text: String) = Text(text, Modifier.enter().padding(bottom = 8.dp), colors.muted, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp))

@Composable
private fun androidx.compose.foundation.layout.RowScope.Words(title: String, sub: String?) = Column(Modifier.weight(1f)) {
    Text(title, color = colors.text, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
    sub?.let { Text(it, color = colors.muted, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall.copy(fontSize = 13.sp)) }
}

@Composable
private fun Ways(all: List<Way>, after: Int) = all.forEachIndexed { i, w ->
    Row(Modifier.enter(after + i).fillMaxWidth().clickable(role = Role.Button, onClick = w.act).heightIn(min = 54.dp).padding(vertical = 8.dp), Arrangement.spacedBy(13.dp), Alignment.CenterVertically) {
        Glyph(w.icon, null, size = 20.dp, tint = colors.accent)
        Words(w.title, w.sub)
        if (w.on) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent) else Glyph("chevron-right", null, size = 16.dp, tint = colors.accent)
    }
    if (i < all.lastIndex) Divide(0.dp)
}

/** One beside the other; three, with the middle ones as wide as their words. */
@Composable
private fun Deeds(all: List<Deed>, after: Int) {
    if (all.isEmpty()) return
    Row(Modifier.enter(after).padding(top = 14.dp, bottom = 4.dp).fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        all.forEachIndexed { i, d ->
            val on = i == all.lastIndex
            Box(Modifier.weight(1f).heightIn(min = 46.dp).clip(RoundedCornerShape(23.dp)).background(if (on) colors.accent else colors.chip).clickable(role = Role.Button, onClick = d.act).padding(horizontal = 10.dp, vertical = 8.dp), Alignment.Center) {
                Text(d.name, color = if (on) colors.onAccent else colors.text, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = androidx.compose.ui.text.style.TextAlign.Center, style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium))
            }
        }
    }
}

/** Where it comes from. */
@Composable
private fun Where(icon: String, text: String) = Row(Modifier.enter(4).padding(top = 12.dp, bottom = 4.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) { Glyph(icon, null, size = 14.dp, tint = colors.faint); Text(text, color = colors.faint, style = MaterialTheme.typography.bodySmall) }

@Composable
private fun Written(a: Assistant, l: Letter) {
    You(trOf("assist-for", "name" to l.who, "via" to Assistant.nameOf(l.via)))
    Box(Modifier.enter(1).fillMaxWidth().padding(top = 4.dp, bottom = 2.dp), Alignment.CenterEnd) {
        Text(l.text, Modifier.widthIn(max = 420.dp).padding(start = 40.dp).clip(RoundedCornerShape(20.dp, 20.dp, 5.dp, 20.dp)).background(colors.accent).padding(15.dp, 10.dp), colors.onAccent, style = said().copy(lineHeight = 23.sp))
    }
    Deeds(listOf(Deed(tr("assist-change")) { a.change(l) }, Deed(if (l.via == Via.SMS && l.number != null) tr("assist-send") else if (l.via == Via.SHARE) tr("mobile-file-share") else trOf("assist-open-via", "via" to Assistant.nameOf(l.via))) { a.send(l) }), 2)
    if (l.fresh) Where("sparkles", trOf("assist-always-by", "name" to l.who, "via" to Assistant.nameOf(l.via)))
}

/** The cities that are called so. */
@Composable
private fun ColumnScope.Towns(a: Assistant, text: String, pick: (City) -> Unit) {
    val all by produceState<List<City>>(emptyList(), text) { value = if (text.isBlank()) emptyList() else a.towns(text) }
    if (all.isEmpty()) Text(tr("assist-write-city"), Modifier.padding(vertical = 12.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
    all.take(6).forEachIndexed { i, c ->
        if (i > 0) Divide(0.dp)
        Row(Modifier.fillMaxWidth().clickable(role = Role.Button) { pick(c) }.heightIn(min = 54.dp).padding(vertical = 8.dp), Arrangement.spacedBy(13.dp), Alignment.CenterVertically) { Glyph("map-pin", null, size = 20.dp, tint = colors.accent); Words(c.name, c.sub) }
    }
}

/** A chip under an answer. */
@Composable
private fun Src(icon: String, text: String, of: String? = null, onClick: () -> Unit) = Row(Modifier.heightIn(min = 40.dp).clip(CircleShape).background(colors.chip).clickable(role = Role.Button, onClick = onClick).padding(start = 11.dp, end = 13.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
    Glyph(icon, null, size = 16.dp, tint = colors.accent)
    Column(Modifier.widthIn(max = 220.dp).padding(vertical = if (of != null) 5.dp else 0.dp)) {
        Text(text, color = colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp))
        of?.let { Text(it, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall) }
    }
}

private val BIG = Regex("""^#{1,3}\s+(.{1,22})$""")

@Composable
private fun ColumnScope.Answered(a: Assistant, full: Boolean) {
    val t = a.turn ?: return
    val over = t.working == null && !a.talk.busy
    val speaks = a.mouth.on
    val link = { l: String -> val c = t.cites.firstOrNull { "cite:${it.n}" == l }; if (c != null) c.page?.let { a.page(it, c.notebook?.id) } ?: c.url?.let(a::site) else l.removePrefix("folio://open/").takeIf { it != l }?.let { a.page(it.substringBefore('#')) } ?: a.site(l); Unit }
    You(t.question)
    for (s in t.steps) s.verdict?.let { Text(it, Modifier.padding(bottom = 4.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
    val known = remember(t.cites) { t.cites.map { it.n.toString() }.toSet() }
    // A figure or an hour, alone in the first line: it is what was asked.
    val first = t.text.substringBefore('\n').trim()
    val big = BIG.matchEntire(first)?.groupValues?.get(1)?.takeIf { '\n' in t.text.trim() }
    val lit = if (speaks) a.mouth.said else Int.MAX_VALUE
    if (big != null) Text(big, Modifier.enter(1).padding(top = 2.dp, bottom = 8.dp), colors.strong, style = MaterialTheme.typography.headlineMedium.copy(fontFamily = serif, fontSize = 34.sp, lineHeight = 38.sp, letterSpacing = (-.3).sp))
    if (t.text.isNotEmpty()) Box(Modifier.enter(if (big != null) 2 else 1)) {
        Marked(if (big != null) t.text.substringAfter('\n') else t.text, known, said().copy(color = colors.strong), if (big != null && speaks) lit - big.length - 1 else lit, speaks && !full, link)
    }
    t.card?.takeIf { !it.web }?.let { Permission({ call, w -> a.decide(call, w) }, it) }
    for (c in t.changes) Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) { Glyph("check", null, size = 16.dp, tint = colors.accent); Text(c.summary, Modifier.padding(start = 9.dp), colors.text, style = MaterialTheme.typography.bodyMedium) }
    t.trouble?.let { Text(listOf(it.title, it.body).filter { s -> s.isNotEmpty() }.joinToString("\n"), color = colors.strong, style = said()) }
    if (!over) return
    val seen = t.cites.distinctBy { it.page ?: it.url }
    Row(Modifier.enter(3).padding(top = 14.dp).bleed(20.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 20.dp), Arrangement.spacedBy(7.dp)) {
        for (c in seen.take(5)) c.page?.let { p -> Src("file-text", c.title, c.notebook?.name) { a.page(p, c.notebook?.id) } } ?: c.url?.let { u -> Src("globe", c.title.ifEmpty { u }) { a.site(u) } }
        // It is not in the notes: where it may be.
        if (seen.isEmpty() && t.changes.isEmpty()) for (w in remember(t.question) { a.elsewhere() }) Src(w.icon, w.title, onClick = w.act)
        if (a.talk.chat != null) Src("message-square", tr("mobile-assist-in-folio"), onClick = a::inFolio)
    }
    // The notebooks it could not look at, by why.
    for ((why, all) in t.shut.groupBy { it.why }) {
        val names = all.joinToString(", ") { "«${it.name}»" }
        Row(Modifier.enter(4).padding(top = 10.dp).fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            Glyph(if (why == ShutWhy.PASSWORD) "lock" else "book-open", null, size = 14.dp, tint = colors.faint)
            Text(when (why) {
                ShutWhy.PASSWORD -> trOf("assist-pc-shut-password", "names" to names)
                ShutWhy.PROVIDER -> trOf("assist-pc-shut-provider", "names" to names, "who" to a.who)
                ShutWhy.FAILED -> trOf("assist-pc-shut-failed", "names" to names)
            }, Modifier.weight(1f), colors.faint, style = MaterialTheme.typography.bodySmall)
            if (why == ShutWhy.PROVIDER) TextBtn(tr("assist-allow")) { a.lets(all) }
        }
    }
    t.went?.let { Where(if (t.left) "cloud" else "smartphone", it) }
}

// -- also the dictation of other screens

/** How loud: the bars of the middle are taller. */
@Composable
fun Loud(now: Float, modifier: Modifier) {
    val level by animateFloatAsState(now, label = "level")
    Row(modifier.height(44.dp), Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
        for (i in -8..8) { val k = 1f - kotlin.math.abs(i) / 9.5f; Box(Modifier.width(4.dp).height((5 + 34 * level * k * (if (i % 2 == 0) 1f else .62f)).dp).clip(CircleShape).background(colors.accent)) }
    }
}

@Composable
fun Round(icon: String, label: String, enabled: Boolean = true, onClick: () -> Unit) =
    Box(Modifier.size(48.dp).clip(CircleShape).background(if (enabled) colors.accent else colors.chip).clickable(enabled, role = Role.Button, onClick = onClick), Alignment.Center) { Glyph(icon, label, size = 21.dp, tint = if (enabled) colors.onAccent else colors.faint) }

// -- its settings

/** A few, side by side in their row. */
@Composable
private fun Seg(options: List<String>, at: Int, onPick: (Int) -> Unit) = Row(Modifier.clip(RoundedCornerShape(10.dp)).background(colors.chip).padding(3.dp)) {
    options.forEachIndexed { i, o ->
        val bg by animateColorAsState(if (i == at) colors.surface else colors.surface.copy(alpha = 0f), label = "seg")
        Box(Modifier.heightIn(min = 34.dp).clip(RoundedCornerShape(8.dp)).background(bg).selectable(i == at, role = Role.RadioButton) { onPick(i) }.padding(horizontal = 9.dp), Alignment.Center) { Text(o, color = if (i == at) colors.strong else colors.muted, maxLines = 1, style = MaterialTheme.typography.labelMedium.copy(fontSize = 13.5.sp, fontWeight = FontWeight.Normal)) }
    }
}

/** Its choices go under the name if they leave it no room beside them. */
@Composable
private fun Choice(name: String, options: List<String>, at: Int, onPick: (Int) -> Unit) = Layout({
    Text(name, color = colors.text, style = MaterialTheme.typography.bodyMedium)
    Seg(options, at, onPick)
}, Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 7.dp)) { m, c ->
    val wide = c.maxWidth
    val seg = m[1].measure(Constraints(maxWidth = wide))
    val gap = 12.dp.roundToPx()
    val beside = wide - seg.width - gap >= m[0].minIntrinsicWidth(Constraints.Infinity).coerceAtLeast(84.dp.roundToPx())
    val text = m[0].measure(Constraints(maxWidth = if (beside) wide - seg.width - gap else wide))
    val high = if (beside) maxOf(text.height, seg.height) else text.height + 6.dp.roundToPx() + seg.height
    layout(wide, high) {
        text.placeRelative(0, if (beside) (high - text.height) / 2 else 0)
        seg.placeRelative(if (beside) wide - seg.width else 0, if (beside) (high - seg.height) / 2 else high - seg.height)
    }
}

@Composable
private fun Goes(value: String?) = Row(verticalAlignment = Alignment.CenterVertically) {
    value?.let { Text(it, Modifier.widthIn(max = 170.dp).padding(end = 4.dp), colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp)) }
    Glyph("chevron-right", null, size = 16.dp, tint = colors.faint)
}

/** Quill as what the button of the phone opens. */
@Composable
fun AssistantSettings(phone: Phone) {
    val c = LocalContext.current
    val app = c.applicationContext as app.folio.FolioPhone
    val likes = phone.likes
    var looked by remember { mutableIntStateOf(0) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { looked++ }
    val on = remember(looked) { Assistant.chosen(c) }
    val mouth = remember { Mouth(app, likes, Assistant.tongueOf(app)) }
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { mouth.end() } }
    val voices = remember(mouth.can) { mouth.voices() }
    fun called(i: Int) = trOf("assist-voice-n", "n" to i + 1, "where" to voices[i].locale.getDisplayCountry(tongue()).ifEmpty { voices[i].locale.getDisplayLanguage(tongue()) })
    var picking by remember { mutableStateOf(false) }
    var where by remember { mutableStateOf(false) }
    var web by remember { mutableStateOf<QuillWeb?>(null) }
    LaunchedEffect(looked, phone.synced.now) { phone.call(f = { quillWeb() }, then = { web = it }) }
    Screen(tr("mobile-assist"), phone::goBack) {
        OyeCard(app, looked)
        Spacer(Modifier.size(14.dp))
        Card { Choice(tr("assist-books"), listOf(tr("assist-books-last"), tr("assist-books-all")), if (likes.allNotebooks) 1 else 0) { likes.allNotebooks(it == 1) } }
        Heading(tr("assist-set-voice"))
        Card {
            val alouds = listOf("spoken", "always", "never")
            Choice(tr("assist-aloud"), listOf(tr("assist-aloud-spoken"), tr("assist-aloud-always"), tr("assist-aloud-never")), alouds.indexOf(likes.aloud)) { likes.aloud(alouds[it]) }
            Divide(14.dp)
            Item(tr("assist-voice"), if (mouth.can == false) tr("assist-voice-none") else null, { if (voices.isNotEmpty()) picking = true }) { Goes(voices.indexOfFirst { it.name == likes.voice }.takeIf { it >= 0 }?.let(::called) ?: tr("assist-voice-auto")) }
            Divide(14.dp)
            val paces = listOf("slow", "normal", "fast")
            Choice(tr("assist-pace"), listOf(tr("assist-pace-slow"), tr("assist-pace-normal"), tr("assist-pace-fast")), paces.indexOf(likes.pace)) { likes.pace(paces[it]); mouth.dress(); mouth.say(tr("assist-voice-try")) }
            Divide(14.dp)
            Item(tr("assist-goes-on"), tr("assist-goes-on-sub")) { Toggle(likes.goesOn, tr("assist-goes-on")) { likes.goesOn(it) } }
        }
        Heading(tr("mobile-assist-speaking"))
        Card {
            Item(tr("assist-sounds")) { Toggle(likes.sounds, tr("assist-sounds")) { likes.sounds(it) } }
            Divide(14.dp)
            Item(tr("assist-buzz")) { Toggle(likes.buzzes, tr("assist-buzz")) { likes.buzzes(it) } }
            Divide(14.dp)
            Item(tr("mobile-assist-at-end")) { Toggle(likes.sendAtEnd, tr("mobile-assist-at-end")) { likes.sendAtEnd(it) } }
        }
        Heading(tr("assist-set-messages"))
        Card {
            Choice(tr("assist-send"), listOf(tr("assist-by-saying"), tr("assist-by-pressing")), if (likes.bySaying) 0 else 1) { likes.bySaying(it == 0) }
            Divide(14.dp)
            Item(tr("assist-reach"), null, { phone.go(Place.QuillMemory) }) { Goes(tr("assist-reach-each")) }
        }
        web?.let { w ->
            Heading(tr("assist-set-web"))
            Card {
                Item(tr("assist-web-on")) { Toggle(w.on, tr("assist-web-on")) { v -> phone.call(f = { setQuillWeb(v, w.engine, w.url, null); quillWeb() }, then = { web = it }) } }
                Divide(14.dp)
                Item(tr("assist-engine"), null, { phone.go(Place.QuillWeb) }) { Goes(w.engines.firstOrNull { it.id == w.engine }?.name) }
                Divide(14.dp)
                Item(tr("assist-where"), tr("assist-where-sub"), { where = true }) { Goes(when (val at = likes.whereabouts) { "here" -> tr("assist-here"); "none" -> tr("assist-no-city"); "weather" -> weatherChoice(likes.weather).city ?: tr("assist-where-unsaid"); else -> at.removePrefix("city:") }) }
            }
        }
        Heading(tr("assist-set-phone"))
        Card {
            Item(tr("mobile-assist-button"), tr(when (on) { true -> "mobile-assist-chosen"; false -> "mobile-assist-other"; null -> "mobile-assist-look" }), if (on == true) null else ({ Assistant.choose(c); Unit })) { if (on == true) Glyph("check", null, size = 18.dp, tint = colors.accent) else TextBtn(tr("mobile-assist-pick")) { Assistant.choose(c) } }
            Divide(14.dp)
            Item(tr("mobile-assist-when-locked"), tr("mobile-assist-when-locked-sub")) { Toggle(likes.lockedNotes, tr("mobile-assist-when-locked")) { likes.lockedNotes(it) } }
            Divide(14.dp)
            Item(tr("mobile-assist-model"), null, { phone.go(Place.Quill) }) { Goes(phone.quill.now?.let { it.name } ?: tr("mobile-quill-none")) }
        }
        if (on != true) Text(tr("mobile-assist-how"), Modifier.padding(6.dp, 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        Spacer(Modifier.size(30.dp))
    }
    if (picking) Sheet({ picking = false }) {
        fun pick(name: String) { likes.voice(name); mouth.dress(); mouth.say(tr("assist-voice-try")) }
        Column(Modifier.heightIn(max = 460.dp).verticalScroll(rememberScrollState())) {
            Item(tr("assist-voice-auto"), null, { pick("") }) { if (voices.none { it.name == likes.voice }) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent) }
            voices.forEachIndexed { i, v -> Item(called(i), null, { pick(v.name) }) { if (v.name == likes.voice) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent) } }
        }
    }
    if (where) {
        var other by remember { mutableStateOf(false) }
        var text by remember { mutableStateOf("") }
        val hits by produceState<List<City>>(emptyList(), text) { value = if (text.isBlank()) emptyList() else withContext(Dispatchers.IO) { runCatching { weatherCities(text) }.getOrDefault(emptyList()) } }
        var then by remember { mutableStateOf<(Boolean) -> Unit>({}) }
        val may = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.RequestPermission()) { then(it) }
        Sheet({ where = false }) {
            if (other) {
                Seek(text, tr("assist-write-city"), focus = true) { text = it }
                for (h in hits.take(6)) Item(h.name, h.sub, { likes.whereabouts("city:" + h.name); where = false }, lead = { Lead("map-pin") })
            } else for (w in Assistant.wheres(app, likes, { f -> then = f; may.launch(android.Manifest.permission.ACCESS_COARSE_LOCATION) }, { other = true }) { where = false })
                Item(w.title, w.sub, w.act, lead = { Lead(w.icon) }) { if (w.on) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent) }
        }
    }
}
