package app.folio.ui

import android.view.HapticFeedbackConstants
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import app.folio.Catch
import app.folio.Phone
import app.folio.Place
import app.folio.Tool
import app.folio.core.tr
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** How far down the palette is: 0 away, 1 there. It follows the finger that pulls the screen. */
class Pull(private val scope: CoroutineScope, private val whole: Float, private val can: () -> Boolean, private val open: () -> Unit) : NestedScrollConnection {
    val at = Animatable(0f)
    var there = false

    suspend fun to(v: Float) = at.animateTo(v, spring(dampingRatio = .9f, stiffness = Spring.StiffnessMediumLow))

    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (there || at.value <= 0f || available.y >= 0f || source != NestedScrollSource.UserInput) return Offset.Zero
        scope.launch { at.snapTo((at.value + available.y / whole).coerceAtLeast(0f)) }
        return Offset(0f, available.y)
    }

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        if (there || source != NestedScrollSource.UserInput || available.y <= 0f || !can()) return Offset.Zero
        scope.launch { at.snapTo((at.value + available.y / whole).coerceAtMost(.6f)) }
        return Offset(0f, available.y)
    }

    override suspend fun onPreFling(available: Velocity): Velocity {
        if (there || at.value <= 0f) return Velocity.Zero
        if (at.value > .2f) open() else to(0f)
        return available
    }
}

/** The start, the pages and the tabs, with the tree at one side, the palette above and the bar below. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Frame(phone: Phone) {
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    val still = still()
    val keyboard = WindowInsets.isImeVisible
    var fan by remember { mutableStateOf(false) }
    val whole = with(LocalDensity.current) { 460.dp.toPx() }
    val pull = remember { Pull(scope, whole, { phone.likes.pull && phone.place != Place.Tabs && phone.page?.busy != true }) { phone.palette = true } }
    LaunchedEffect(phone.palette) { pull.there = phone.palette; pull.to(if (phone.palette) 1f else 0f) }
    LaunchedEffect(phone.treeOpen) { if (phone.treeOpen != drawer.isOpen) { if (phone.treeOpen) drawer.open() else drawer.close() } }
    LaunchedEffect(drawer) { snapshotFlow { drawer.currentValue }.drop(1).collect { phone.treeOpen = it == DrawerValue.Open } }
    BackHandler(phone.treeOpen) { phone.treeOpen = false }
    BackHandler(phone.palette) { phone.palette = false }
    BackHandler(fan) { fan = false }
    ModalNavigationDrawer(
        { ModalDrawerSheet(Modifier.widthIn(max = 330.dp), drawerShape = RectangleShape, drawerContainerColor = colors.chrome, drawerContentColor = colors.text) { Tree(phone) } },
        drawerState = drawer, scrimColor = Color.Black.copy(alpha = .55f),
        // Across the other sections one goes from one to another, and across a block it is chosen.
        gesturesEnabled = drawer.isOpen || (phone.place == Place.Home && phone.section == 0 && !phone.palette && !fan),
    ) {
        Box(Modifier.fillMaxSize()) {
            Column(Modifier.fillMaxSize().nestedScroll(pull)) {
                AnimatedContent(phone.place, Modifier.weight(1f), transitionSpec = { step(phone.forward, still) }, label = "in") { p ->
                    when (p) {
                        is Place.Page -> {
                            // The page that leaves keeps its own while it goes.
                            val state = remember { phone.page }
                            if (state != null) PageScreen(phone, state)
                        }
                        Place.Tabs -> TabsScreen(phone)
                        else -> HomeScreen(phone)
                    }
                }
                AnimatedVisibility(!keyboard && phone.page?.busy != true, enter = expandVertically(), exit = shrinkVertically()) { Bar(phone, fan) { fan = !fan } }
            }
            Fan(fan, { fan = false }) { what ->
                fan = false
                if (what == null) phone.newPage(null) else phone.catching = what
            }
            Palette(phone, pull)
        }
    }
    phone.catching?.let { CatchSheet(phone, it) }
}

@Composable
fun Bar(phone: Phone, fan: Boolean, shown: Boolean = false, onNew: () -> Unit) {
    val likes = phone.likes
    val view = LocalView.current
    var slid by remember { mutableFloatStateOf(0f) }
    Column(Modifier.background(colors.content).then(if (shown) Modifier else Modifier.navigationBarsPadding())) {
        HorizontalDivider(color = colors.line)
        Row(
            Modifier.fillMaxWidth().height(66.dp).padding(horizontal = 8.dp).then(
                if (shown || !likes.slideBar) Modifier else Modifier.pointerInput(Unit) {
                    detectHorizontalDragGestures({ slid = 0f }, {
                        if (kotlin.math.abs(slid) > 56.dp.toPx()) { view.performHapticFeedback(HapticFeedbackConstants.GESTURE_START); phone.slideTab(if (slid < 0) 1 else -1) }
                    }) { c, x -> c.consume(); slid += x }
                },
            ),
            Arrangement.SpaceEvenly, Alignment.CenterVertically,
        ) {
            for ((tool, on) in likes.tools) {
                if (!on) continue
                when (tool) {
                    Tool.New -> {
                        val turn by animateFloatAsState(if (fan) 45f else 0f, spring(.6f, Spring.StiffnessMediumLow), label = "x")
                        Box(
                            Modifier.shadow(12.dp, RoundedCornerShape(16.dp), ambientColor = colors.accent, spotColor = colors.accent).size(56.dp, 48.dp).clip(RoundedCornerShape(16.dp)).background(colors.accent)
                                .clickable(!shown, role = Role.Button, onClick = onNew),
                            Alignment.Center,
                        ) { Glyph("plus", tr(tool.label), Modifier.rotate(turn), 24.dp, colors.onAccent) }
                    }
                    Tool.Back -> {
                        IconBtn("chevron-left", tr("mobile-back"), enabled = shown || phone.canGoBack) { if (!shown) phone.goBack() }
                        IconBtn("chevron-right", tr("mobile-next"), enabled = shown || phone.canGoNext) { if (!shown) phone.goNext() }
                    }
                    Tool.Tabs -> Box(Modifier.size(48.dp).clip(RoundedCornerShape(24.dp)).clickable(!shown, onClickLabel = tr("mobile-tabs"), role = Role.Button) { if (phone.place == Place.Tabs) phone.goBack() else phone.go(Place.Tabs) }.semantics(true) { contentDescription = tr("mobile-tabs") }, Alignment.Center) {
                        val c = if (phone.place == Place.Tabs && !shown) colors.accent else colors.second
                        Box(Modifier.size(20.dp).border(1.75.dp, c, RoundedCornerShape(5.dp)), Alignment.Center) { Text("${phone.tabs.size}", color = c, style = MaterialTheme.typography.labelSmall) }
                    }
                    else -> IconBtn(tool.icon, tr(tool.label), size = 48.dp) {
                        if (!shown) when (tool) {
                            Tool.Tree -> phone.treeOpen = true
                            Tool.Search -> phone.palette = true
                            else -> phone.inbox()
                        }
                    }
                }
            }
        }
    }
}

/** What can be made, opening upwards from the «+». */
@Composable
private fun Fan(open: Boolean, onClose: () -> Unit, onPick: (Catch?) -> Unit) {
    val dim by animateFloatAsState(if (open) .6f else 0f, tween(180), label = "dim")
    if (dim > 0f) Box(Modifier.fillMaxSize().graphicsLayer { alpha = dim }.background(Color.Black).pointerInput(Unit) { detectTapGestures { onClose() } })
    val what = listOf(Triple("file-text", "mobile-new-note", Catch.Note), Triple("circle-check", "mobile-new-task", Catch.Task), Triple("file-plus", "mobile-new-page", null))
    Box(Modifier.fillMaxSize().navigationBarsPadding().padding(bottom = 82.dp), Alignment.BottomCenter) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
            what.forEachIndexed { i, (icon, name, make) ->
                // The nearest to the button first.
                val p by animateFloatAsState(if (open) 1f else 0f, spring(.68f, if (open) 420f + 130f * i else 900f), label = "fan")
                if (p > .01f) Row(
                    Modifier.graphicsLayer { alpha = p.coerceIn(0f, 1f); translationY = (1 - p) * 60.dp.toPx() * (what.size - i) * .6f; scaleX = .8f + .2f * p; scaleY = scaleX }
                        .shadow(10.dp, RoundedCornerShape(24.dp)).clip(RoundedCornerShape(24.dp)).background(colors.raised).border(1.dp, colors.lineStrong, RoundedCornerShape(24.dp))
                        .clickable(role = Role.Button) { onPick(make) }.padding(horizontal = 17.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Glyph(icon, null, size = 18.dp, tint = colors.accent)
                    Spacer(Modifier.width(10.dp))
                    Text(tr(name), color = colors.strong, style = MaterialTheme.typography.titleSmall)
                }
            }
        }
    }
}
