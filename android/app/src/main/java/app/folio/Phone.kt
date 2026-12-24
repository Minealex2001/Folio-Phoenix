package app.folio

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import app.folio.core.Folio
import app.folio.core.Notebook
import app.folio.core.NotebookRow
import app.folio.core.PageRow
import app.folio.core.Problem
import app.folio.core.Recent
import app.folio.core.SyncLook
import app.folio.core.SyncNow
import app.folio.core.Task
import app.folio.core.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.LocalDate
import java.time.LocalTime

/** Where the person is. */
sealed interface Place {
    data object Opening : Place
    data object Welcome : Place
    data object SignIn : Place
    data object Notebooks : Place
    data object Home : Place
    data class Page(val id: String) : Place
    data class Canvas(val page: String, val block: String, val writable: Boolean) : Place
    data object Tabs : Place
    data object Settings : Place
    data object Bars : Place
    data object Trash : Place

    /** With the bar at the bottom, the tree at the side and the palette above. */
    val framed get() = this == Home || this == Tabs || this is Page
}


val Problem.said: String
    get() = when (this) {
        is Problem.Offline -> text
        is Problem.NeedsPassword -> text
        is Problem.WrongSecret -> text
        is Problem.Other -> text
    }

/** Everything the screens show. Calls to the core are made one after another in [calls], away from the interface. */
class Phone(app: Application) : AndroidViewModel(app) {
    private val phone = app as FolioPhone
    val calls = phone.calls

    var place: Place by mutableStateOf(Place.Opening)
        private set
    private val behind = ArrayDeque<Place>()
    /** Whether the last step went forward, for the way the screens move. */
    var forward by mutableStateOf(true)
        private set

    var email: String? by mutableStateOf(null)
        private set
    var notebook: Notebook? by mutableStateOf(null)
        private set
    var notebooks: List<NotebookRow> by mutableStateOf(emptyList())
        private set
    var tree: List<PageRow> by mutableStateOf(emptyList())
        private set
    var recent: List<Recent> by mutableStateOf(emptyList())
        private set
    var open: List<Task> by mutableStateOf(emptyList())
        private set
    var done: List<Task> by mutableStateOf(emptyList())
        private set
    var sync: SyncNow by mutableStateOf(SyncNow(SyncLook.LOCAL, ""))
        private set
    var favorites: List<PageRow> by mutableStateOf(emptyList())
        private set
    /** The pages open, and which one is seen. */
    var tabs: List<String> by mutableStateOf(emptyList())
        private set
    val tabAt get() = (place as? Place.Page)?.let { tabs.indexOf(it.id) } ?: -1
    /** Which section of the start is seen: it is the same after coming back. */
    var section by mutableIntStateOf(0)
    /** What is over the screens. */
    var treeOpen by mutableStateOf(false)
    var palette by mutableStateOf(false)
    /** What is chosen in the palette goes in another tab. */
    var elsewhere = false
    /** A task is being caught in a line. */
    var catching by mutableStateOf(false)
    /** Shared from another app: it is asked where it goes as soon as there is a notebook open. */
    var sent: Sent? by mutableStateOf(null)
    /** Where each page was left. */
    val spots = HashMap<String, Pair<Int, Int>>()
    val likes = phone.likes

    var page: PageState? by mutableStateOf(null)
        private set
    /** Said for a moment at the bottom. */
    var notice: String? by mutableStateOf(null)
    /** Grows when files arrive: pictures look again. */
    var files by mutableIntStateOf(0)
        private set

    /** Ask whether the person wants to be told of their tasks. */
    var askNotices by mutableStateOf(false)
        private set
    /** Grows when they may have changed their mind in Android's settings. */
    var noticesLooked by mutableIntStateOf(0)
        private set
    /** A page asked for from outside, and its notebook's id. */
    private var wanted: Pair<String, String>? = null

    private var looking: Job? = null

    init {
        phone.watched = true
        viewModelScope.launch {
            phone.said.collect {
                when (it) {
                    is Said.Changed -> {
                        page?.let { p -> if (it.tree || p.id in it.pages || it.pages.isEmpty()) p.reload() }
                        look()
                    }
                    Said.Files -> files++
                    is Said.Sync -> sync = it.now
                    is Said.Ticked -> change { if (it.real) setStatus(it.page, it.block, "done") else setDone(it.page, it.block, true) }
                    Said.SignedOut -> {
                        email = null
                        notice = tr("mobile-signed-out")
                    }
                }
            }
        }
        viewModelScope.launch {
            val nb = withContext(calls) {
                val f = phone.folio
                val who = runCatching { f.resume() }.getOrNull()
                who to runCatching { f.openLast() }.getOrNull()
            }
            email = nb.first
            if (nb.second != null) opened(nb.second!!)
            else {
                listNotebooks()
                show(if (notebooks.isEmpty() && email == null) Place.Welcome else Place.Notebooks)
                arrive()
            }
        }
    }

    override fun onCleared() {
        phone.watched = false
    }

    val noticesAllowed get() = phone.reminders.allowed()

    fun noticesAsked() {
        askNotices = false
        noticesLooked++
        phone.reminders.asked()
    }

    /** From a notice: the page of its task. */
    fun goTo(notebook: String, page: String) {
        wanted = notebook to page
        arrive()
    }

    /** Asked for from the icon or the widget; it waits for the notebook. */
    private var asked: String? = null

    fun ask(what: String) {
        asked = what
        answer()
    }

    private fun answer() {
        val what = asked ?: return
        if (notebook == null || place == Place.Opening) return
        asked = null
        treeOpen = false
        palette = false
        catching = false
        if (what == MainActivity.TASKS || !place.framed) go(Place.Home)
        when (what) {
            MainActivity.TASK -> catching = true
            MainActivity.PAGE -> newPage(null)
            MainActivity.SEARCH -> palette = true
            MainActivity.TASKS -> section = 1
        }
    }

    private fun arrive() {
        val (nb, at) = wanted ?: return
        if (notebook?.id() == nb) {
            wanted = null
            return go(Place.Page(at))
        }
        // Not before the notebook of last time is there.
        if (place == Place.Opening) return
        page?.flush()
        call(failed = {
            // With a password: it is asked for there, and then its page opens.
            if (it !is Problem.NeedsPassword) wanted = null
            viewModelScope.launch {
                listNotebooks()
                show(Place.Notebooks)
            }
        }, f = { open(nb, null) }, then = ::opened)
    }

    // -- moving about

    /** With nothing behind. */
    private fun show(p: Place) {
        forward = true
        behind.clear()
        leavePage()
        place = p
    }

    fun go(p: Place, newTab: Boolean = false) {
        treeOpen = false
        palette = false
        if (p == place) return
        forward = true
        behind.addLast(place)
        ahead.clear()
        leavePage()
        if (p is Place.Page) openIn(p.id, newTab || elsewhere)
        elsewhere = false
        enter(p)
    }

    /** In the tab it has already, in the one being seen, or in a new one. */
    private fun openIn(id: String, newTab: Boolean) {
        if (id in tabs) return
        val at = tabAt
        keepTabs(if (at >= 0 && !newTab) tabs.toMutableList().also { it[at] = id } else tabs + id)
    }

    private fun keepTabs(v: List<String>) {
        tabs = v
        notebook?.let { likes.tabs(it.id(), v) }
    }

    fun closeTab(id: String) {
        val i = tabs.indexOf(id)
        if (i < 0) return
        keepTabs(tabs - id)
        behind.removeAll { it == Place.Page(id) }
        ahead.removeAll { it == Place.Page(id) }
    }

    fun closeTabs() {
        keepTabs(emptyList())
        behind.removeAll { it is Place.Page }
        ahead.clear()
    }

    /** The tab beside, sliding along the bar. */
    fun slideTab(by: Int) {
        val to = if (tabAt < 0) (if (by > 0) 0 else tabs.lastIndex) else tabAt + by
        val id = tabs.getOrNull(to) ?: return
        forward = by > 0
        leavePage()
        enter(Place.Page(id))
    }

    /** To the start, from anywhere. */
    fun home() {
        treeOpen = false
        if (place == Place.Home) return
        go(Place.Home)
        behind.clear()
    }

    /** The page seen last, from the tabs. */
    val lastPage get() = (behind.lastOrNull { it is Place.Page } as Place.Page?)?.id

    private val ahead = ArrayDeque<Place>()
    val canGoNext get() = ahead.isNotEmpty()

    fun goNext() {
        val p = ahead.removeLastOrNull() ?: return
        behind.addLast(place)
        forward = true
        leavePage()
        enter(p)
    }

    val canGoBack get() = behind.isNotEmpty()

    fun goBack() {
        val p = behind.removeLastOrNull() ?: return
        forward = false
        if (place.framed) ahead.addLast(place)
        leavePage()
        if (p is Place.Page) openIn(p.id, false)
        enter(p)
        look()
    }

    private fun enter(p: Place) {
        // Back from a canvas of the page, the page is what is wanted.
        val from = (place as? Place.Canvas)?.page
        if (p is Place.Page) page = notebook?.let { PageState(this, it, p.id, viewModelScope).apply { entered = from == p.id } }
        place = p
    }

    private fun leavePage() {
        page?.flush()
        page = null
    }

    /** The app is in front again. */
    fun back() {
        noticesLooked++
        if (notebook != null) {
            viewModelScope.launch(Dispatchers.IO) { phone.folio.online(true) }
            look()
        }
    }

    // -- calls

    /** Runs [f] on the core; what fails is said at the bottom, unless [failed] takes it. */
    fun <T> call(failed: ((Problem) -> Unit)? = null, f: Folio.() -> T, then: (T) -> Unit = {}): Job = viewModelScope.launch {
        try {
            then(withContext(calls) { phone.folio.f() })
        } catch (e: Problem) {
            if (failed != null) failed(e) else notice = e.said
        }
    }

    fun signedIn() {
        call(f = { email() }, then = { email = it })
        if (notebook != null) goBack() else viewModelScope.launch {
            listNotebooks()
            show(Place.Notebooks)
        }
    }

    fun signOut() = call(f = { signOut() }, then = { email = null })

    suspend fun listNotebooks() {
        notebooks = withContext(calls) { phone.folio.notebooks() }
    }

    fun opened(n: Notebook) {
        // The person chose another one.
        if (place != Place.Opening && wanted?.first != n.id()) wanted = null
        notebook = n
        tree = emptyList()
        favorites = emptyList()
        spots.clear()
        section = 0
        tabs = likes.tabs(n.id())
        show(Place.Home)
        arrive()
        answer()
        viewModelScope.launch(calls) { phone.today.shortcuts() }
        look()
    }

    /** Read again what the screens list. */
    fun look() {
        val n = notebook ?: return
        looking?.cancel()
        looking = viewModelScope.launch {
            val today = LocalDate.now().toString()
            val r = withContext(calls) { runCatching { Lists(n.tree(), n.favorites(), n.recent(12u), n.tasks(false, today), n.tasks(true, today), phone.folio.state()) } }
            r.getOrNull()?.let {
                tree = it.tree
                favorites = it.favorites
                val gone = tabs.filter { t -> it.tree.none { p -> p.id == t } }
                if (gone.isNotEmpty()) keepTabs(tabs - gone.toSet())
                recent = it.recent
                open = it.open
                done = it.done
                sync = it.sync
            }
            askNotices = withContext(calls) { runCatching { phone.reminders.plan(n); phone.today.write(n) }; phone.reminders.unasked }
        }
    }

    private class Lists(val tree: List<PageRow>, val favorites: List<PageRow>, val recent: List<Recent>, val open: List<Task>, val done: List<Task>, val sync: SyncNow)

    // -- the notebook

    fun newPage(parent: String?) {
        val n = notebook ?: return
        call(f = { n.createPage(parent, "") }, then = {
            look()
            go(Place.Page(it))
            page?.fresh = true
        })
    }

    fun trashPage(id: String) {
        val n = notebook ?: return
        closeTab(id)
        if (place == Place.Page(id)) goBack()
        call(f = { n.trashPage(id) }, then = { look() })
    }

    /** Something done to the notebook, which the lists show afterwards. */
    fun change(f: Notebook.() -> Unit) {
        val n = notebook ?: return
        call(f = { n.f() }, then = {
            look()
            page?.reload()
        })
    }

    fun favorite(id: String, on: Boolean) {
        favorites = if (on) favorites + listOfNotNull(tree.firstOrNull { it.id == id }) else favorites.filter { it.id != id }
        change { setFavorite(id, on) }
    }

    fun inbox() {
        val n = notebook ?: return
        call(f = { n.inboxPage() }, then = {
            look()
            go(Place.Page(it))
        })
    }

    fun tick(t: Task) = status(t, if (t.done) "todo" else "done")

    fun status(t: Task, status: String) {
        val n = notebook ?: return
        // At once, and as it is told afterwards.
        show(t.copy(done = status == "done", status = status))
        viewModelScope.launch {
            withContext(calls) { runCatching { if (t.real) n.setStatus(t.page, t.block, status) else n.setDone(t.page, t.block, status == "done") } }
            // It stays in its place for a moment, ticked.
            kotlinx.coroutines.delay(700)
            look()
        }
    }

    /** `due` as it is written: `2026-12-24` or `2026-12-24T18:30`. */
    fun plan(t: Task, due: String?) {
        show(t.copy(due = due?.take(10), minute = due?.drop(11)?.takeIf { it.isNotEmpty() }?.let { LocalTime.parse(it).run { (hour * 60 + minute).toUInt() } }))
        change { planTask(t.page, t.block, due) }
    }

    private fun show(now: Task) {
        open = open.map { if (it.block == now.block) now else it }
        done = done.map { if (it.block == now.block) now else it }
    }

    /** What was written in a line, to the inbox. */
    fun caught(line: String) {
        val today = LocalDate.now().toString()
        change { catchTask(line, today, null) }
        notice = tr("mobile-caught")
    }

    /** What another app shared, to the end of [to] or to the inbox. */
    fun keep(s: Sent, to: String?) {
        val n = notebook ?: return
        sent = null
        val c = getApplication<FolioPhone>()
        viewModelScope.launch {
            try {
                page?.takeIf { it.id == to }?.flush()
                val lost = withContext(calls) {
                    if (s.text.isNotEmpty()) n.keepText(to, s.text)
                    s.pictures.count { u -> readPicture(c, u)?.let { (b, name) -> n.keepPicture(to, b, name) } == null }
                }
                notice = if (lost > 0) tr("mobile-share-lost") else tr("mobile-caught")
            } catch (e: Problem) {
                notice = e.said
            }
            page?.takeIf { to == null || it.id == to }?.reload()
            look()
        }
    }

    fun language(l: String) {
        likes.language(l)
        viewModelScope.launch {
            withContext(calls) { phone.speak(); phone.today.shortcuts(); phone.today.draw() }
            spoken++
            look()
        }
    }

    /** Grows when the language changes. */
    var spoken by mutableIntStateOf(0)
        private set
}
