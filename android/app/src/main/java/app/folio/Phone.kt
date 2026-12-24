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
import java.util.UUID

/** Where the person is. */
sealed interface Place {
    data object Opening : Place
    data object Welcome : Place
    data object SignIn : Place
    data object Notebooks : Place
    data object Home : Place
    data class Page(val id: String) : Place
    data object Search : Place
    data object Settings : Place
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

    fun go(p: Place) {
        if (p == place) return
        forward = true
        behind.addLast(place)
        leavePage()
        enter(p)
    }

    val canGoBack get() = behind.isNotEmpty()

    fun goBack() {
        val p = behind.removeLastOrNull() ?: return
        forward = false
        leavePage()
        enter(p)
        look()
    }

    private fun enter(p: Place) {
        if (p is Place.Page) page = notebook?.let { PageState(this, it, p.id, viewModelScope) }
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
        show(Place.Home)
        arrive()
        look()
    }

    /** Read again what the screens list. */
    fun look() {
        val n = notebook ?: return
        looking?.cancel()
        looking = viewModelScope.launch {
            val today = LocalDate.now().toString()
            val r = withContext(calls) { runCatching { Lists(n.tree(), n.recent(12u), n.tasks(false, today), n.tasks(true, today), phone.folio.state()) } }
            r.getOrNull()?.let {
                tree = it.tree
                recent = it.recent
                open = it.open
                done = it.done
                sync = it.sync
            }
            askNotices = withContext(calls) { runCatching { phone.reminders.plan(n) }; phone.reminders.unasked }
        }
    }

    private class Lists(val tree: List<PageRow>, val recent: List<Recent>, val open: List<Task>, val done: List<Task>, val sync: SyncNow)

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
        goBack()
        call(f = { n.trashPage(id) }, then = { look() })
    }

    fun tick(t: Task) {
        val n = notebook ?: return
        // At once, and as it is told afterwards.
        val now = t.copy(done = !t.done)
        open = open.map { if (it.block == t.block) now else it }
        done = done.map { if (it.block == t.block) now else it }
        viewModelScope.launch {
            withContext(calls) { runCatching { n.setDone(t.page, t.block, now.done) } }
            // It stays in its place for a moment, ticked.
            kotlinx.coroutines.delay(700)
            look()
        }
    }

    /** On the page called «Tareas» (made if there is none), at the end. */
    fun newTask(text: String, due: LocalDate?, at: LocalTime?) {
        val n = notebook ?: return
        val name = tr("mobile-tasks")
        call(f = {
            val page = n.tree().firstOrNull { it.title == name && !it.section }?.id ?: n.createPage(null, name)
            n.add(page, null, "task", text.trim(), due?.let { d -> if (at == null) "$d" else "%sT%02d:%02d".format(d, at.hour, at.minute) }, UUID.randomUUID().toString())
        }, then = { look() })
    }
}
