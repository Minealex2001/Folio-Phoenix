package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.viewModelScope
import app.folio.core.LinkDesk
import app.folio.core.LinkPill
import app.folio.core.LinkSaid
import app.folio.core.Links
import app.folio.core.Notebook
import app.folio.core.Problem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Boards in step with Jira, GitHub, GitLab, Trello and YouTrack, and notices to a channel, of the open notebook. Looked
 * at now and then while the app is seen, and a moment after a change. They are other machines: never in the row where the
 * rest of the phone waits.
 */
class Desk(private val phone: Phone) {
    var links by mutableStateOf<Links?>(null)
    /** Goes up when a board may be told differently. */
    var turn by mutableIntStateOf(0)
    private var desk: LinkDesk? = null
    private var of: Notebook? = null
    private var loop: Job? = null
    private var calm: Job? = null
    /** Board to how it is. */
    val pills = mutableStateMapOf<String, LinkPill>()

    /** The one of the open notebook. */
    private suspend fun now(): LinkDesk? {
        val n = phone.notebook ?: return null
        if (of !== n) { forget(); of = n; desk = withContext(Dispatchers.IO) { runCatching { n.linkDesk() }.getOrNull() } }
        return desk
    }

    fun follow() {
        loop?.cancel()
        loop = phone.viewModelScope.launch {
            // What the notebook itself has goes first.
            delay(2500)
            read()
            while (true) {
                look()
                delay(20_000)
            }
        }
    }

    fun rest() { loop?.cancel(); loop = null; calm?.cancel() }

    fun leave() { rest(); forget() }

    private fun forget() {
        // What is being asked ends by itself, and nobody hears it.
        desk?.leave()
        desk = null
        of = null
        links = null
        pills.clear()
    }

    /** What there is in the notebook. */
    suspend fun read() {
        val d = now() ?: return
        withContext(Dispatchers.IO) { runCatching { d.home() }.getOrNull() }?.let { if (d === desk) links = it }
    }

    /** The notebook changed: what waits to be sent goes soon. */
    fun soon() {
        if (loop == null || links?.let { it.conns.isEmpty() && it.chans.none { c -> c.here } } != false) return
        calm?.cancel()
        // (the person may still be at it)
        calm = phone.viewModelScope.launch { delay(4000); launch { look() } }
    }

    private suspend fun look() {
        val d = now() ?: return
        val l = links ?: return
        if (l.conns.isEmpty() && l.chans.none { it.here }) return
        val wrote = withContext(Dispatchers.IO) { runCatching { d.look(true) }.getOrNull() }
        if (d !== desk) return
        turn++
        if (!wrote.isNullOrEmpty()) written(wrote)
    }

    private fun written(pages: List<String>) {
        phone.look()
        phone.page?.let { if (it.id in pages) it.reload() }
    }

    /** How a board is. */
    suspend fun pill(page: String, board: String) {
        val d = now() ?: return
        val p = withContext(Dispatchers.IO) { runCatching { d.pill(page, board) }.getOrNull() }
        if (d === desk) if (p == null) pills.remove(board) else pills[board] = p
    }

    fun sync(page: String, board: String) {
        phone.viewModelScope.launch {
            pills[board]?.let { pills[board] = it.copy(running = true) }
            val r = far({ phone.notice = it }) { sync(page, board) }
            pill(page, board)
            r?.let { if (it.text.isNotEmpty()) phone.notice = it.text }
            turn++
            written(listOf(page))
        }
    }

    /** What failed here, for the channels that want to know. */
    fun trouble(copy: Boolean) { if (links?.chans?.any { it.here } == true) phone.viewModelScope.launch { far({}) { trouble(copy) } } }

    /** To talk with another machine: what fails, in words. */
    suspend fun <T> far(failed: (String) -> Unit, f: LinkDesk.() -> T): T? {
        val d = now() ?: return null
        return try { withContext(Dispatchers.IO) { d.f() } } catch (e: Problem) { failed(e.said); null }
    }
}
