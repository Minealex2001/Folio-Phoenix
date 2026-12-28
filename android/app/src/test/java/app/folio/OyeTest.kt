package app.folio

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/** The loop that listens, with a microphone that is made up: each piece says which one it is. */
class OyeTest {
    private class Fake(private val next: AtomicInteger, private val pace: Long = 2) : Sound {
        @Volatile var ended = false
        override fun read(b: ByteArray): Int { Thread.sleep(pace); b.fill(next.incrementAndGet().toByte()); return b.size }
        override fun end() { ended = true }
    }

    private fun until(what: String, f: () -> Boolean) { repeat(500) { if (f()) return; Thread.sleep(10) }; throw AssertionError(what) }

    @Test
    fun what_is_said_with_the_phrase_and_after_it_is_handed_over() {
        val n = AtomicInteger()
        val mics = CopyOnWriteArrayList<Fake>()
        val got = CopyOnWriteArrayList<Tail>()
        var held = false
        val at = CopyOnWriteArrayList<Oye.At>()
        // It is heard in the piece 20, and the phrase ended half a piece before that one.
        val l = Listener({ Fake(n).also { mics += it } }, { if (it[0].toInt() == 20) 2400 else null }, {}, { held }, { at += it }, { got += it })
        val t = thread { l.run() }
        until("it is heard") { got.size == 1 }
        val tail = got[0].also { it.taken = true }
        // The window comes later, and it holds the microphone.
        held = true
        Thread.sleep(60)
        val b = ByteArray(1280)
        val heard = ArrayList<Byte>()
        while (heard.size < 3200 * 6) { val k = tail.read(b); assertTrue(k > 0); heard += b.take(k) }
        assertEquals("from the end of the phrase", listOf<Byte>(19, 20, 21, 22, 23, 24), heard.distinct().take(6))
        assertEquals("half of the piece where it ended", 1600, heard.count { it == 19.toByte() })
        assertEquals("nothing is lost", 3200, heard.count { it == 22.toByte() })
        assertFalse(mics[0].ended)
        tail.end()
        until("the microphone is let go of") { mics[0].ended }
        assertEquals("there is no more", -1, tail.read(b))
        until("and it waits") { at.last() == Oye.At.Held }
        assertEquals(1, mics.size)
        held = false
        until("it listens again") { at.last() == Oye.At.Listening && mics.size == 2 }
        l.on = false
        t.join(3000)
        assertFalse(t.isAlive)
        assertTrue("nothing stays open", mics.all { it.ended })
    }

    @Test
    fun if_nobody_takes_it_it_goes_on_listening() {
        val n = AtomicInteger()
        val mics = CopyOnWriteArrayList<Fake>()
        val got = CopyOnWriteArrayList<Tail>()
        val l = Listener({ Fake(n).also { mics += it } }, { if (it[0].toInt() == 3) 100_000 else null }, {}, { false }, {}, { got += it }, waits = 50)
        val t = thread { l.run() }
        until("it is let go") { got.firstOrNull()?.over == true && mics.size == 2 }
        l.on = false
        t.join(3000)
        assertTrue(mics.all { it.ended })
    }

    @Test
    fun without_a_microphone_it_says_so_and_ends_when_it_is_told() {
        val at = CopyOnWriteArrayList<Oye.At>()
        val l = Listener({ null }, { null }, {}, { false }, { at += it }, {})
        val t = thread { l.run() }
        until("it is deaf") { Oye.At.Deaf in at }
        l.on = false
        t.join(3000)
        assertFalse(t.isAlive)
    }
}
