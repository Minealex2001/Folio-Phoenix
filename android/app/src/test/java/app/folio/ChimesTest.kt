package app.folio

import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The three sounds of the assistant, as they are made. */
class ChimesTest {
    /** How loud a pitch is between two moments (Goertzel). */
    private fun loud(s: ShortArray, pitch: Double, from: Double, to: Double): Double {
        val w = 2 * Math.cos(2 * Math.PI * pitch / Chimes.RATE)
        var a = 0.0
        var b = 0.0
        for (i in (from * Chimes.RATE).toInt() until (to * Chimes.RATE).toInt()) { val n = s[i] / 32768.0 + w * a - b; b = a; a = n }
        return Math.sqrt(a * a + b * b - w * a * b)
    }

    @Test
    fun two_notes_each() {
        for ((what, first, second) in listOf(Triple(Chime.Listen, 523.25, 783.99), Triple(Chime.Done, 783.99, 1046.5), Triple(Chime.Fail, 392.0, 311.13))) {
            val s = Chimes.made(what)
            val top = s.maxOf { abs(it.toInt()) }
            assertTrue("$what is heard and does not clip: $top", top in 6000..26000)
            assertTrue("$what starts and ends in silence", abs(s.first().toInt()) < 50 && abs(s.last().toInt()) < 50)
            assertTrue("$what is short", s.size < Chimes.RATE * .6)
            assertTrue("$what starts with its first note", loud(s, first, .0, .065) > 2 * loud(s, second, .0, .065))
            assertTrue("$what ends with the second", loud(s, second, .22, .32) > 2 * loud(s, first, .22, .32))
        }
        assertEquals(3, Chime.entries.size)
    }
}
