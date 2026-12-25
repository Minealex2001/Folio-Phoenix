package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.viewModelScope
import app.folio.core.PageOut
import app.folio.core.PageSeen
import app.folio.core.PageWant
import app.folio.core.PagesOut
import app.folio.core.tr
import app.folio.core.trOf
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What the phone knows of the pages that are published, and the copy of one somebody else did. */
class Pages(private val phone: Phone) {
    /** The page of the sheet «Publicar», and its title. */
    var open by mutableStateOf<Pair<String, String>?>(null)
        private set
    var all by mutableStateOf<PagesOut?>(null)
    var kids by mutableStateOf(0)
        private set
    /** What is published of the open one is what it has now; `null` until it is known. */
    var same by mutableStateOf<Boolean?>(null)
        private set
    var failed by mutableStateOf<String?>(null)
    var busy by mutableStateOf(false)
        private set
    /** The one of a link, to take a copy. */
    var seen by mutableStateOf<PageSeen?>(null)

    fun of(page: String) = all?.pages?.find { it.here && it.page == page }

    fun show(page: String, title: String) {
        val n = phone.notebook ?: return
        phone.page?.flush()
        open = page to title
        failed = null
        all = null
        kids = 0
        phone.call({}, { n.subpages(page) }) { kids = it.toInt() }
        load()
    }

    fun close() { open = null }

    fun load() = phone.call({ if (all == null) failed = it.said }, { published() }) { all = it; look() }

    private fun look() {
        same = null
        val p = open?.let { of(it.first) } ?: return
        phone.call({}, { pageUpToDate(p.id) }) { same = it }
    }

    private fun <T> act(f: app.folio.core.Folio.() -> T, then: (T) -> Unit = {}) {
        if (busy) return
        busy = true
        failed = null
        phone.call({ busy = false; failed = it.said; load() }, f) { busy = false; then(it); load() }
    }

    fun publish(page: String, old: PageOut?, want: PageWant) = act({ publishPage(page, old?.id, want) }) { left ->
        phone.notice = if (left > 0u) trOf("cloud-pub-left-out", mapOf("count" to left.toString())) else tr(if (old == null) "cloud-pub-published" else "cloud-pub-updated")
    }

    fun stop(p: PageOut) = act({ unpublishPage(p.id) })

    fun byItself(p: PageOut, on: Boolean) {
        all = all?.let { a -> a.copy(pages = a.pages.map { if (it.id == p.id) it.copy(want = it.want.copy(auto = on)) else it }) }
        act({ pageByItself(p.id, on); if (on) freshenPages() })
    }

    private var waiting: Job? = null

    /** Somebody stopped writing, or left: those that update by themselves do it. */
    fun freshen(after: Long) {
        if (phone.email == null || phone.notebook == null || all?.pages?.none { it.here && it.want.auto } == true) return
        waiting?.cancel()
        waiting = phone.viewModelScope.launch {
            delay(after)
            phone.call({}, { if (freshenPages()) published() else null }) { it?.let { all = it } }
        }
    }

    // -- a copy of another's

    fun found(p: PageSeen) { failed = null; seen = p }

    fun copy() {
        if (busy) return
        busy = true
        failed = null
        phone.call({ busy = false; failed = it.said }, { copyPage() }) {
            busy = false
            seen = null
            phone.notice = tr("cloud-pub-dup-done")
            phone.look()
            phone.go(Place.Page(it))
        }
    }

    fun leave() {
        waiting?.cancel()
        open = null
        all = null
        seen = null
    }
}
