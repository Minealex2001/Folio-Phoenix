package app.folio.ui

import android.content.ClipData
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Point
import android.net.Uri
import android.view.DragEvent
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.folio.PageState
import app.folio.Phone
import app.folio.Sent
import app.folio.core.PageRow
import app.folio.core.tr
import app.folio.theirs
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull as within

/** What is on its way from one place of Folio, to another or to another app: a page of the tree, or blocks of a page. */
class Carried(val page: PageRow?, val from: String? = null, val blocks: List<String> = emptyList())

/** More than this does not fit in what Android passes from one app to another. */
private const val MOST = 200_000

/** Take [text] under the finger. Another app gets it as Markdown; Folio knows what it is. */
fun lend(view: View, text: String, label: String, what: Carried): Boolean =
    view.startDragAndDrop(ClipData.newPlainText("Folio", if (text.length > MOST) label else text), Shade(view, label), what, View.DRAG_FLAG_GLOBAL)

/** What goes with the finger: its name. */
private class Shade(view: View, label: String) : View.DragShadowBuilder(view) {
    private val dp = view.resources.displayMetrics.density
    private val words = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = 0xFFF1F0EA.toInt(); textSize = 14 * dp }
    private val back = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = 0xF0262822.toInt() }
    private val says = label.replace('\n', ' ').let { if (it.length > 40) it.take(39) + "…" else it }

    override fun onProvideShadowMetrics(size: Point, touch: Point) {
        size.set((words.measureText(says) + 28 * dp).toInt().coerceAtLeast(1), (38 * dp).toInt())
        touch.set((14 * dp).toInt(), size.y + (6 * dp).toInt())
    }

    override fun onDrawShadow(c: Canvas) {
        val h = 38 * dp
        c.drawRoundRect(0f, 0f, words.measureText(says) + 28 * dp, h, 12 * dp, 12 * dp, back)
        c.drawText(says, 14 * dp, h / 2 + 5 * dp, words)
    }
}

/**
 * A page of the tree: held, what can be done with it; held and moved, it is taken along. With a mouse it is taken at once.
 */
@Composable
fun Modifier.lifted(phone: Phone, p: PageRow, onHold: () -> Unit): Modifier {
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val hold by rememberUpdatedState(onHold)
    val name = p.title.ifBlank { tr("mobile-untitled") }
    return semantics { onLongClick { hold(); true } }.pointerInput(p.id, name) {
        awaitEachGesture {
            val d = awaitFirstDown(false, PointerEventPass.Initial)
            val mouse = d.type == PointerType.Mouse
            if (d.isConsumed || mouse && !currentEvent.buttons.isPrimaryPressed) return@awaitEachGesture
            var far = Offset.Zero
            if (!mouse) {
                val moved = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                    while (true) {
                        val c = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == d.id }
                        if (c == null || !c.pressed) break
                        far += c.positionChange()
                        if (far.getDistance() > viewConfiguration.touchSlop) break
                    }
                    true
                }
                if (moved == true) return@awaitEachGesture
                view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                far = Offset.Zero
            }
            // What it says is read while it begins to move.
            val nb = phone.notebook
            val text = scope.async(phone.calls) { runCatching { nb?.asMarkdown(p.id, emptyList()) }.getOrNull() }
            while (true) {
                val c = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == d.id } ?: return@awaitEachGesture
                // Before it is taken: what is consumed no longer says how far it went.
                far += c.positionChange()
                if (!mouse) c.consume() else if (!c.pressed) return@awaitEachGesture
                if (!c.pressed) { hold(); return@awaitEachGesture }
                if (far.getDistance() > viewConfiguration.touchSlop && !p.section) {
                    c.consume()
                    val said = runBlocking { within(250) { text.await() } }
                    if (lend(view, listOfNotNull("# $name", said?.ifBlank { null }).joinToString("\n\n"), name, Carried(p))) phone.treeOpen = false
                    return@awaitEachGesture
                }
            }
        }
    }
}

private val DragEvent.carried get() = localState as? Carried

/** What another app lets go here. Nothing of Folio's own, which whoever drags could name to have it read. */
private fun given(e: DragEvent, mine: String): Sent? {
    val c = e.clipData ?: return null
    val all = (0 until c.itemCount).map(c::getItemAt)
    val files = all.mapNotNull { it.uri }.filter { theirs(it, mine) }.take(30)
    val text = all.mapNotNull { i -> i.text?.toString() ?: i.uri?.takeIf { it.scheme == "http" || it.scheme == "https" }?.toString() }.joinToString("\n").trim()
    return Sent(text.take(MOST), files).takeIf { it.text.isNotEmpty() || files.isNotEmpty() }
}

/** Anywhere but on a page: it is asked where it goes, as when it is shared. */
@Composable
fun Modifier.droppedOn(phone: Phone): Modifier {
    val screen = LocalActivity.current
    val target = remember(phone, screen) {
        object : DragAndDropTarget {
            override fun onDrop(event: DragAndDropEvent): Boolean {
                val e = event.toAndroidDragEvent()
                if (e.carried != null || !phone.writes) return false
                // The leave to read them lasts as long as the window.
                screen?.requestDragAndDropPermissions(e)
                phone.sent = given(e, screen?.packageName ?: return false) ?: return false
                return true
            }
        }
    }
    return dragAndDropTarget({ it.toAndroidDragEvent().carried == null }, target)
}

/** On a page: between two of its blocks, where the line says. */
@Composable
fun Modifier.dropsIn(phone: Phone, page: PageState, list: LazyListState): Modifier {
    val screen = LocalActivity.current
    var at by remember(page) { mutableStateOf<Float?>(null) }
    val here = remember { arrayOfNulls<LayoutCoordinates>(1) }
    val target = remember(page, screen) {
        object : DragAndDropTarget {
            /** The block it goes after, and where it ends. */
            fun after(e: DragEvent): Pair<String, Float>? {
                val c = here[0] ?: return null
                val y = c.localPositionOf(c.findRootCoordinates(), Offset(e.x, e.y)).y
                val seen = list.layoutInfo.visibleItemsInfo.mapNotNull { i -> page.lines.firstOrNull { it.key == i.key }?.let { it.id to i } }
                val (id, i) = seen.lastOrNull { (_, i) -> i.offset + i.size / 2f < y } ?: seen.firstOrNull() ?: return null
                return id to (i.offset + i.size).toFloat()
            }

            override fun onMoved(event: DragAndDropEvent) { at = after(event.toAndroidDragEvent())?.second }
            override fun onExited(event: DragAndDropEvent) { at = null }
            override fun onEnded(event: DragAndDropEvent) { at = null }

            override fun onDrop(event: DragAndDropEvent): Boolean {
                val e = event.toAndroidDragEvent()
                val to = after(e)?.first
                at = null
                val c = e.carried
                if (c != null) {
                    if (c.page != null) page.dropPage(to, c.page) else if (c.from == page.id) page.dropBlocks(to ?: return false, c.blocks) else return false
                    return true
                }
                val mine = screen?.packageName ?: return false
                val leave = screen.requestDragAndDropPermissions(e)
                val s = given(e, mine) ?: return false.also { leave?.release() }
                page.dropped(screen.applicationContext, to, s) { leave?.release() }
                return true
            }
        }
    }
    val line = colors.accent
    return onGloballyPositioned { here[0] = it }
        .drawWithContent {
            drawContent()
            at?.let { y -> val w = minOf(size.width, 740.dp.toPx()); drawRoundRect(line, Offset((size.width - w) / 2 + 10.dp.toPx(), y - 1.dp.toPx()), Size(w - 20.dp.toPx(), 2.dp.toPx()), CornerRadius(1.dp.toPx())) }
        }
        .dragAndDropTarget({ page.writable && it.toAndroidDragEvent().carried.let { c -> c == null || c.page?.id != page.id } }, target)
}
