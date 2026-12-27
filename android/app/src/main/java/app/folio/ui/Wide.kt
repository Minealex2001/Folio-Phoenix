package app.folio.ui

import android.content.res.Configuration
import android.os.Build
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.captionBar
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsBottomHeight
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.Text
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.window.layout.FoldingFeature
import androidx.window.layout.WindowInfoTracker
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.SyncLook
import app.folio.core.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.withContext

/**
 * How Folio is laid out. It is the window that says it, never the device: a tablet with the screen split is a phone, and a
 * phone on DeX is a computer.
 */
enum class Shape {
    /** The bar below, and one thing at a time. */
    Phone,
    /** A rail of icons at the side: a tablet upright, a foldable open. */
    Rail,
    /** The whole side bar, and what is said of a page beside it. */
    Side,
}

/** Android's own sizes of window. A phone lying down is wide, but nothing fits under so much frame. */
fun shapeOf(width: Dp, height: Dp) = if (width < 600.dp || height < 480.dp) Shape.Phone else if (width < 840.dp) Shape.Rail else Shape.Side

val LocalShape = compositionLocalOf { Shape.Phone }

/** Where a half folded screen bends, from its left. */
val LocalCrease = compositionLocalOf<Dp?> { null }

@Composable
fun shapeNow(): Shape {
    val s = LocalWindowInfo.current.containerSize
    return with(LocalDensity.current) { shapeOf(s.width.toDp(), s.height.toDp()) }
}

@Composable
fun creaseNow(): Dp? {
    val a = LocalActivity.current ?: return null
    val density = LocalDensity.current
    val at by produceState<Int?>(null, a) {
        WindowInfoTracker.getOrCreate(a).windowLayoutInfo(a).collect { w ->
            value = w.displayFeatures.filterIsInstance<FoldingFeature>().firstOrNull { it.isSeparating && it.orientation == FoldingFeature.Orientation.VERTICAL }?.bounds?.right
        }
    }
    return at?.let { with(density) { it.toDp() } }
}

/** No wider than [max], in the middle of what there is. On a phone it changes nothing. */
fun Modifier.middle(max: Dp) = fillMaxWidth().wrapContentWidth(Alignment.CenterHorizontally).widthIn(max = max).fillMaxWidth()

/** There are keys to press: only then are they told. */
@Composable
fun typed() = LocalConfiguration.current.let { it.keyboard == Configuration.KEYBOARD_QWERTY && it.hardKeyboardHidden != Configuration.HARDKEYBOARDHIDDEN_YES }

enum class Beside { Start, End, Below }

/** What an icon alone is, for the mouse that stops on it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Tip(says: String, at: Beside, content: @Composable () -> Unit) =
    TooltipBox(TooltipDefaults.rememberTooltipPositionProvider(when (at) { Beside.Start -> TooltipAnchorPosition.Start; Beside.End -> TooltipAnchorPosition.End; Beside.Below -> TooltipAnchorPosition.Below }), { PlainTooltip(containerColor = colors.raised, contentColor = colors.text) { Text(says) } }, rememberTooltipState(), content = content)

@Composable
fun TipBtn(icon: String, label: String, on: Boolean = false, at: Beside = Beside.End, onClick: () -> Unit) = Tip(label, at) { IconBtn(icon, label, on = on, onClick = onClick) }

// -- above: the tabs, which on DeX are in the bar of the window

private val Menu = RoundedCornerShape(16.dp)

@Composable
fun Strip(phone: Phone) {
    val likes = phone.likes
    val shape = LocalShape.current
    val density = LocalDensity.current
    val caption = with(density) { WindowInsets.captionBar.getTop(this).toDp() }
    val (left, right) = captionButtons(caption > 0.dp)
    val crease = LocalCrease.current
    Column(Modifier.fillMaxWidth().background(colors.chrome).statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(maxOf(44.dp, caption)).padding(start = left + 6.dp, end = right + 6.dp), verticalAlignment = Alignment.CenterVertically) {
            TipBtn(if (shape == Shape.Side && likes.side) "panel-left-close" else "panel-left", tr("mobile-side-bar"), at = Beside.Below) {
                if (shape == Shape.Side) likes.side(!likes.side) else if (phone.treeOpen) phone.treeOpen = false else phone.showTree()
            }
            // What is touched is Folio's: the rest of the bar moves the window. Nothing falls on the crease.
            val most = crease?.let { it - left - 102.dp }?.takeIf { it > 120.dp }
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f, false).then(if (most != null) Modifier.widthIn(max = most) else Modifier).fillMaxHeight().systemGestureExclusion().horizontalScroll(rememberScrollState()).padding(start = 6.dp), verticalAlignment = Alignment.Bottom) {
                for (id in phone.tabs) androidx.compose.runtime.key(id) { Tab(phone, id) }
            }
            var plus by remember { mutableStateOf(false) }
            Box(Modifier.systemGestureExclusion()) {
                TipBtn("plus", tr("mobile-tab-new"), at = Beside.Below) { plus = true }
                DropdownMenu(plus, { plus = false }, shape = Menu, containerColor = colors.raised, border = BorderStroke(1.dp, colors.lineStrong)) {
                    Column(Modifier.width(260.dp)) {
                        Order(tr("mobile-new-page"), "file-plus", "Ctrl N") { plus = false; phone.elsewhere = true; phone.newPage(null) }
                        Order(tr("mobile-new-task"), "circle-check", "Ctrl ⇧ T") { plus = false; phone.catching = true }
                        Order(tr("mobile-meeting"), "mic") { plus = false; phone.newMeeting() }
                        Order(tr("mobile-search"), "search") { plus = false; phone.elsewhere = true; phone.palette = true }
                    }
                }
            }
            }
            Faces(phone)
            Orders(phone)
        }
        HorizontalDivider(color = colors.line)
    }
}

/** The room the buttons of the window take of its bar, at each side. */
@Composable
private fun captionButtons(there: Boolean): Pair<Dp, Dp> {
    if (!there || Build.VERSION.SDK_INT < 35) return 0.dp to 0.dp
    val view = LocalView.current
    val density = LocalDensity.current
    val wide = LocalWindowInfo.current.containerSize.width
    val all = remember(wide, there) { view.rootWindowInsets?.getBoundingRects(android.view.WindowInsets.Type.captionBar()).orEmpty() }
    val (l, r) = all.partition { it.centerX() < wide / 2 }
    return with(density) { (l.maxOfOrNull { it.right } ?: 0).toDp() to (r.minOfOrNull { it.left }?.let { wide - it } ?: 0).toDp() }
}

@Composable
private fun Tab(phone: Phone, id: String) {
    val on = (phone.place as? Place.Page)?.id == id
    val row = phone.tree.firstOrNull { it.id == id }
    val title = (phone.page?.takeIf { on && it.id == id }?.title ?: row?.title).orEmpty().ifBlank { tr("mobile-untitled") }
    val seen = remember { BringIntoViewRequester() }
    LaunchedEffect(on) { if (on) seen.bringIntoView() }
    val still = still()
    val back by animateColorAsState(if (on) colors.content else colors.chrome, if (still) snap() else tween(160), label = "tab")
    val line by animateFloatAsState(if (on) 1f else 0f, if (still) snap() else tween(240, easing = Ease), label = "line")
    val accent = colors.accent
    val round = RoundedCornerShape(topStart = 10.dp, topEnd = 10.dp)
    Box(Modifier.padding(end = 2.dp).height(38.dp).widthIn(120.dp, 210.dp).bringIntoViewRequester(seen).clip(round).background(back).drawWithContent { drawContent(); drawRect(accent, Offset(size.width * (1 - line) / 2, 0f), Size(size.width * line, 2.dp.toPx())) }.clickable(role = Role.Tab) { phone.go(Place.Page(id)) }.semantics { selected = on }) {
        Row(Modifier.fillMaxHeight().padding(start = 11.dp, end = 3.dp), verticalAlignment = Alignment.CenterVertically) {
            PageIcon(row?.icon, 16.dp)
            Text(title, Modifier.padding(start = 7.dp).weight(1f, false), if (on) colors.strong else colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
            val shut = tr("mobile-close") + ": " + title
            Box(Modifier.size(30.dp).clip(CircleShape).clickable(role = Role.Button) { phone.shutTab(id) }.semantics { contentDescription = shut }, Alignment.Center) { Glyph("x", null, size = 14.dp, tint = colors.faint) }
        }
    }
}

/** What can be asked for, and with which keys. */
@Composable
private fun Orders(phone: Phone) {
    var open by remember { mutableStateOf(false) }
    Box(Modifier.systemGestureExclusion()) {
        TipBtn("menu", tr("mobile-menu"), at = Beside.Below) { open = true }
        DropdownMenu(open, { open = false }, shape = Menu, containerColor = colors.raised, border = BorderStroke(1.dp, colors.lineStrong)) {
            Column(Modifier.width(276.dp)) {
                fun shut(f: () -> Unit) = { open = false; f() }
                if (phone.writes) Order(tr("mobile-cmd-page"), "file-plus", "Ctrl N", shut { phone.newPage(null) })
                if (phone.writes) Order(tr("mobile-cmd-task"), "circle-check", "Ctrl ⇧ T", shut { phone.catching = true })
                Order(tr("mobile-search"), "search", "Ctrl K", shut { phone.palette = true })
                Order(tr("mobile-quill"), "quill", "Ctrl J", shut { phone.quill.show() })
                HorizontalDivider(Modifier.padding(vertical = 4.dp), color = colors.line)
                Order(tr("views-graph-title"), "git-branch", null, shut { phone.go(Place.Graph) })
                Order(tr("mobile-trash"), "trash-2", null, shut { phone.go(Place.Trash) })
                if (phone.secret) Order(tr("shell-menu-lock-notebook"), "lock", "Ctrl L", shut { phone.shut() })
                Order(tr("mobile-settings"), "settings", "Ctrl ,", shut { phone.go(Place.Settings) })
            }
        }
    }
}

@Composable
private fun Order(name: String, icon: String, keys: String? = null, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 44.dp).padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph(icon, null, size = 17.dp, tint = colors.muted)
        Text(name, Modifier.weight(1f).padding(start = 12.dp), colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
        if (keys != null && typed()) Text(keys, color = colors.faint, style = MaterialTheme.typography.bodySmall)
    }
}

// -- at the side

/** The whole bar, or its icons. */
@Composable
fun Aside(phone: Phone, whole: Boolean) {
    val still = still()
    Row(Modifier.fillMaxHeight().background(colors.chrome)) {
        AnimatedContent(whole, transitionSpec = {
            val t = if (still) snap<Float>() else tween(180)
            (fadeIn(t) togetherWith fadeOut(t)) using SizeTransform { _, _ -> if (still) snap() else tween(240, easing = Ease) }
        }, label = "side") { all -> if (all) Box(Modifier.width(262.dp).fillMaxHeight()) { Tree(phone, true) } else Rail(phone) }
        VerticalDivider(color = colors.line)
    }
}

@Composable
private fun Rail(phone: Phone) = Column(Modifier.width(62.dp).fillMaxHeight().navigationBarsPadding().padding(vertical = 9.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally) {
    val book = phone.notebook?.name().orEmpty()
    Tip(book, Beside.End) {
        Box(Modifier.size(44.dp).clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button) { phone.go(Place.Notebooks) }.semantics { contentDescription = book }, Alignment.Center) {
            Box(Modifier.size(32.dp).clip(RoundedCornerShape(9.dp)).background(colors.accentSoft), Alignment.Center) { Glyph("leaf", null, size = 18.dp, tint = colors.accent) }
        }
    }
    for (i in SECTIONS.indices) SectionBtn(phone, i)
    TipBtn("file-text", tr("mobile-pages"), on = phone.treeOpen) { if (phone.treeOpen) phone.treeOpen = false else phone.showTree() }
    Spacer(Modifier.weight(1f))
    TipBtn("search", tr("mobile-search")) { phone.palette = true }
    Me(phone)
}

@Composable
fun SectionBtn(phone: Phone, i: Int) {
    val (icon, name) = SECTIONS[i]
    TipBtn(icon, tr(name), phone.place == Place.Home && phone.section == i, if (LocalShape.current == Shape.Side && phone.likes.side) Beside.Below else Beside.End) { phone.section = i; phone.home() }
}

// -- below

/** One word for how things are, and how long the page is. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Foot(phone: Phone) = Column(Modifier.fillMaxWidth().background(colors.chrome)) {
    AnimatedVisibility(!WindowInsets.isImeVisible, enter = expandVertically(), exit = shrinkVertically()) {
        Column {
            HorizontalDivider(color = colors.line)
            Row(Modifier.fillMaxWidth().heightIn(min = 26.dp).padding(horizontal = 14.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                val s = phone.sync
                val small = MaterialTheme.typography.bodySmall
                Row(Modifier.clip(RoundedCornerShape(6.dp)).clickable(role = Role.Button) { phone.go(Place.Settings) }.padding(vertical = 3.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
                    Box(Modifier.size(7.dp).clip(CircleShape).background(when (s.look) { SyncLook.FAILED -> colors.danger; SyncLook.OFFLINE -> colors.faint; SyncLook.WORKING -> colors.warning; else -> colors.accent }))
                    Text(when (s.look) { SyncLook.DONE -> tr("cloud-set-st-synced"); SyncLook.LOCAL -> tr("shell-chrome-saved"); else -> s.text }, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = small)
                }
                if (phone.secret) Row(Modifier, Arrangement.spacedBy(5.dp), Alignment.CenterVertically) {
                    Glyph("lock", null, size = 12.dp, tint = colors.faint)
                    Text(tr("data-backup-fact-encrypted"), color = colors.muted, style = small)
                }
                Spacer(Modifier.weight(1f))
                phone.page?.takeIf { phone.place is Place.Page }?.let { p -> Text(trOf("shell-chrome-words", "count" to words(p)), color = colors.muted, style = small) }
            }
        }
    }
    Spacer(Modifier.windowInsetsBottomHeight(WindowInsets.navigationBars))
}

@Composable
private fun words(page: PageState): Int {
    var n by remember(page) { mutableIntStateOf(0) }
    // Not at every letter.
    LaunchedEffect(page) {
        snapshotFlow { page.lines.filter { it.row.writable }.map { it.text } }.collectLatest { all ->
            if (n > 0) delay(400)
            n = withContext(Dispatchers.Default) { all.sumOf { t -> t.split(SPACE).count { w -> w.any(Char::isLetterOrDigit) } } }
        }
    }
    return n
}

private val SPACE = Regex("\\s+")

// -- Quill

/** Always at hand, in its corner. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun QuillButton(phone: Phone, modifier: Modifier) {
    val still = still()
    val page = phone.page?.takeIf { phone.place is Place.Page }
    // Over the tools of what is being written.
    val up by animateDpAsState(if (page != null && (page.focus != null || page.chosen.isNotEmpty())) 78.dp else 22.dp, if (still) snap() else tween(200, easing = Ease), label = "up")
    AnimatedVisibility(phone.place.framed && !phone.quill.open && !phone.treeOpen && page?.panel != true && !WindowInsets.isImeVisible, modifier, if (still) fadeIn(snap()) else scaleIn(tween(220, easing = Ease)) + fadeIn(), if (still) fadeOut(snap()) else scaleOut(tween(140)) + fadeOut()) {
        val say = tr("mobile-quill")
        Box(
            Modifier.padding(end = if (page != null) 70.dp else 22.dp, bottom = up).shadow(12.dp, RoundedCornerShape(18.dp)).size(52.dp).clip(RoundedCornerShape(18.dp)).background(colors.raised).border(1.dp, colors.lineStrong, RoundedCornerShape(18.dp))
                .clickable(role = Role.Button) { phone.quill.show() }.semantics { contentDescription = say },
            Alignment.Center,
        ) { Mascot(34.dp, thinks = phone.quill.talk.busy) }
    }
}
