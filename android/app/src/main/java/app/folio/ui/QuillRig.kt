package app.folio.ui

import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PathMeasure
import android.graphics.Shader
import android.graphics.Typeface
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Easing
import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asAndroidPath
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.PathParser
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.random.Random

/*
 * Quill with springs: each gesture says where every part goes, and the springs join it to the one before. The numbers are those of
 * the mockup (`REST`, `POSE` and `PROPS` of crates/ui/mockup/asistente/index.html): change them there and here. All of it is
 * drawn over a 200 by 200 box, and nothing is made while it is drawn.
 */

enum class Pose { Idle, Listen, Think, Search, Speak, Done, Fail, Ask, Write, Call, Sleep, Poke }

/** What Quill takes out. [worn]: he puts it on. */
enum class Prop(val worn: Boolean = false) {
    Torch, Phone, Alarm, Timer, Mute, Speaker, Music(true), Plane, Calendar, Check, Book, Pin, Umbrella, Sun(true), Camera, Pencil, Window, Lock
}

/** The four colours of Quill and of what shines around him. */
@Immutable
class Hues(val a: Int, val b: Int, val c: Int, val d: Int) {
    companion object {
        private fun of(vararg v: Int) = Hues(rgb(v[0], v[1], v[2]), rgb(v[3], v[4], v[5]), rgb(v[6], v[7], v[8]), rgb(v[9], v[10], v[11]))
        private fun rgb(r: Int, g: Int, b: Int) = (0xFF shl 24) or (r shl 16) or (g shl 8) or b
        private val moss = of(169, 192, 106, 222, 232, 160, 92, 150, 104, 216, 190, 98)
        private val blue = of(143, 182, 217, 200, 226, 245, 92, 128, 190, 150, 205, 200)
        private val violet = of(185, 165, 230, 226, 212, 250, 128, 120, 214, 222, 160, 200)

        /** Those of the accent, as it is over dark: one of the three of the mockup, or its neighbours in the wheel. */
        fun of(name: String, accent: Color): Hues = when (name) {
            "green" -> moss
            "blue" -> blue
            "violet" -> violet
            else -> {
                val h = FloatArray(3)
                android.graphics.Color.colorToHSV(accent.toArgb(), h)
                fun turned(by: Float, s: Float, v: Float) = android.graphics.Color.HSVToColor(floatArrayOf((h[0] + by + 360) % 360, (h[1] * s).coerceIn(0f, 1f), (h[2] * v).coerceIn(0f, 1f)))
                Hues(accent.toArgb(), turned(-8f, .5f, 1.2f), turned(38f, 1.05f, .8f), turned(-34f, 1f, 1.05f))
            }
        }
    }
}

private const val X = 0
private const val Y = 1
private const val ROT = 2
private const val SQ = 3
private const val LEAF = 4
private const val EX = 5
private const val EY = 6
private const val EYE = 7
private const val MOUTH = 8
private const val SMILE = 9
private const val BROW = 10
private const val BROW2 = 11
private const val HAPPY = 12
private const val SHUT = 13
private const val LENS = 14
private const val STAR = 15
private const val ZZ = 16
private const val PROP = 17
private const val PARTS = 18

private val REST = FloatArray(PARTS).also { it[EYE] = 1f; it[MOUTH] = 1f; it[SMILE] = 1f }

/** How hard each spring pulls, and how soon it stops. */
private val STIFF = FloatArray(PARTS) { when (it) { MOUTH, HAPPY, SHUT, STAR -> 700f; PROP -> 190f; EX, EY -> 420f; LEAF -> 150f; else -> 260f } }
private val DAMP = FloatArray(PARTS) { 2 * sqrt(STIFF[it]) * when (it) { LEAF -> .3f; Y, SQ, ROT, PROP -> .5f; else -> 1f } }

private const val Pi = PI.toFloat()
private fun fade(t: Float, d: Float) = exp(-t * d)
private fun hop(t: Float, p: Float, h: Float) = -h * max(0f, sin(Pi * (t % p) / p * 2))

class Rig {
    /** It moved: what draws it reads this. */
    var tick by mutableIntStateOf(0)
        private set
    var pose = Pose.Idle
        private set
    /** What he has out. */
    var has: Prop? = null
        private set
    private var want: Prop? = null
    private var was = Pose.Idle
    private var back = 0f
    private var t = 0f
    private var since = 0f
    private var blink = .6f + Random.nextFloat() * 3
    private var lid = 1f
    private var kick = 0f
    private var typed = 0
    private var still = false
    private val v = REST.copyOf().also { it[Y] = 90f; it[SQ] = -.25f }
    private val d = FloatArray(PARTS)
    private val g = FloatArray(PARTS)

    /** Again, even if he was at it already. */
    fun to(p: Pose, again: Boolean = false) {
        if (pose == Pose.Poke && p != Pose.Poke && back > 0) { was = p; return }
        if (p == pose && !again) return
        pose = p
        t = 0f
    }

    fun take(p: Prop?) { want = p }

    fun poke() {
        if (pose != Pose.Poke) was = pose
        back = 1.25f
        to(Pose.Poke, true)
    }

    /** How many letters are written: he follows them. */
    fun typed(n: Int) { if (n != typed) kick = 1f; typed = n }

    /** [dt] seconds more, with the voice this loud. */
    fun step(dt: Float, loud: Float) {
        still = false
        t += dt
        kick *= exp(-dt * 9)
        if (pose == Pose.Poke) { back -= dt; if (back < 0) { pose = was; t = 0f } }
        aim(t, loud)
        blink -= dt
        // What he had is put away before the next comes out; and as it comes out, he looks at it.
        if (has != want && v[PROP] < .12f) { has = want; since = 0f; v[PROP] = 0f; d[PROP] = 0f }
        since += dt
        g[PROP] = if (has != null && has == want) 1f else 0f
        if (g[PROP] == 1f && !has!!.worn) { g[ROT] += 5f; if (since < 1.1f) { g[EX] = 7f; g[EY] = 1f } }
        if (has == Prop.Music) g[ROT] += 7 * sin(t * 7)
        if (blink < -.13f) blink = 1.4f + Random.nextFloat() * 3.6f
        lid = if (blink < 0) .08f else 1f
        val h = dt / 4
        for (k in 0 until PARTS) for (i in 0..3) {
            d[k] += ((g[k] - v[k]) * STIFF[k] - d[k] * DAMP[k]) * h
            v[k] += d[k] * h
        }
        tick++
    }

    /** Where he would end up, with no movement. */
    fun settle() {
        still = true
        if (pose == Pose.Poke) pose = was
        aim(.3f, .4f)
        has = want
        g[PROP] = if (has != null) 1f else 0f
        g[X] = 0f
        g[Y] = 0f
        g.copyInto(v)
        d.fill(0f)
        t = .3f
        lid = 1f
        tick++
    }

    private fun aim(t: Float, v: Float) {
        REST.copyInto(g)
        when (pose) {
            Pose.Idle -> {
                val l = t % 7
                g[ROT] = 1.5f * sin(t * .9f)
                g[SQ] = .02f * sin(t * 2)
                g[LEAF] = 4 * sin(t * 1.3f) + if (l > 5) 16 * sin((l - 5) * 16) * fade(l - 5, 2.5f) else 0f
                g[EX] = if (l > 2.2f && l < 3.6f) 5f else if (l > 3.6f && l < 4.6f) -6f else 0f
                g[EY] = if (l > 2.2f && l < 4.6f) -3f else 0f
                g[BROW] = if (l > 2.2f && l < 3.6f) -4f else 0f
            }
            Pose.Listen -> {
                g[X] = 2f
                g[ROT] = 7 + 3 * sin(t * 1.6f)
                g[SQ] = .03f + .07f * v
                g[LEAF] = -14 - 30 * v + 5 * sin(t * 7) * v
                g[EYE] = 1.16f
                g[EX] = 4f
                g[EY] = -2f
                g[BROW] = -5 - 5 * v
                g[BROW2] = -3 - 6 * v
                g[MOUTH] = .6f + .3f * v
            }
            Pose.Think -> {
                g[ROT] = -6 + 4 * sin(t * 2.1f)
                g[Y] = hop(t, 1.5f, 7f)
                g[LEAF] = 15 * sin(t * 4.2f)
                g[EX] = 7 * sin(t * 1.7f)
                g[EY] = -8f
                g[BROW] = -8f
                g[BROW2] = 3f
                g[MOUTH] = .35f
                g[SQ] = .03f * sin(t * 4.2f)
            }
            Pose.Search -> {
                val k = (t % 1.5f) / 1.5f
                g[ROT] = 5 * sin(t * 1.4f)
                g[Y] = -2 + 3 * sin(t * 4.2f)
                g[EX] = -8 + 16 * k
                g[EY] = if (t % 3 > 1.5f) 7f else 3f
                g[EYE] = 1.12f
                g[BROW] = -5f
                g[BROW2] = -6f
                g[LEAF] = 12 * sin(t * 3)
                g[MOUTH] = .5f
                g[LENS] = 1f
            }
            Pose.Speak -> {
                g[Y] = -9 * abs(sin(t * 3.4f)) * (.4f + v)
                g[ROT] = 6 * sin(t * 1.7f)
                g[LEAF] = 12 * sin(t * 3.4f + 1)
                g[MOUTH] = .35f + 1.35f * abs(sin(t * 9.5f) * sin(t * 3.1f + 1))
                g[SMILE] = 1.12f
                g[EX] = 3 * sin(t * .8f)
                g[BROW] = -4 * abs(sin(t * 1.7f))
                g[BROW2] = -3f
                g[SQ] = .05f * sin(t * 6.8f)
            }
            Pose.Done -> {
                g[Y] = if (t < .5f) -34 * sin(Pi * t / .5f) else if (t < .85f) -13 * sin(Pi * (t - .5f) / .35f) else 0f
                g[ROT] = if (t < .85f) 12 * sin(t * 9) else 2 * sin(t * 1.5f)
                g[LEAF] = if (t < 1.6f) 32 * sin(t * 13) * fade(t, 1.3f) else 4 * sin(t * 2)
                g[HAPPY] = if (t < 2.6f) 1f else 0f
                g[MOUTH] = if (t < 2.6f) 1.35f else 1f
                g[SMILE] = 1.2f
                g[STAR] = if (t < 1.5f) min(1f, t * 4) * (1 - t / 1.5f) else 0f
            }
            Pose.Fail -> {
                g[X] = if (t < 1) 13 * sin(t * 19) * fade(t, 2.4f) else 0f
                g[ROT] = if (t < 1) 0f else -5f
                g[LEAF] = 46f
                g[EY] = 7f
                g[EX] = if (t > 1.4f) -5f else 0f
                g[BROW] = 5f
                g[BROW2] = -7f
                g[MOUTH] = -.7f
                g[SQ] = -.07f
                g[EYE] = .86f
            }
            Pose.Ask -> {
                g[ROT] = -10 + 2 * sin(t * 1.8f)
                g[LEAF] = -12 + 7 * sin(t * 2.6f)
                g[EX] = 3f
                g[EY] = -9f
                g[EYE] = 1.14f
                g[BROW] = -10f
                g[BROW2] = -8f
                g[MOUTH] = .55f
                g[Y] = hop(t, 3f, 8f)
            }
            Pose.Write -> {
                g[ROT] = 4 + 1.5f * sin(t * 2)
                g[Y] = 2f
                g[EX] = -6 + min(12f, typed * .7f)
                g[EY] = 8f
                g[BROW] = 2f
                g[LEAF] = kick * 24 + 3 * sin(t * 2)
                g[SQ] = -.03f - kick * .05f
                g[MOUTH] = .6f
            }
            Pose.Call -> {
                val rings = t % 1.8f < .9f
                g[ROT] = if (rings) 7 * sin(t * 36) else 0f
                g[LEAF] = if (rings) 30 * sin(t * 30) else 0f
                g[EX] = 3f
                g[EY] = -3f
                g[BROW] = -6f
                g[EYE] = 1.1f
                g[MOUTH] = .7f
            }
            Pose.Sleep -> {
                g[Y] = 3f
                g[ROT] = 4f
                g[SQ] = .055f * sin(t * 1.5f) - .03f
                g[LEAF] = 24 + 5 * sin(t * 1.5f)
                g[SHUT] = 1f
                g[MOUTH] = .3f
                g[ZZ] = 1f
            }
            Pose.Poke -> {
                g[SQ] = if (t < .16f) -.34f else .1f * sin(t * 22) * fade(t, 3f)
                g[Y] = if (t > .16f && t < .62f) -24 * sin(Pi * (t - .16f) / .46f) else 0f
                g[ROT] = if (t < 1) 14 * sin(t * 15) * fade(t, 2f) else 0f
                g[LEAF] = 36 * sin(t * 17) * fade(t, 2f)
                g[HAPPY] = 1f
                g[MOUTH] = 1.5f
                g[STAR] = if (t < .9f) .8f * (1 - t / .9f) else 0f
            }
        }
    }

    // -- drawing

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val pen = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeCap = Paint.Cap.ROUND; strokeJoin = Paint.Join.ROUND }
    private val letter = Paint(Paint.ANTI_ALIAS_FLAG).apply { textSize = 40f; typeface = Typeface.DEFAULT_BOLD; strokeJoin = Paint.Join.ROUND }
    private var c: Canvas? = null
    private var hues = Hues(0, 0, 0, 0)

    private fun full(p: Path, color: Int, alpha: Float = 1f) { fill.color = color; fill.alpha = (fill.alpha * alpha).toInt(); c!!.drawPath(p, fill) }
    private fun line(p: Path, w: Float, color: Int = INK, alpha: Float = 1f) { pen.color = color; pen.strokeWidth = w; pen.alpha = (pen.alpha * alpha).toInt(); c!!.drawPath(p, pen) }

    /** On [on], whose unit is one of the 200. */
    fun draw(on: Canvas, hues: Hues) {
        c = on
        this.hues = hues
        val s = (v[SQ] + abs(d[Y]) * .0004f).coerceIn(-.35f, .35f)
        val p = v[PROP]
        val o = has
        val behind = o != null && !o.worn && p < .62f
        if (behind) prop(on, o, p, s)
        whole(on, s)
        if (o != null && !behind) prop(on, o, p, s)
        lens(on)
        stars(on)
        zs(on)
        c = null
    }

    private fun body(on: Canvas, s: Float, up: Float = 0f) {
        on.translate(v[X], v[Y] + up)
        on.rotate(v[ROT], 100f, 181f)
        on.scale(1 - s * .8f, 1 + s, 100f, 181f)
    }

    private fun whole(on: Canvas, s: Float) {
        val at = on.save()
        body(on, s)
        on.save()
        on.rotate(v[LEAF] - d[ROT] * .05f, 118f, 68f)
        on.scale(1.3f, 1.3f, 118f, 68f)
        full(Shapes.leaf, hues.a)
        line(Shapes.leaf, 7f)
        line(Shapes.rib, 4f)
        on.restore()
        full(Shapes.body, CREAM)
        line(Shapes.body, 7f)
        moved(on, v[EX] * .3f, v[BROW], Shapes.brow)
        moved(on, v[EX] * .3f, v[BROW2], Shapes.brow2)
        if (v[HAPPY] < .5f && v[SHUT] < .5f) { eye(on, 88f, 110f); eye(on, 112f, 118f) }
        if (v[HAPPY] >= .5f) line(Shapes.happy, 4f)
        if (v[SHUT] >= .5f) line(Shapes.shut, 4f)
        on.save()
        on.translate(v[EX] * .35f, v[EY] * .25f)
        on.scale(v[SMILE], if (abs(v[MOUTH]) < .12f) .12f else v[MOUTH], 102f, 136f)
        full(Shapes.mouth, INK)
        on.restoreToCount(at)
    }

    private fun moved(on: Canvas, x: Float, y: Float, p: Path) { on.save(); on.translate(x, y); line(p, 4f); on.restore() }

    private fun eye(on: Canvas, x: Float, y: Float) {
        on.save()
        on.translate(v[EX], v[EY])
        on.rotate(18f, x, y)
        on.scale(1f, max(.06f, v[EYE] * lid), x, y)
        fill.color = INK
        on.drawOval(x - 6, y - 12, x + 6, y + 12, fill)
        on.restore()
    }

    private fun lens(on: Canvas) {
        val l = v[LENS]
        if (l < .02f) return
        val a = min(1f, l * 1.4f)
        on.save()
        on.translate(v[EX] * 1.5f, v[EY] + v[Y] + (1 - l) * 50)
        on.scale(.5f + .5f * l, .5f + .5f * l, 134f, 128f)
        fill.color = 0x55CFE0EA
        fill.alpha = (0x55 * a).toInt()
        on.drawCircle(134f, 128f, 26f, fill)
        pen.color = INK
        pen.alpha = (255 * a).toInt()
        pen.strokeWidth = 8f
        on.drawLine(152f, 150f, 172f, 176f, pen)
        on.drawCircle(134f, 128f, 26f, pen)
        on.restore()
    }

    private fun stars(on: Canvas) {
        val star = v[STAR]
        if (star <= .03f) return
        for (i in 0..4) {
            val a = -2.9f + i * .66f
            val k = 1 - star
            val size = star * (1 + .35f * (i % 2))
            on.save()
            on.translate(100 + cos(a) * (78 + 50 * k), 80 + sin(a) * (70 + 46 * k))
            on.rotate(t * 140 + i * 30)
            on.scale(size, size)
            full(Shapes.star, hues.b)
            line(Shapes.star, 3f)
            on.restore()
        }
    }

    private fun zs(on: Canvas) {
        if (v[ZZ] < .02f) return
        for (i in 0..1) {
            val k = (t * .45f + i * .5f) % 1
            val a = (v[ZZ] * sin(Pi * k)).coerceIn(0f, 1f)
            on.save()
            on.translate(140 + 30 * k + 8 * sin(k * 9), 50 - 62 * k)
            on.scale(.6f + .6f * k, .6f + .6f * k)
            letter.style = Paint.Style.STROKE
            letter.strokeWidth = 7f
            letter.color = INK
            letter.alpha = (255 * a).toInt()
            on.drawText("z", 0f, 0f, letter)
            letter.style = Paint.Style.FILL
            letter.color = hues.b
            letter.alpha = (255 * a).toInt()
            on.drawText("z", 0f, 0f, letter)
            on.restore()
        }
    }

    private fun prop(on: Canvas, o: Prop, p: Float, s: Float) {
        val a = min(1f, p * 5)
        if (a <= 0) return
        on.save()
        if (o.worn) body(on, s, -95 * (1 - p)) else {
            on.translate(100 + 104 * p, 150 - 26 * p + v[Y] * .55f + 3 * sin(t * 2.3f))
            on.rotate(-70 * (1 - p) + v[ROT] * .4f)
            val k = max(.05f, .15f + .85f * p)
            on.scale(k, k)
        }
        for (n in Things.of(o)) node(on, n, a)
        on.restore()
    }

    private val at = Frame()
    private val some = Path()

    private fun node(on: Canvas, n: Node, alpha: Float) {
        on.save()
        var a = alpha
        n.fixed?.let(on::concat)
        if (!still && n.move != Move.None) {
            // A delay of the past is part of it already; one still to come leaves it as it is.
            val clock = since - n.delay
            if (clock >= 0) {
                // It only flies once it is sent: until then it gets ready.
                n.move.at(if (n.move == Move.Fly && pose == Pose.Ask) clock % (Move.Fly.lasts * .3f) else clock, at)
                a *= at.alpha.coerceIn(0f, 1f)
                on.translate(at.x, at.y)
                on.rotate(at.turn, n.ox, n.oy)
                on.scale(at.sx, at.sy, n.ox, n.oy)
            } else at.shown = 1f
        } else at.shown = 1f
        val p = n.path
        if (p != null && a > 0) {
            var line = p
            val m = n.measure
            if (m != null && at.shown < 1f) { some.rewind(); m.getSegment(0f, (n.dash * at.shown).coerceAtMost(m.length), some, true); line = some }
            if (n.fill == RAY) { fill.color = INK; fill.shader = Things.ray; fill.alpha = (255 * a).toInt(); on.drawPath(p, fill); fill.shader = null } else if (n.fill != 0) full(p, tint(n.fill), a)
            if (n.stroke != 0 && !(m != null && at.shown <= 0f)) { pen.strokeCap = n.cap; line(line, n.width, tint(n.stroke), a); pen.strokeCap = Paint.Cap.ROUND }
        }
        for (k in n.kids) node(on, k, a)
        on.restore()
    }

    private fun tint(c: Int) = when (c) { G1 -> hues.a; G2 -> hues.b; else -> c }
}

private const val INK = 0xFF0D0E0B.toInt()
private const val CREAM = 0xFFF6F4EA.toInt()
private const val GOLD = 0xFFF2D56B.toInt()
private const val DUSK = 0xFF565A4C.toInt()
private const val RED = 0xFFE5735F.toInt()
private const val SKY = 0xFF8FB6D9.toInt()
private const val MOSS = 0xFF626F3D.toInt()
// Not colours: the first two of the hues, and the light of the torch.
private const val G1 = 1
private const val G2 = 2
private const val RAY = 3

private fun path(d: String): Path = PathParser().parsePathString(d).toPath().asAndroidPath()

private object Shapes {
    val leaf = path("M116 70 C110 44 128 22 172 12 C170 34 160 56 142 66 L148 74 C140 76 128 78 116 70 Z")
    val rib = path("M120 68 C130 52 144 38 158 28")
    val body = path("M98 52 C126 52 146 68 156 90 C168 114 178 132 176 150 C173 172 148 181 99 181 C52 181 27 172 24 150 C22 128 37 100 52 78 C63 62 78 52 98 52 Z")
    val brow = path("M79 92 C83 86 91 85 98 89")
    val brow2 = path("M106 100 C110 94 118 93 125 97")
    val mouth = path("M92 131 C94 141 106 146 113 138 C106 139 98 137 92 131 Z")
    val happy = path("M80 114 Q88 104 96 114 M104 122 Q112 112 120 122")
    val shut = path("M80 112 Q88 118 96 112 M104 120 Q112 126 120 120")
    val star = path("M0 -15 L4 -4 L15 0 L4 4 L0 15 L-4 4 L-15 0 L-4 -4 Z")
}

private class Frame { var x = 0f; var y = 0f; var turn = 0f; var sx = 1f; var sy = 1f; var alpha = 1f; var shown = 1f }

private val Ease3 = CubicBezierEasing(.42f, 0f, .58f, 1f)
private val EaseOut = CubicBezierEasing(0f, 0f, .58f, 1f)
private val FlyOut = CubicBezierEasing(.5f, 0f, .8f, .5f)
private val HopOut = CubicBezierEasing(.3f, 0f, .7f, 1f)
private val Springy = CubicBezierEasing(.3f, 1.35f, .45f, 1f)

/** From [a] to [b] while [k] goes from [from] to [to]. */
private fun between(k: Float, from: Float, to: Float, a: Float, b: Float, e: Easing? = null): Float {
    val f = ((k - from) / (to - from)).coerceIn(0f, 1f)
    return a + (b - a) * (e?.transform(f) ?: f)
}

/** How a part of what he takes out moves by itself: the `@keyframes` of the mockup. */
private enum class Move(val lasts: Float) {
    None(1f), Beam(2.6f), Ring(1.6f), Wave(1.2f), Hand(2.4f), Slow(9f), Fly(2.4f), Flip(1.8f), Turn(1.5f), Tick(2.6f), Hop(2.2f), Drop(.9f), Flash(2f), Note(1.7f), Scrib(1f), Open(2.6f);

    fun at(t: Float, o: Frame) {
        val k = (t / lasts) % 1
        o.x = 0f; o.y = 0f; o.turn = 0f; o.sx = 1f; o.sy = 1f; o.alpha = 1f; o.shown = 1f
        when (this) {
            None -> {}
            Beam -> o.alpha = if (k < .08f) between(k, 0f, .08f, 0f, .9f, Ease3) else if (k < .12f) between(k, .08f, .12f, .9f, .2f, Ease3) else between(k, .12f, .18f, .2f, 1f, Ease3)
            Ring -> if (k < .5f) { val q = k / .1f % 1; o.turn = 11 * if (q < .25f) q * 4 else if (q < .75f) 2 - q * 4 else q * 4 - 4 }
            Wave -> o.alpha = if (k < .35f) between(k, 0f, .35f, 0f, 1f, EaseOut) else between(k, .65f, 1f, 1f, 0f, EaseOut)
            Hand, Slow -> o.turn = 360 * k
            Fly -> when {
                k < .15f -> { val f = between(k, 0f, .15f, 0f, 1f, FlyOut); o.x = -8 * f; o.y = 7 * f }
                k < .3f -> { val f = between(k, .15f, .3f, 1f, 0f, FlyOut); o.x = -8 * f; o.y = 7 * f }
                k < .62f -> { val f = between(k, .3f, .62f, 0f, 1f, FlyOut); o.x = 120 * f; o.y = -120 * f; o.sx = 1 - .5f * f; o.sy = o.sx; o.alpha = 1 - f }
                else -> { val f = between(k, .63f, .82f, 1f, 0f, FlyOut); o.x = -20 * f; o.y = 14 * f; o.sx = 1 - .7f * f; o.sy = o.sx; o.alpha = 1 - f }
            }
            Flip -> if (k < .7f) { val f = between(k, .35f, .7f, 0f, 1f, Ease3); o.sy = 1 - 1.5f * f; o.alpha = 1 - f } else o.alpha = between(k, .71f, 1f, 0f, 1f, Ease3)
            Turn -> o.sx = between(k, .15f, .85f, 1f, -1f, Ease3)
            Tick -> o.shown = between(k, .12f, .38f, 0f, 1f, EaseOut)
            Hop -> o.y = -15 * HopOut.transform(if (k < .5f) k * 2 else 2 - k * 2)
            Drop -> { o.y = -26 + 50 * k; o.alpha = if (k < .3f) k / .3f else (1 - k) / .7f }
            Flash -> { val f = if (k < .62f) between(k, .55f, .62f, 0f, 1f) else between(k, .62f, .75f, 1f, 0f); o.alpha = f; o.sx = .3f + .95f * f; o.sy = o.sx }
            Note -> { val f = EaseOut.transform(k); o.y = 14 - 60 * f; o.turn = -14 + 30 * f; o.alpha = if (k < .3f) between(k, 0f, .3f, 0f, 1f, EaseOut) else between(k, .3f, 1f, 1f, 0f, EaseOut) }
            Scrib -> { val f = Ease3.transform(if (k < .5f) k * 2 else 2 - k * 2); o.x = 13 * f; o.y = -3 * f; o.turn = 7 * f }
            Open -> { val f = between(k, .2f, .4f, 0f, 1f, Springy); o.y = -9 * f; o.turn = 24 * f }
        }
    }
}

/** A piece, or several that move together about ([ox], [oy]). */
private class Node(
    d: String?, val fill: Int = 0, val stroke: Int = 0, val width: Float = 6f, val move: Move = Move.None, val ox: Float = 0f, val oy: Float = 0f, val delay: Float = 0f,
    val fixed: Matrix? = null, val dash: Float = 70f, val cap: Paint.Cap = Paint.Cap.ROUND, val kids: Array<Node> = emptyArray(),
) {
    val path = d?.let(::path)
    val measure = if (move == Move.Tick) PathMeasure(path, false) else null
}

private fun k(fill: Int, d: String) = Node(d, fill, INK)
private fun k(d: String) = Node(d, 0, INK)
private fun wave(d: String, late: Float = 0f) = Node(d, 0, G2, 7f, Move.Wave, delay = late)
private fun disc(cx: Float, cy: Float, r: Float) = "M${cx - r} ${cy}a$r $r 0 1 0 ${2 * r} 0a$r $r 0 1 0 ${-2 * r} 0z"
private fun set(move: Move, ox: Float, oy: Float, vararg kids: Node) = Node(null, move = move, ox = ox, oy = oy, kids = arrayOf(*kids))
private fun fixed(m: Matrix, vararg kids: Node) = Node(null, fixed = m, kids = arrayOf(*kids))
/** In the browser, what is turned or made larger is so about its own middle. */
private fun turned(by: Float, x: Float, y: Float) = Matrix().apply { setRotate(by, x, y) }

private object Things {
    val ray = LinearGradient(0f, -42f, 0f, -241.5f, intArrayOf(0xF2FFF3B0.toInt(), 0x6BF7E08A, 0x00F7E08A), floatArrayOf(0f, .5f, 1f), Shader.TileMode.CLAMP)

    private val made = arrayOfNulls<Array<Node>>(Prop.entries.size)
    fun of(p: Prop): Array<Node> = made[p.ordinal] ?: make(p).also { made[p.ordinal] = it }

    private fun make(p: Prop): Array<Node> = when (p) {
        Prop.Torch -> arrayOf(fixed(turned(24f, 0f, -97.8f),
            Node("M-19 -42 L-74 -225 Q0 -258 74 -225 L19 -42 Z", RAY, move = Move.Beam), k(DUSK, "M-13 -8 H13 V46 H-13 Z"), k(G1, "M-22 -40 H22 L14 -8 H-14 Z"), k(GOLD, "M-22 -47 H22 V-38 H-22 Z"), Node(disc(0f, 12f, 5f), CREAM)))
        Prop.Phone -> arrayOf(
            set(Move.Ring, -28.9f, -25f, fixed(Matrix().apply { setTranslate(12f, 12f); preTranslate(-41f, -37f); preScale(3.25f, 3.25f); preTranslate(-12f, -12f) },
                Node("M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z", G1, INK, 1.9f))),
            wave("M8 -28 Q24 -24 28 -8"), wave("M10 -48 Q42 -42 48 -10", .2f))
        Prop.Alarm -> arrayOf(
            set(Move.Ring, 0f, 3.1f, k("M-22 32 L-32 46 M22 32 L32 46"), k(GOLD, "M-38 -22 A20 20 0 0 1 -10 -38 Z M38 -22 A20 20 0 0 0 10 -38 Z"), k(CREAM, disc(0f, 4f, 36f)), k("M0 -16 V4 L14 13")),
            wave("M-50 -34 L-60 -44"), wave("M50 -34 L60 -44"))
        Prop.Timer -> arrayOf(
            k(DUSK, "M-8 -48 H8 V-34 H-8 Z"), k(G1, disc(0f, 6f, 39f)), k(CREAM, disc(0f, 6f, 27f)), Node("M0 6 V-12", 0, RED, move = Move.Hand, ox = 0f, oy = 6f), Node(disc(0f, 6f, 5f), INK))
        Prop.Mute -> arrayOf(
            k(GOLD, "M-34 24 Q-24 14 -24 -8 A24 24 0 0 1 24 -8 Q24 14 34 24 Z"), k(DUSK, "M-9 26 A9 9 0 0 0 9 26 Z"), Node("M-36 -36 L36 36", 0, RED, 9f, Move.Tick, dash = 102f))
        Prop.Speaker -> arrayOf(k(G1, "M-40 -13 H-22 L4 -36 V36 L-22 13 H-40 Z"), wave("M18 -14 Q28 0 18 14"), wave("M31 -27 Q50 0 31 27", .2f))
        Prop.Music -> arrayOf(
            Node("M36 112 C30 22 170 22 164 112", 0, INK, 15f, cap = Paint.Cap.BUTT), Node("M36 112 C30 22 170 22 164 112", 0, G1, 8f, cap = Paint.Cap.BUTT),
            k(DUSK, cup(20f)), k(DUSK, cup(156f)),
            Node("M194 62 v-32 l20 -5 v30 a8 7 0 1 1 -5 -6 v-17 l-10 3 v27 a8 7 0 1 1 -5 -6 z", G2, move = Move.Note, ox = 198.5f, oy = 47.2f),
            Node("M224 84 v-28 h6 q2 8 10 10 v7 q-6 -1 -10 -4 v15 a8 7 0 1 1 -6 -6 z", G2, move = Move.Note, ox = 227f, oy = 73.9f, delay = -.85f))
        Prop.Plane -> arrayOf(set(Move.Fly, 1f, 1f, k(CREAM, "M-42 -4 L44 -38 L16 40 L-2 12 Z"), k(G1, "M44 -38 L-2 12 L-6 36 L-14 8 Z")))
        Prop.Calendar -> arrayOf(
            k(CREAM, "M-36 -28 H36 V40 H-36 Z"),
            set(Move.Flip, 0f, -14f, k(CREAM, "M-36 -14 H36 V40 H-36 Z"), Node("M-24 0 h12 v11 h-12 z M-6 0 h12 v11 h-12 z M12 0 h12 v11 h-12 z M-24 18 h12 v11 h-12 z", G1)),
            k(G1, "M-36 -34 H36 V-14 H-36 Z"), k("M-18 -44 V-28 M18 -44 V-28"))
        Prop.Check -> arrayOf(k(G1, "M-32 -34 H32 V44 H-32 Z"), k(CREAM, "M-22 -24 H22 V34 H-22 Z"), k(DUSK, "M-13 -44 H13 V-26 H-13 Z"), Node("M-13 6 L-3 17 L15 -9", 0, MOSS, 9f, Move.Tick))
        Prop.Book -> arrayOf(
            k(G1, "M-48 -26 Q-22 -38 0 -24 Q22 -38 48 -26 V32 Q22 20 0 34 Q-22 20 -48 32 Z"),
            k(CREAM, "M-40 -30 Q-18 -38 0 -24 V28 Q-18 14 -40 23 Z M40 -30 Q18 -38 0 -24 V28 Q18 14 40 23 Z"),
            Node("M36 -32 Q18 -38 0 -24 V26 Q18 13 36 21 Z", CREAM, INK, move = Move.Turn, ox = 0f, oy = -3.9f))
        Prop.Pin -> arrayOf(
            k(G1, "M-46 22 L-16 10 L16 22 L46 10 V40 L16 50 L-16 40 L-46 50 Z"), k("M-16 10 V40 M16 22 V50"),
            set(Move.Hop, 0f, -8f, k(RED, "M0 28 C-34 -6 -26 -44 0 -44 C26 -44 34 -6 0 28 Z"), k(CREAM, disc(0f, -18f, 8f))))
        Prop.Umbrella -> arrayOf(
            Node("M-34 26 q-6 10 0 14 q6 -4 0 -14 z", SKY, move = Move.Drop), Node("M24 24 q-6 10 0 14 q6 -4 0 -14 z", SKY, move = Move.Drop, delay = -.3f), Node("M42 30 q-6 10 0 14 q6 -4 0 -14 z", SKY, move = Move.Drop, delay = -.6f),
            Node("M0 -10 V34 Q0 46 -12 44", 0, INK, 12f), Node("M0 -10 V34 Q0 46 -12 44", 0, CREAM, 5f), k(SKY, "M-52 0 C-46 -56 46 -56 52 0 Q38 -13 26 0 Q13 -13 0 0 Q-13 -13 -26 0 Q-38 -13 -52 0 Z"))
        Prop.Sun -> arrayOf(
            Node("M212 -8 V2 M212 66 V76 M170 34 H180 M244 34 H254 M182 4 l7 7 M235 57 l7 7 M242 4 l-7 7 M189 57 l-7 7", 0, GOLD, 8f, Move.Slow, 212f, 34f), k(GOLD, disc(212f, 34f, 20f)),
            fixed(turned(16f, 201f, 228.5f), k("M62 104 H140"), Node("M68 102 H98 V114 Q94 128 82 127 Q70 125 68 112 Z M104 102 H134 V112 Q132 126 120 127 Q107 127 104 114 Z", INK), Node("M75 108 l8 0 M111 108 l8 0", 0, 0xB3FFFFFF.toInt(), 4f)))
        Prop.Camera -> arrayOf(
            k(DUSK, "M-44 -20 H-22 L-14 -34 H14 L22 -20 H44 V34 H-44 Z"), k(CREAM, disc(0f, 7f, 19f)), k(SKY, disc(0f, 7f, 9f)),
            Node("M34 -70 L41 -46 L64 -52 L47 -34 L62 -16 L40 -22 L32 0 L26 -22 L4 -18 L20 -34 L6 -50 L28 -46 Z", GOLD, move = Move.Flash, ox = 34f, oy = -35f))
        Prop.Pencil -> arrayOf(
            Node("M-36 40 Q-24 30 -14 40 T8 40", 0, G2, 7f),
            set(Move.Scrib, 0f, -7f, fixed(turned(34f, 0f, -7f), k(GOLD, "M-10 -44 H10 V18 L0 38 L-10 18 Z"), k(RED, "M-10 -52 H10 V-38 H-10 Z"), Node("M-7 19 H7 L0 32 Z", CREAM))))
        Prop.Window -> arrayOf(
            k(CREAM, "M-44 -32 H44 V36 H-44 Z"), k(G1, "M-44 -32 H44 V-14 H-44 Z"), Node(disc(-34f, -23f, 3.5f), CREAM), Node(disc(-23f, -23f, 3.5f), CREAM), Node("M-16 24 L16 -2 M-4 -3 H17 V17", 0, MOSS, 8f, Move.Tick, dash = 82f))
        Prop.Lock -> arrayOf(
            Node("M-18 -6 V-20 A18 18 0 0 1 18 -20 V-6", 0, INK, 15f, Move.Open, 13.7f, -6f), Node("M-18 -6 V-20 A18 18 0 0 1 18 -20 V-6", 0, 0xFFB4B5AB.toInt(), 6f, Move.Open, 13.7f, -6f),
            k(GOLD, "M-32 -8 H32 V42 H-32 Z"), k("M0 12 V24"))
    }

    private fun cup(x: Float) = "M${x + 9} 96h6a9 9 0 0 1 9 9v20a9 9 0 0 1 -9 9h-6a9 9 0 0 1 -9 -9v-20a9 9 0 0 1 9 -9z"
}

/** Quill as the rig has him now. He may go out of his box: nothing around him should cut. */
@Composable
fun Quill(rig: Rig, hues: Hues, modifier: Modifier = Modifier) = Canvas(modifier) {
    rig.tick
    val k = size.minDimension / 200f
    drawIntoCanvas {
        val c = it.nativeCanvas
        c.save()
        c.scale(k, k)
        rig.draw(c, hues)
        c.restore()
    }
}
