package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.viewModelScope
import app.folio.core.CalClash
import app.folio.core.CalLinks
import app.folio.core.CalRead
import app.folio.core.CalWhich
import app.folio.core.Notebook
import app.folio.core.Problem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * Calendars of accounts and subscriptions of the open notebook: read when it is opened and every minute those that are
 * due, while the app is seen. They are other machines: never in the row where the rest of the phone waits.
 */
class Linked(private val phone: Phone) {
    var links by mutableStateOf<CalLinks?>(null)
    var clashes by mutableStateOf(emptyList<CalClash>())
    /** How many are being read. */
    var busy by mutableIntStateOf(0)
    private var of: Notebook? = null
    private var loop: Job? = null
    private val one = Mutex()

    /** What there is of this notebook, and from now on up to date. */
    fun follow() {
        val n = phone.notebook ?: return leave()
        val first = of !== n
        if (first) leave()
        of = n
        loop?.cancel()
        loop = phone.viewModelScope.launch {
            // What the notebook itself has goes first.
            delay(1500)
            read(n) { calRead(if (first) CalWhich.OPENING else CalWhich.DUE) }
            while (true) {
                delay(60_000)
                read(n) { calRead(CalWhich.DUE) }
            }
        }
    }

    /** The app is not seen: Android stops it soon, and [Meanwhile] goes on now and then. */
    fun rest() { loop?.cancel(); loop = null }

    fun leave() {
        rest()
        of = null
        links = null
        clashes = emptyList()
    }

    fun look() {
        val n = phone.notebook ?: return
        phone.call({}, { n.calLinks() to n.calClashes() }) { (l, c) -> if (phone.notebook === n) { links = l; clashes = c } }
    }

    private suspend fun read(n: Notebook, f: Notebook.() -> CalRead): CalRead? {
        val r = one.withLock {
            busy++
            try { withContext(Dispatchers.IO) { runCatching { n.f() }.getOrNull() } } finally { busy-- }
        }
        if (phone.notebook === n && r != null && r.count > 0u) { phone.look(); look() }
        return r
    }

    /** Asked by hand: it is said how it went. */
    fun ask(f: Notebook.() -> CalRead = { calRead(CalWhich.SHOWN) }) {
        val n = phone.notebook ?: return
        phone.viewModelScope.launch { read(n, f)?.let { phone.notice = it.text } }
    }

    /** Something of this calendar was changed here: it goes to its server. */
    fun send(calendar: String) {
        val n = phone.notebook ?: return
        phone.viewModelScope.launch { read(n) { calReadOne(calendar) } }
    }

    fun settle(c: CalClash, again: Boolean) {
        val n = phone.notebook ?: return
        clashes = clashes.filter { it.id != c.id }
        phone.call(f = { n.calSettle(c.id, again) }) { if (again) send(c.calendar) else { phone.look(); look() } }
    }

    /** To talk with another machine: what fails, in words. */
    suspend fun <T> far(failed: (String) -> Unit, f: Notebook.() -> T): T? {
        val n = phone.notebook ?: return null
        return try { withContext(Dispatchers.IO) { n.f() } } catch (e: Problem) { failed(e.said); null }
    }
}
