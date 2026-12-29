package app.folio.ui

import android.view.HapticFeedbackConstants
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.Talks
import app.folio.core.tr
import kotlin.math.abs
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** How wide what is read is. */
private val TEXT = 760.dp

/** Blocks wider than the screen. */
private val WIDE = setOf("column_list", "table", "kanban", "database", "drive", "equation", "mermaid")

/** What is over a page. */
private enum class Over { Menu, Insert, Kind, KindAll, MoveAll, Link }

/** The block a finger took, and how far from its place it is. */
class Dragged {
    var id by mutableStateOf<String?>(null)
    var by by mutableFloatStateOf(0f)
    /** Where the finger is on the list, for its ends. */
    var y = 0f
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PageScreen(phone: Phone, page: PageState) {
    var over by remember { mutableStateOf<Over?>(null) }
    var asked by remember { mutableStateOf<String?>(null) }
    val focus = LocalFocusManager.current
    val scope = rememberCoroutineScope()
    val keyboard = WindowInsets.isImeVisible
    val spot = remember { phone.spots[page.id] ?: (0 to 0) }
    val list = remember { LazyListState(spot.first, spot.second) }
    DisposableEffect(Unit) { onDispose { phone.spots[page.id] = list.firstVisibleItemIndex to list.firstVisibleItemScrollOffset } }
    var seen by remember { mutableStateOf(false) }
    val put = putting(phone, page)
    val rest = { focus.clearFocus(); page.focus = null }
    // The keyboard was put away: nothing is being written.
    LaunchedEffect(keyboard) {
        if (!keyboard && seen && over == null && put.asks == null) rest()
        seen = keyboard
    }
    BackHandler(page.chosen.isNotEmpty()) { page.chosen = emptySet() }
    LaunchedEffect(page.id) { phone.talks.load() }
    LaunchedEffect(page.whole) { page.whole?.let { page.whole = null; phone.go(Place.Canvas(page.id, it, page.writable)) } }
    BackHandler(page.panel) { page.panel = false }
    // A link to one of its blocks.
    val seek = phone.seek
    LaunchedEffect(seek, page.lines.isEmpty()) {
        val l = page.lines.firstOrNull { it.id == seek } ?: return@LaunchedEffect
        phone.seek = null
        page.unfold(l.id)
        delay(60)
        list.animateScrollToItem(page.placeOf(l) + 1)
    }
    val choosing = page.chosen.isNotEmpty()
    val shape = LocalShape.current
    val beside = shape == Shape.Side
    val onLine = { i: Int -> page.panel = false; page.lines.getOrNull(i)?.let { l -> page.unfold(l.id); scope.launch { list.animateScrollToItem(page.placeOf(l) + 1) } }; Unit }
    // Beside the page it stays from one page to another.
    LaunchedEffect(page.panel, beside) { if (page.panel && beside) { page.panel = false; phone.likes.panel(true) } }
    Row(Modifier.fillMaxSize()) {
    Box(Modifier.weight(1f).fillMaxHeight()) {
        Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
            Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                if (choosing) {
                    TextBtn(tr("mobile-done")) { page.chosen = emptySet() }
                    Text(trOf("mobile-blocks-count", "n" to page.chosen.size), Modifier.weight(1f), colors.strong, textAlign = androidx.compose.ui.text.style.TextAlign.Center, style = MaterialTheme.typography.labelLarge)
                    TextBtn(tr("mobile-choose-all")) { page.chosen = page.lines.map { it.id }.toSet() }
                } else {
                    IconBtn("arrow-left", tr("mobile-back")) { if (phone.canGoBack) phone.goBack() else phone.home() }
                    Trail(phone, page, Modifier.weight(1f))
                    if (page.focus != null) IconBtn("check", tr("mobile-keyboard-hide"), on = true) { rest() }
                    else if (!page.gone) {
                        if (shape == Shape.Phone) Faces(phone)
                        if (shape == Shape.Phone) Dotted(phone.talks.news) { IconBtn("panel-right", tr("mobile-panel")) { page.panel = true } }
                        IconBtn("ellipsis", tr("mobile-more")) { over = Over.Menu }
                    }
                }
            }
            if (page.gone) return@Column Box(Modifier.fillMaxSize(), Alignment.Center) { Text(tr("mobile-page-gone"), color = colors.faint) }
            val title = page.title ?: return@Column
            val drag = remember { Dragged() }
            LaunchedEffect(drag.id) {
                // Near the top or the bottom, the page goes on.
                while (drag.id != null) {
                    val h = list.layoutInfo.viewportSize.height
                    val by = if (drag.y < h * .12f) -9f else if (drag.y > h * .88f) 9f else 0f
                    if (by != 0f) { drag.by += list.scrollBy(by); carry(page, drag, list) }
                    delay(16)
                }
            }
            LazyColumn(Modifier.weight(1f).dropsIn(phone, page, list), list, PaddingValues(bottom = 40.dp)) {
                item("title") { Top(phone, page, title); Box(Modifier.middle(TEXT)) { Clashes(phone, page, null) } }
                items(page.seen, { it.key }) { l ->
                    val held = drag.id == l.key
                    Box(Modifier.middle(TEXT).then(if (held) Modifier.zIndex(2f).graphicsLayer { translationY = drag.by } else Modifier.animateItem(fadeInSpec = null))) {
                        Handled(phone, page, l, drag, list, { asked = l.id }) { Column { Clashes(phone, page, l.id); Block(phone, page, l) } }
                        if (asked == l.id) BlockMenu(phone, page, l) { asked = null }
                    }
                }
                // Where a page of the tree ends, those that hang from it.
                val below = phone.tree.filter { it.parent == page.id }
                if (below.isNotEmpty()) item("below") {
                    Column(Modifier.middle(TEXT).padding(20.dp, 18.dp, 20.dp, 0.dp)) { Card { below.forEachIndexed { i, p -> if (i > 0) Divide(); Item(p.title.ifBlank { tr("mobile-untitled") }, onClick = { phone.go(Place.Page(p.id)) }, lead = { PageIcon(p.icon); Spacer(Modifier.width(10.dp)) }) } } }
                }
                item("tail") { Box(Modifier.fillMaxWidth().height(220.dp).semantics { contentDescription = tr("mobile-block-add"); onClick { page.tail(); true } }.pointerInput(page) { detectTapGestures { if (page.chosen.isEmpty()) page.tail() } }) }
            }
            AnimatedVisibility(choosing, enter = expandVertically(), exit = shrinkVertically()) { Chosen(phone, page, { over = Over.MoveAll }) { over = Over.KindAll } }
            AnimatedVisibility(page.current != null, enter = expandVertically(), exit = shrinkVertically()) {
                page.current?.let { l -> Tools(phone, page, l, { over = Over.Insert }, { over = Over.Kind }, { block, words -> rest(); phone.talks.write(Talks.Writing.New(block, words)); page.panel = true }, { over = Over.Link }, { put.put("mention") }, put) }
            }
        }
        if (!beside) Panel(phone, page, page.panel, { page.panel = false }, onLine)
    }
    if (shape != Shape.Phone && !page.gone) Saying(phone, page, beside, onLine)
    }
    PastScreen(phone, page)
    val close = { over = null }
    PropsSheet(page)
    PutSheets(phone, page, put)
    page.wants?.let { InsertSheet(phone, page, put, it) { page.wants = null } }
    when (over) {
        Over.Menu -> PageMenu(phone, page, close)
        Over.Insert -> InsertSheet(phone, page, put, onClose = close)
        Over.Kind -> Kinds(page.current?.row?.kind, close) { k -> page.current?.let { page.kind(it, k) } }
        Over.KindAll -> {
            val fits by produceState(emptyList<Int>(), page.chosen) { value = page.fits(page.chosen) }
            Kinds(null, close, { items(fits) { n -> Item(trOf("editor-blocks-group-columns", "n" to n), onClick = { close(); page.group(page.chosen, n) }, lead = { Lead("columns-2") }) } }) { page.kindAll(page.chosen, it) }
        }
        Over.MoveAll -> PagePick(phone, tr("mobile-move-to"), page.id, close) { page.moveTo(page.chosen, it.id) }
        Over.Link -> LinkSheet(close) { to -> page.current?.let { page.link(it, to) } }
        else -> {}
    }
}

/** The notebook, the pages above, and this one. */
@Composable
private fun Trail(phone: Phone, page: PageState, modifier: Modifier) {
    val by = phone.tree.associateBy { it.id }
    val above = generateSequence(by[page.id]?.parent?.let(by::get)) { it.parent?.let(by::get) }.take(20).toList().reversed()
    val scroll = rememberScrollState()
    LaunchedEffect(above.size, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
    Row(modifier.horizontalScroll(scroll).padding(horizontal = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        @Composable fun step(text: String, last: Boolean, go: (() -> Unit)?) {
            Text(text, Modifier.clip(RoundedCornerShape(6.dp)).then(if (go != null) Modifier.clickable(onClick = go) else Modifier).padding(horizontal = 4.dp, vertical = 8.dp), if (last) colors.strong else colors.faint, maxLines = 1, style = MaterialTheme.typography.labelMedium)
            if (!last) Glyph("chevron-right", null, size = 12.dp, tint = colors.faint)
        }
        step(remember(phone.notebook) { phone.notebook?.name().orEmpty() }, false) { phone.home() }
        for (p in above) step(p.title.ifBlank { tr("mobile-untitled") }, false, if (p.section) null else ({ phone.go(Place.Page(p.id)) }))
        step(page.title.orEmpty().ifBlank { tr("mobile-untitled") }, true, null)
    }
}

/** The cover, the icon, the title and what is known of the page. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Top(phone: Phone, page: PageState, title: String) {
    val icon = page.icon
    // Over the edge of the cover, when there is one.
    val over = page.cover != null
    var choosing by remember { mutableStateOf(false) }
    if (choosing) Sheet({ choosing = false }) { IconChoice(phone, icon) { choosing = false; page.set { setIcon(page.id, it) } } }
    Column {
        page.cover?.let { CoverBand(phone, it, 118.dp) }
        Column(Modifier.middle(TEXT).padding(horizontal = 20.dp)) {
            if (icon != null) Box(Modifier.offset(y = if (over) (-26).dp else 0.dp).height(if (over) 30.dp else 56.dp).wrapContentHeight(Alignment.Top, true).then(if (page.writable) Modifier.clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button) { choosing = true } else Modifier)) { iconLook(icon, 52.dp) { Text(it, fontSize = 44.sp, lineHeight = 54.sp, softWrap = false, overflow = TextOverflow.Visible) } }
            Head(page, title)
            val edited = page.edited?.let { trOf("mobile-edited", "when" to ago(it)) }
            if (page.description != null || page.describing) Described(page)
            RowOf(phone, page.id, page.writable, page.edited)
            val shown = page.props.filter { it.shown }
            if (shown.isNotEmpty() || page.locked || edited != null) FlowRow(Modifier.padding(bottom = 12.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                if (page.locked) Chip(tr("mobile-page-locked"), "lock") { if (page.mayLock) page.set { lockPage(page.id, false) } }
                for (p in shown) {
                    val open = { if (page.writable) page.asking = p.id }
                    if (p.kind == "multi_select") for (v in p.chosen) Chip(v, on = true, onClick = open)
                    else if (p.kind == "checkbox") Chip("✓ ${p.name}", onClick = open)
                    else Chip("${p.name}: ${p.said}", onClick = open)
                }
                edited?.let { Chip(it) }
            }
        }
    }
}

/** What the page is about, under its title. */
@Composable
private fun Described(page: PageState) = Kept(page.description.orEmpty(), { v -> page.describing = false; page.set { describe(page.id, v) } }) { text, done, change ->
    val style = MaterialTheme.typography.bodyMedium.copy(color = colors.muted)
    val r = remember { FocusRequester() }
    val say = tr("editor-header-add-description-hint")
    LaunchedEffect(Unit) { if (page.describing) r.requestFocus() }
    BasicTextField(
        text, { change(it.replace('\n', ' ')) }, Modifier.fillMaxWidth().padding(bottom = 12.dp).focusRequester(r).semantics { contentDescription = say },
        enabled = page.writable, textStyle = style, cursorBrush = SolidColor(colors.accent),
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Done), keyboardActions = KeyboardActions(onDone = { done() }),
    ) { inner -> Box { if (text.isEmpty()) Text(say, style = style.copy(color = colors.faint)); inner() } }
}

@Composable
private fun Head(page: PageState, title: String) {
    val style = MaterialTheme.typography.headlineMedium.copy(color = colors.strong, fontFamily = serif, fontSize = 29.sp, lineHeight = 35.sp, fontWeight = androidx.compose.ui.text.font.FontWeight.Bold)
    val r = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        if (page.fresh) { page.fresh = false; r.requestFocus() }
    }
    val say = tr("mobile-title-hint")
    BasicTextField(
        title, { v -> if ('\n' in v) { page.rename(v.replace("\n", "")); page.tail() } else page.rename(v) },
        Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 12.dp).focusRequester(r).semantics { contentDescription = say },
        enabled = page.writable && page.chosen.isEmpty(), textStyle = style, cursorBrush = SolidColor(colors.accent),
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Next), keyboardActions = KeyboardActions(onNext = { page.tail() }),
    ) { inner -> Box { if (title.isEmpty()) Text(tr("mobile-untitled"), style = style.copy(color = colors.faint)); inner() } }
}

/** The dragged one takes the place of whoever it is over. */
private fun carry(page: PageState, drag: Dragged, list: LazyListState) {
    val id = drag.id ?: return
    val seen = list.layoutInfo.visibleItemsInfo
    val me = seen.firstOrNull { it.key == id } ?: return
    val middle = me.offset + drag.by + me.size / 2f
    val to = seen.firstOrNull { it.key != id && middle >= it.offset && middle < it.offset + it.size && page.lines.any { l -> l.key == it.key } } ?: return
    val (from, at) = page.lines.indexOfFirst { it.key == id } to page.lines.indexOfFirst { it.key == to.key }
    // Only past its middle, or two of different heights would dance.
    val past = if (at > from) middle > to.offset + to.size - me.size / 2f || middle > to.offset + to.size / 2f else middle < to.offset + to.size / 2f
    if (!past) return
    page.lines.add(at, page.lines.removeAt(from))
    drag.by += if (at > from) (me.offset - (to.offset + to.size - me.size)).toFloat() else (me.offset - to.offset).toFloat()
}

/**
 * A block with its gestures: slid, it is chosen, or goes in and out while it is written; held, its menu; held and moved, it
 * goes with the finger.
 */
@Composable
private fun Handled(phone: Phone, page: PageState, l: Line, drag: Dragged, list: LazyListState, onAsk: () -> Unit, content: @Composable () -> Unit) {
    val view = LocalView.current
    val choosing = page.chosen.isNotEmpty()
    val on = l.id in page.chosen
    val held = drag.id == l.key
    var slid by remember { mutableFloatStateOf(0f) }
    val x by animateFloatAsState(slid, label = "slid")
    val writing by rememberUpdatedState(page.focus == l.id)
    val back by animateColorAsState(if (held) colors.raised else if (on || page.focus == l.id && l.row.kind in setOf("todo", "bullet", "numbered", "toggle")) colors.accentSoft else colors.accentSoft.copy(alpha = 0f), label = "on")
    val count = { n: Int -> trOf("mobile-blocks-count", "n" to n) }
    val (choose, menu, up, down) = listOf(tr("mobile-choose"), tr("mobile-block-menu"), tr("mobile-block-up"), tr("mobile-block-down"))
    Row(
        Modifier.fillMaxWidth().rightClick(page.writable, onAsk).padding(horizontal = 10.dp).then(if (held) Modifier.shadow(12.dp, RoundedCornerShape(10.dp)) else Modifier).clip(RoundedCornerShape(10.dp)).background(back)
            .then(
                if (!page.writable) Modifier else Modifier.semantics {
                    customActions = listOf(
                        CustomAccessibilityAction(choose) { page.choose(l.id); true }, CustomAccessibilityAction(menu) { onAsk(); true },
                        CustomAccessibilityAction(up) { page.shift(l, -1); true }, CustomAccessibilityAction(down) { page.shift(l, 1); true },
                    )
                }.pointerInput(l) {
                    awaitEachGesture {
                        val start = awaitFirstDown(false, PointerEventPass.Initial)
                        // A pen on what is being written writes: Android turns it into text. A mouse chooses words.
                        if (start.isConsumed || writing && (start.type == PointerType.Stylus || start.type == PointerType.Mouse)) return@awaitEachGesture
                        var move = androidx.compose.ui.geometry.Offset.Zero
                        // Before anything: does it move, is it held, or is it only touched?
                        val still = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                            while (true) {
                                val c = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == start.id } ?: return@withTimeoutOrNull false
                                if (!c.pressed) return@withTimeoutOrNull false
                                move += c.positionChange()
                                if (move.getDistance() > viewConfiguration.touchSlop) return@withTimeoutOrNull true
                            }
                            @Suppress("UNREACHABLE_CODE") false
                        }
                        if (still == false) return@awaitEachGesture
                        if (still == true) {
                            // What slides sideways by itself keeps it.
                            if (l.row.kind in WIDE) return@awaitEachGesture
                            if (abs(move.x) < abs(move.y) * 1.4f || !phone.likes.slideBlock) return@awaitEachGesture
                            // To the right it is the tree that comes, unless there is something to do to the block.
                            if (move.x > 0 && !writing && page.chosen.isEmpty()) return@awaitEachGesture
                            while (true) {
                                val c = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == start.id } ?: break
                                move += c.positionChange()
                                c.consume()
                                slid = (move.x * .5f).coerceIn(-46.dp.toPx(), 46.dp.toPx())
                                if (!c.pressed) break
                            }
                            slid = 0f
                            if (abs(move.x) > 44.dp.toPx()) {
                                view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
                                if (writing) page.indent(l, if (move.x > 0) 1 else -1) else page.choose(l.id)
                            }
                            return@awaitEachGesture
                        }
                        // Held. In what is being written, the system chooses words.
                        if (writing) return@awaitEachGesture
                        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                        if (l.id in page.chosen) {
                            // Those chosen go together: to another place of the page, or to another app.
                            val ids = page.lines.map { it.id }.filter { it in page.chosen }
                            var text: String? = null
                            page.markdown(ids.toSet()) { text = it }
                            var to = 0f
                            while (true) {
                                val c = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == start.id } ?: break
                                to += c.positionChange().getDistance()
                                c.consume()
                                if (!c.pressed) { onAsk(); break }
                                val said = text
                                if (to > 10.dp.toPx() && said != null) { lend(view, said, said.trim().ifEmpty { count(ids.size) }, Carried(null, page.id, ids)); break }
                            }
                            return@awaitEachGesture
                        }
                        var far = 0f
                        val top = list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == l.key }?.offset ?: 0
                        drag.y = top + start.position.y
                        while (true) {
                            val c = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == start.id } ?: break
                            val by = c.positionChange().y
                            c.consume()
                            if (!c.pressed) break
                            far += by
                            if (drag.id == null && abs(far) > 10.dp.toPx()) { page.focus = null; page.was = page.lines.map { it.id }; drag.by = 0f; drag.id = l.key }
                            if (drag.id != null) {
                                drag.by += by
                                drag.y += by
                                carry(page, drag, list)
                            }
                        }
                        if (drag.id != null) { drag.id = null; page.placed(l) } else onAsk()
                    }
                },
            )
            .then(if (choosing) Modifier.pointerInput(l) {
                // Touching it anywhere chooses it, its text and its box too.
                awaitEachGesture {
                    val d = awaitFirstDown(false, PointerEventPass.Initial)
                    var move = 0f
                    while (true) {
                        val c = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == d.id } ?: break
                        move += c.positionChange().getDistance()
                        if (c.isConsumed) break
                        if (!c.pressed) { if (move < viewConfiguration.touchSlop) { c.consume(); page.choose(l.id) }; break }
                    }
                }
            } else Modifier)
            .graphicsLayer { translationX = x }.padding(horizontal = 10.dp),
        verticalAlignment = Alignment.Top,
    ) {
        AnimatedVisibility(choosing) {
            val ring by animateColorAsState(if (on) colors.accent else colors.faint, label = "ring")
            Box(Modifier.padding(top = 9.dp, end = 12.dp).size(20.dp).border(if (on) 6.dp else 1.5.dp, ring, CircleShape))
        }
        Box(Modifier.weight(1f)) { content() }
    }
}
