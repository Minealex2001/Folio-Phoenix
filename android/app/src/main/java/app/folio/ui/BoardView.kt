package app.folio.ui

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.view.MotionEvent
import android.view.View
import app.folio.core.Board
import app.folio.core.BoardLine
import app.folio.core.BoardNode
import app.folio.core.Ink
import java.util.UUID
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** What the finger or the pen does. */
enum class Hold { Pen, Marker, Eraser, Hand, Pick }

/**
 * The button of the pen. Samsung's phones say what the pen does with it held down with numbers of their own instead of
 * Android's: they are put right before anybody else sees them.
 */
object PenButton {
    var down = false
        private set

    fun right(e: MotionEvent) {
        val (plain, held) = when (e.actionMasked) {
            211 -> MotionEvent.ACTION_DOWN to true
            212 -> MotionEvent.ACTION_UP to true
            213 -> MotionEvent.ACTION_MOVE to true
            else -> e.actionMasked to (e.buttonState and (MotionEvent.BUTTON_STYLUS_PRIMARY or MotionEvent.BUTTON_STYLUS_SECONDARY) != 0)
        }
        if (plain != e.actionMasked) e.action = plain
        if (plain == MotionEvent.ACTION_DOWN || held) down = held
    }
}

/** The colours it is drawn with. */
class Inks(val back: Int, val dots: Int, val card: Int, val line: Int, val edge: Int, val text: Int, val pick: Int, val dark: Boolean)

/** From a card to what turns it. */
private const val STEM = 30

/** A canvas: drawn whole, moved with the fingers and drawn on with the pen (or with a finger, if there is none). */
@SuppressLint("ViewConstructor")
class BoardView(c: Context, private val still: Boolean) : View(c) {
    private class Drawn(val ink: Ink, val runs: List<Pair<Float, Path>>, val box: RectF)

    private val dp = resources.displayMetrics.density
    private var frames = emptyList<BoardNode>()
    private var nodes = emptyList<BoardNode>()
    private var lines = emptyList<BoardLine>()
    private var inks = emptyList<Drawn>()
    private var around: RectF? = null
    private var shown = false
    private var framed = false

    var paints = Inks(0, 0, 0, 0, 0, 0, 0, false)
        set(v) { field = v; invalidate() }
    var hold = Hold.Pen
    var color = "#000000"
    var thick = 2.5f
    var wide = 16f
    /** Cards, strokes and arrows, whichever they are. */
    var chosen = emptySet<String>()
        set(v) { if (field != v) { field = v; invalidate() } }
    /** With a pen at hand, the fingers only move the canvas. */
    var fingers = true
    var picture: (String) -> Bitmap? = { null }
    var onInk: (Ink, List<Float>) -> Unit = { _, _ -> }
    var onRub: (List<String>) -> Unit = {}
    var onPen: () -> Unit = {}
    var onChoose: (Set<String>) -> Unit = {}
    var onMove: (Set<String>, Float, Float) -> Unit = { _, _, _ -> }
    var onSize: (String, Float, Float) -> Unit = { _, _, _ -> }
    var onTurn: (String, Float) -> Unit = { _, _ -> }
    /** Touched twice, or once if nothing is done with it here. */
    var onOpen: (BoardNode) -> Unit = {}

    // Where the canvas is seen from: a point of it is at `p * scale + (dx, dy)`.
    private var scale = 1f
    private var dx = 0f
    private var dy = 0f

    fun show(b: Board) {
        frames = b.frames
        nodes = b.nodes
        lines = b.lines
        val had = inks.associateBy { it.ink.id }
        // Those just drawn stay until the notebook has them.
        inks = b.inks.map { i -> had[i.id]?.takeIf { it.ink == i } ?: drawn(i) }
        around = b.around.takeIf { it.size == 4 }?.let { RectF(it[0], it[1], it[2], it[3]) }
        shown = true
        if (take != Take.Move && take != Take.Size) settle()
        if (!framed || still) fit()
        invalidate()
    }

    /** All of it on the screen. */
    fun fit() {
        // Not before it is known what there is.
        if (width == 0 || !shown) return
        framed = true
        val r = around
        if (r == null) {
            scale = dp
            dx = width / 2f
            dy = height / 2f
        } else {
            val pad = (if (still) 14 else 28) * dp
            scale = min((width - 2 * pad) / max(r.width(), 1f), (height - 2 * pad) / max(r.height(), 1f)).coerceIn(.05f * dp, 1.2f * dp)
            dx = width / 2f - r.centerX() * scale
            dy = height / 2f - r.centerY() * scale
        }
        invalidate()
    }

    /** Where the middle of the screen is on the canvas. */
    fun middle() = (width / 2f - dx) / scale to (height / 2f - dy) / scale

    override fun onSizeChanged(w: Int, h: Int, ow: Int, oh: Int) {
        if (!framed || still) fit()
    }

    private fun drawn(i: Ink): Drawn {
        val p = i.points
        val n = p.size / 2
        val runs = mutableListOf<Pair<Float, Path>>()
        val box = RectF(p[0], p[1], p[0], p[1])
        for (k in 1 until n) box.union(p[2 * k], p[2 * k + 1])
        if (n == 1) runs += i.widths[0] to Path().apply { moveTo(p[0], p[1]); lineTo(p[0] + .01f, p[1]) }
        else if (i.widths.size != n) runs += i.widths[0] to Path().apply { moveTo(p[0], p[1]); for (k in 1 until n) lineTo(p[2 * k], p[2 * k + 1]) }
        else {
            // Those of one width together: a few paths, however long it is.
            val by = LinkedHashMap<Float, Path>()
            var last = -1f
            for (k in 1 until n) {
                val w = i.widths[k]
                val path = by.getOrPut(w) { Path() }
                if (w != last) path.moveTo(p[2 * k - 2], p[2 * k - 1])
                path.lineTo(p[2 * k], p[2 * k + 1])
                last = w
            }
            by.forEach { (w, path) -> runs += w to path }
        }
        val most = i.widths.max()
        box.inset(-most, -most)
        return Drawn(i, runs, box)
    }

    // -- drawing it

    private val pen = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND }
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val words = TextPaint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val photo = Paint(Paint.FILTER_BITMAP_FLAG)

    override fun onDraw(c: Canvas) {
        c.drawColor(paints.back)
        val step = 28f * scale
        if (step > 12 * dp) {
            fill.color = paints.dots
            var x = dx % step
            while (x < width) { var y = dy % step; while (y < height) { c.drawCircle(x, y, 1.1f * dp, fill); y += step }; x += step }
        }
        c.save()
        c.translate(dx, dy)
        c.scale(scale, scale)
        val seen = RectF(-dx / scale, -dy / scale, (width - dx) / scale, (height - dy) / scale)
        for (n in frames) if (seen.intersects(n.x, n.y, n.x + n.width, n.y + n.height)) node(c, now(n), true)
        for (i in inks) if (i.ink.id !in rubbed && (i.ink.id in carried || RectF.intersects(seen, i.box))) {
            if (i.ink.id in carried) { c.save(); c.translate(byX, byY); ink(c, i); c.restore() } else ink(c, i)
        }
        live?.let { ink(c, drawn(it)) }
        for (l in lines) line(c, l)
        for (n in nodes) node(c, now(n), false)
        picked(c)
        c.restore()
        if (rubbing) {
            pen.color = paints.edge
            pen.strokeWidth = 1.5f * dp
            c.drawCircle(at[0], at[1], RUB * dp, pen)
        }
    }

    /** Black on a dark canvas, or white on a light one, is the colour of the text. */
    private fun shown(hex: String): Int {
        val v = parse(hex) ?: return paints.text
        val l = (.2126f * Color.red(v) + .7152f * Color.green(v) + .0722f * Color.blue(v)) / 255f
        return if ((paints.dark && l < .16f) || (!paints.dark && l > .96f)) paints.text else v
    }

    private fun parse(hex: String?): Int? = hex?.let { runCatching { Color.parseColor(it) }.getOrNull() }

    private fun ink(c: Canvas, i: Drawn) {
        pen.color = shown(i.ink.color)
        if (i.ink.marker) pen.alpha = 90
        for ((w, p) in i.runs) { pen.strokeWidth = max(w, .6f * dp / scale); c.drawPath(p, pen) }
    }

    /** A card where the finger has it. */
    private fun now(n: BoardNode) = when {
        n.id !in carried -> n
        turn != 0f || take == Take.Turn -> n.copy(turned = n.turned + turn)
        take == Take.Size || sized -> larger(n)
        else -> n.copy(x = n.x + byX, y = n.y + byY)
    }

    /** Its first corner stays where it is, turned or not. */
    private fun larger(n: BoardNode): BoardNode {
        val (dx, dy) = spun(byX, byY, -n.turned)
        val (w, h) = max(40f, n.width + dx) to max(30f, n.height + dy)
        val (mx, my) = spun((w - n.width) / 2, (h - n.height) / 2, n.turned)
        return n.copy(x = n.x + n.width / 2 + mx - w / 2, y = n.y + n.height / 2 + my - h / 2, width = w, height = h)
    }

    /** What is chosen, and the rectangle that chooses. */
    private fun picked(c: Canvas) {
        pen.color = paints.pick
        pen.strokeWidth = 2f * dp / scale
        val out = 4 * dp / scale
        for (n in frames + nodes) if (n.id in chosen) now(n).let { m ->
            c.save()
            if (m.turned != 0f) c.rotate(m.turned, m.x + m.width / 2, m.y + m.height / 2)
            c.drawRoundRect(m.x - out, m.y - out, m.x + m.width + out, m.y + m.height + out, 2 * out, 2 * out, pen)
            if (corner() == n) {
                fill.color = paints.pick
                c.drawCircle(m.x + m.width + out, m.y + m.height + out, 7 * dp / scale, fill)
                if (turns(n)) {
                    val x = m.x + m.width / 2
                    c.drawLine(x, m.y - out, x, m.y - STEM * dp / scale, pen)
                    c.drawCircle(x, m.y - STEM * dp / scale, 7 * dp / scale, fill)
                }
            }
            c.restore()
        }
        for (i in inks) if (i.ink.id in chosen) {
            val by = i.ink.id in carried
            val b = RectF(i.box).apply { inset(-out, -out); if (by) offset(byX, byY) }
            c.drawRoundRect(b, 2 * out, 2 * out, pen)
        }
        if (take == Take.Lasso) {
            val r = lasso()
            c.drawRect(r, pen)
            fill.color = paints.pick
            fill.alpha = 30
            c.drawRect(r, fill)
        }
    }

    private fun line(c: Canvas, l: BoardLine) {
        val p = if (sized || take == Take.Size || take == Take.Turn || turn != 0f || (l.from !in carried && l.to !in carried)) l.points else {
            // Its ends go with their cards, and what is between them, as far as it is near.
            val last = max(1, l.points.size / 2 - 1).toFloat()
            l.points.mapIndexed { i, v -> val t = i / 2 / last; v + (if (i % 2 == 0) byX else byY) * ((if (l.from in carried) 1 - t else 0f) + if (l.to in carried) t else 0f) }
        }
        if (p.size < 4) return
        val color = if (l.id in chosen) paints.pick else l.color?.let(::shown) ?: paints.edge
        pen.color = color
        pen.strokeWidth = 1.8f
        c.drawPath(Path().apply { moveTo(p[0], p[1]); for (k in 1 until p.size / 2) lineTo(p[2 * k], p[2 * k + 1]) }, pen)
        fill.color = color
        fun tip(x: Float, y: Float, fx: Float, fy: Float) {
            val a = atan2(y - fy, x - fx)
            c.drawPath(Path().apply { moveTo(x, y); for (s in listOf(2.65f, -2.65f)) lineTo(x + 11 * cos(a + s), y + 11 * sin(a + s)); close() }, fill)
        }
        val e = p.size
        if (l.toArrow) tip(p[e - 2], p[e - 1], p[e - 4], p[e - 3])
        if (l.fromArrow) tip(p[0], p[1], p[2], p[3])
        if (l.label.isNotEmpty()) {
            words.textSize = 12f
            words.color = paints.text
            // Halfway: a straight one has only its two ends.
            val (a, b) = (e / 2 - 1) / 2 * 2 to e / 4 * 2
            val (x, y) = (p[a] + p[b]) / 2 to (p[a + 1] + p[b + 1]) / 2
            val w = words.measureText(l.label)
            fill.color = paints.back
            c.drawRoundRect(x - w / 2 - 5, y - 9, x + w / 2 + 5, y + 9, 4f, 4f, fill)
            c.drawText(l.label, x - w / 2, y + 4, words)
        }
    }

    private val texts = HashMap<BoardNode, StaticLayout>()

    private fun node(c: Canvas, n: BoardNode, frame: Boolean) {
        c.save()
        if (n.turned != 0f) c.rotate(n.turned, n.x + n.width / 2, n.y + n.height / 2)
        val r = RectF(n.x, n.y, n.x + n.width, n.y + n.height)
        val own = parse(if (paints.dark) n.dark else n.light)
        val outline = Path().apply {
            when (n.look) {
                "ellipse" -> addOval(r, Path.Direction.CW)
                "diamond" -> { moveTo(r.centerX(), r.top); lineTo(r.right, r.centerY()); lineTo(r.centerX(), r.bottom); lineTo(r.left, r.centerY()); close() }
                "triangle" -> { moveTo(r.centerX(), r.top); lineTo(r.right, r.bottom); lineTo(r.left, r.bottom); close() }
                else -> addRoundRect(r, if (frame) 10f else 8f, if (frame) 10f else 8f, Path.Direction.CW)
            }
        }
        fill.color = own ?: paints.card
        if (frame) fill.alpha = if (own != null) 40 else 90
        c.drawPath(outline, fill)
        pen.color = own ?: paints.line
        pen.strokeWidth = 1.2f
        c.drawPath(outline, pen)
        val b = n.picture?.let(picture)
        // A web shows its picture over what it says of itself.
        val half = n.kind == "link" && b != null
        if (half) {
            c.save()
            c.clipPath(outline)
            val t = RectF(r.left, r.top, r.right, r.top + r.height() * .56f)
            c.clipRect(t)
            val k = max(t.width() / b!!.width, t.height() / b.height)
            c.drawBitmap(b, null, RectF(t.centerX() - b.width * k / 2, t.centerY() - b.height * k / 2, t.centerX() + b.width * k / 2, t.centerY() + b.height * k / 2), photo)
            c.restore()
        }
        if (b != null && !half) {
            c.save()
            c.clipPath(outline)
            val k = max(r.width() / b.width, r.height() / b.height)
            c.drawBitmap(b, null, RectF(r.centerX() - b.width * k / 2, r.centerY() - b.height * k / 2, r.centerX() + b.width * k / 2, r.centerY() + b.height * k / 2), photo)
            c.restore()
        } else if (n.text.isNotBlank()) {
            val bright = own?.let { (.2126f * Color.red(it) + .7152f * Color.green(it) + .0722f * Color.blue(it)) / 255f }
            val l = texts.getOrPut(n) {
                StaticLayout.Builder.obtain(n.text, 0, n.text.length, TextPaint(words).apply { textSize = if (frame) 13f else 14f }, max(1, (n.width - 20).toInt()))
                    .setAlignment(if (n.look == "rectangle") Layout.Alignment.ALIGN_NORMAL else Layout.Alignment.ALIGN_CENTER).setMaxLines(max(1, (((if (n.kind == "link" && n.picture != null) n.height * .44f else n.height) - 14) / 17).toInt())).setEllipsize(android.text.TextUtils.TruncateAt.END).build()
            }
            l.paint.color = if (bright == null || frame) paints.text else if (bright > .5f) 0xFF1F2420.toInt() else Color.WHITE
            c.translate(n.x + 10, if (frame) n.y + 8 else if (half) n.y + n.height * .56f + 7 else if (n.look == "rectangle") n.y + 9 else n.y + (n.height - l.height) / 2)
            l.draw(c)
        }
        c.restore()
    }

    // -- choosing and moving

    private enum class Take { None, Wait, Move, Size, Turn, Lasso }
    private var take = Take.None
    private var hit: String? = null
    private val from = FloatArray(4)
    private var byX = 0f
    private var byY = 0f
    private var carried = emptySet<String>()
    /** What is carried was made larger, not moved, and the notebook does not have it yet. */
    private var sized = false
    /** Degrees, while it is turned. */
    private var turn = 0f
    private var tapped: String? = null
    private var tappedAt = 0L

    /** A card, with those of its group. */
    private fun kin(id: String): Set<String> = (nodes + frames).firstOrNull { it.id == id }?.group?.let { g -> (nodes + frames).filter { it.group == g }.map { it.id }.toSet() } ?: setOf(id)

    private fun settle() { carried = emptySet(); byX = 0f; byY = 0f; sized = false; turn = 0f }
    private fun lasso() = RectF(min(from[0], from[2]), min(from[1], from[3]), max(from[0], from[2]), max(from[1], from[3]))

    /** The card whose corner can be pulled: the only one chosen. */
    private fun corner() = chosen.singleOrNull()?.let { id -> (nodes + frames).firstOrNull { it.id == id && !it.locked } }

    private fun turns(n: BoardNode) = n.kind != "frame"

    /** Turned by [by] degrees around nothing. */
    private fun spun(x: Float, y: Float, by: Float): Pair<Float, Float> {
        val a = Math.toRadians(by.toDouble())
        return (x * cos(a) - y * sin(a)).toFloat() to (x * sin(a) + y * cos(a)).toFloat()
    }

    /** Where a point of the card is, [x] and [y] from its middle. */
    private fun spot(n: BoardNode, x: Float, y: Float) = spun(x, y, n.turned).let { (a, b) -> n.x + n.width / 2 + a to n.y + n.height / 2 + b }

    private fun inside(n: BoardNode, x: Float, y: Float): Boolean {
        val a = Math.toRadians(-n.turned.toDouble())
        val (cx, cy) = n.x + n.width / 2 to n.y + n.height / 2
        val u = (x - cx) * cos(a) - (y - cy) * sin(a)
        val v = (x - cx) * sin(a) + (y - cy) * cos(a)
        return Math.abs(u) <= n.width / 2 && Math.abs(v) <= n.height / 2
    }

    /** What is under a finger. A frame, only if it is chosen or by its edge or name: what is inside goes first. */
    private fun under(x: Float, y: Float): String? {
        val r = 14 * dp / scale
        nodes.lastOrNull { inside(it, x, y) }?.let { return it.id }
        inks.lastOrNull { near(it.ink, x, y, x, y, r) }?.let { return it.ink.id }
        lines.firstOrNull { l -> l.points.size >= 4 && near(Ink("", l.points, listOf(2f), "", false), x, y, x, y, r) }?.let { return it.id }
        return frames.lastOrNull { inside(it, x, y) && (it.id in chosen || y < it.y + 30 || min(min(x - it.x, it.x + it.width - x), it.y + it.height - y) < r) }?.id
    }

    private fun pick(sx: Float, sy: Float) {
        val (x, y) = (sx - dx) / scale to (sy - dy) / scale
        settle()
        from[0] = x; from[1] = y; from[2] = x; from[3] = y
        val c = corner()
        val near = 26 * dp / scale
        fun at(p: Pair<Float, Float>) = hypot(x - p.first, y - p.second) < near
        take = when {
            c == null -> Take.Wait
            at(spot(c, c.width / 2, c.height / 2)) -> Take.Size
            turns(c) && at(spot(c, 0f, -c.height / 2 - STEM * dp / scale)) -> Take.Turn
            else -> Take.Wait
        }
        if (take != Take.Wait) carried = setOfNotNull(c?.id)
        hit = if (take != Take.Wait) null else under(x, y)
    }

    private fun drag(sx: Float, sy: Float) {
        from[2] = (sx - dx) / scale
        from[3] = (sy - dy) / scale
        val (bx, by) = from[2] - from[0] to from[3] - from[1]
        if (take == Take.Wait && hypot(bx, by) * scale > 8 * dp) {
            val h = hit
            take = if (h == null) Take.Lasso else Take.Move
            if (h != null) {
                if (h !in chosen) { chosen = kin(h); onChoose(chosen) }
                val boxes = frames.filter { it.id in chosen && !it.locked }.map { RectF(it.x, it.y, it.x + it.width, it.y + it.height) }
                val within = (nodes + frames).filter { n -> n.id in chosen || boxes.any { it.contains(n.x, n.y, n.x + n.width, n.y + n.height) } }
                carried = within.filter { !it.locked }.map { it.id }.toSet() + inks.map { it.ink.id }.filter { it in chosen }
            }
        }
        if (take == Take.Move || take == Take.Size) { byX = bx; byY = by }
        if (take == Take.Turn) corner()?.let { n ->
            val (cx, cy) = n.x + n.width / 2 to n.y + n.height / 2
            val to = Math.toDegrees(atan2(from[3] - cy, from[2] - cx).toDouble()).toFloat() + 90
            // It stops at every 15 degrees.
            val step = Math.round(to / 15) * 15f
            turn = (if (Math.abs(to - step) < 4) step else to) - n.turned
        }
        invalidate()
    }

    private fun let() {
        when (take) {
            Take.Wait -> {
                val now = android.os.SystemClock.uptimeMillis()
                // A frame, by its empty inside too when it is only touched.
                val h = hit ?: frames.lastOrNull { inside(it, from[0], from[1]) }?.id
                val twice = h != null && h == tapped && now - tappedAt < 350
                tapped = h
                tappedAt = now
                if (twice) (nodes + frames).firstOrNull { it.id == h }?.let(onOpen) else onChoose(h?.let(::kin).orEmpty())
            }
            Take.Move -> if (carried.isNotEmpty()) onMove(chosen, byX, byY)
            Take.Size -> corner()?.let { n -> sized = true; val m = now(n); if (byX != 0f || byY != 0f) onSize(n.id, m.width, m.height) else settle() }
            Take.Turn -> corner()?.let { n -> if (Math.abs(turn) > .5f) onTurn(n.id, turn) else settle() }
            Take.Lasso -> {
                val r = lasso()
                onChoose(
                    (nodes.filter { RectF.intersects(r, RectF(it.x, it.y, it.x + it.width, it.y + it.height)) } + frames.filter { r.contains(it.x, it.y, it.x + it.width, it.y + it.height) }).map { it.id }.toSet() +
                        inks.map { it.ink }.filter { i -> (0 until i.points.size / 2).any { r.contains(i.points[2 * it], i.points[2 * it + 1]) } }.map { it.id },
                )
            }
            Take.None -> {}
        }
        take = Take.None
    }

    // -- touching it

    private var live: Ink? = null
    private val line = ArrayList<Float>()
    private val press = ArrayList<Float>()
    private var rubbing = false
    private val rubbed = HashSet<String>()
    private val at = FloatArray(2)
    /** The pointer that draws; -1: none. */
    private var hand = -1
    private var penDown = false
    private var last: FloatArray? = null
    /** With the hand: one finger that has not moved yet. */
    private var touch: Pair<Float, Float>? = null

    private fun stylus(e: MotionEvent, i: Int) = e.getToolType(i) == MotionEvent.TOOL_TYPE_STYLUS || e.getToolType(i) == MotionEvent.TOOL_TYPE_ERASER

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (still) return false
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                parent?.requestDisallowInterceptTouchEvent(true)
                val i = e.actionIndex
                if (stylus(e, i)) {
                    // Everything the pen says, not only once for each frame.
                    if (android.os.Build.VERSION.SDK_INT >= 30) requestUnbufferedDispatch(android.view.InputDevice.SOURCE_CLASS_POINTER)
                    drop()
                    penDown = true
                    last = null
                    onPen()
                    if (hold == Hold.Hand) { last = middle(e); touch = e.getX(i) to e.getY(i) } else start(e, i, e.getToolType(i) == MotionEvent.TOOL_TYPE_ERASER || PenButton.down || hold == Hold.Eraser)
                } else if (!penDown) {
                    if (e.pointerCount == 1 && (hold == Hold.Pick || fingers && hold != Hold.Hand)) start(e, i, hold == Hold.Eraser)
                    else { drop(); last = middle(e); touch = (e.getX(i) to e.getY(i)).takeIf { e.pointerCount == 1 && hold == Hold.Hand } }
                }
            }
            MotionEvent.ACTION_MOVE -> {
                val i = if (hand >= 0) e.findPointerIndex(hand) else -1
                if (i >= 0 && take != Take.None) drag(e.getX(i), e.getY(i))
                else if (i >= 0) {
                    for (h in 0 until e.historySize) more(e.getHistoricalX(i, h), e.getHistoricalY(i, h), e.getHistoricalPressure(i, h))
                    more(e.getX(i), e.getY(i), e.getPressure(i))
                    seen()
                } else last?.let { a ->
                    val b = middle(e)
                    touch?.let { if (hypot(b[0] - it.first, b[1] - it.second) > 8 * dp) touch = null else return true }
                    if (a[3] == b[3]) {
                        val k = if (a[2] > 0 && b[2] > 0) (scale * b[2] / a[2]).coerceIn(.05f * dp, 8f * dp) / scale else 1f
                        dx = b[0] - (a[0] - dx) * k
                        dy = b[1] - (a[1] - dy) * k
                        scale *= k
                        invalidate()
                    }
                    last = b
                }
            }
            MotionEvent.ACTION_POINTER_UP -> {
                if (e.getPointerId(e.actionIndex) == hand) finish()
                else if (last != null) last = middle(e, e.actionIndex)
                if (stylus(e, e.actionIndex)) penDown = false
            }
            MotionEvent.ACTION_UP -> {
                touch?.let { (x, y) -> val id = under((x - dx) / scale, (y - dy) / scale); nodes.firstOrNull { it.id == id }?.let(onOpen) }
                touch = null
                finish(); last = null; penDown = false
            }
            MotionEvent.ACTION_CANCEL -> { touch = null; drop(); last = null; penDown = false }
        }
        return true
    }

    /** The middle of the fingers, how far they are from it, and how many they are. */
    private fun middle(e: MotionEvent, but: Int = -1): FloatArray {
        val l = (0 until e.pointerCount).filter { it != but }
        val x = l.map { e.getX(it) }.average().toFloat()
        val y = l.map { e.getY(it) }.average().toFloat()
        return floatArrayOf(x, y, l.map { hypot(e.getX(it) - x, e.getY(it) - y) }.average().toFloat(), l.size.toFloat())
    }

    private fun start(e: MotionEvent, i: Int, rub: Boolean) {
        hand = e.getPointerId(i)
        if (hold == Hold.Pick && !rub) return pick(e.getX(i), e.getY(i))
        rubbing = rub
        line.clear()
        press.clear()
        knows = stylus(e, i)
        more(e.getX(i), e.getY(i), e.getPressure(i))
        seen()
    }

    /** Whether it is known how hard it is pressed: a finger does not say. */
    private var knows = false

    private fun more(sx: Float, sy: Float, p: Float) {
        val (x, y) = (sx - dx) / scale to (sy - dy) / scale
        if (rubbing) {
            val r = RUB * dp / scale
            // Between one point and the next too: the hand is faster than the screen.
            val (fx, fy) = if (line.isEmpty()) x to y else line[0] to line[1]
            for (i in inks) if (i.ink.id !in rubbed && RectF(i.box).apply { inset(-r, -r) }.let { b -> b.contains(x, y) || b.intersects(min(x, fx), min(y, fy), max(x, fx) + .01f, max(y, fy) + .01f) } && near(i.ink, fx, fy, x, y, r)) rubbed += i.ink.id
            line.clear(); line += x; line += y
            at[0] = sx; at[1] = sy
            return
        }
        val n = line.size
        if (n >= 2 && hypot(x - line[n - 2], y - line[n - 1]) < .6f * dp / scale) return
        line += x
        line += y
        // The hand does not tremble as much as the pen says.
        press += if (press.isEmpty()) p.coerceIn(0f, 1f) else press.last() * .6f + p.coerceIn(0f, 1f) * .4f
    }

    /** Whether a stroke passes nearer than [r] to the way from one point to the other. */
    private fun near(i: Ink, ax: Float, ay: Float, bx: Float, by: Float, r: Float): Boolean {
        val steps = max(1, (hypot(bx - ax, by - ay) / max(r * .5f, .01f)).toInt()).coerceAtMost(64)
        val p = i.points
        val far = r + i.widths.max() / 2
        for (s in 0..steps) {
            val x = ax + (bx - ax) * s / steps
            val y = ay + (by - ay) * s / steps
            if (p.size == 2 && hypot(p[0] - x, p[1] - y) <= far) return true
            for (k in 2 until p.size step 2) {
                val (ux, uy) = p[k] - p[k - 2] to p[k + 1] - p[k - 1]
                val d = ux * ux + uy * uy
                val t = if (d == 0f) 0f else (((x - p[k - 2]) * ux + (y - p[k - 1]) * uy) / d).coerceIn(0f, 1f)
                if (hypot(p[k - 2] + ux * t - x, p[k - 1] + uy * t - y) <= far) return true
            }
        }
        return false
    }

    private fun seen() {
        if (!rubbing) live = now("live")
        invalidate()
    }

    private fun now(id: String): Ink {
        val marker = hold == Hold.Marker
        val n = line.size / 2
        // As the core does (`Stroke::widths`).
        val w = if (knows && !marker && n > 1) press.map { thick * (.4f + Math.round(it * 8) / 8f * 1.2f) } else listOf(if (marker) wide else thick)
        return Ink(id, line.toList(), w, color, marker)
    }

    private fun finish() {
        if (hand < 0) return
        hand = -1
        if (take != Take.None) let()
        else if (rubbing) {
            rubbing = false
            if (rubbed.isNotEmpty()) {
                val ids = rubbed.toList()
                inks = inks.filter { it.ink.id !in rubbed }
                rubbed.clear()
                onRub(ids)
            }
        } else if (line.isNotEmpty()) {
            val i = now(UUID.randomUUID().toString())
            live = null
            inks = inks + drawn(i)
            onInk(i, if (knows && !i.marker) press.toList() else emptyList())
        }
        invalidate()
    }

    private fun drop() {
        hand = -1
        if (take != Take.None) { take = Take.None; settle() }
        live = null
        rubbing = false
        rubbed.clear()
        invalidate()
    }

    private companion object {
        const val RUB = 12f
    }
}
