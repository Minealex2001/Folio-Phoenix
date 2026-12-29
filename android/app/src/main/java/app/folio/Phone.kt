package app.folio

import android.app.Activity
import android.app.Application
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import app.folio.core.CalEvent
import app.folio.core.CalendarRow
import app.folio.core.Clash
import app.folio.core.ClashAnswer
import app.folio.core.EventDraft
import app.folio.core.Folio
import app.folio.core.Lost
import app.folio.core.MeetingItem
import app.folio.core.Notebook
import app.folio.core.NotebookRow
import app.folio.core.PageRow
import app.folio.core.Problem
import app.folio.core.Reach
import app.folio.core.Recent
import app.folio.core.RecordLook
import app.folio.core.Recording
import app.folio.core.Stencil
import app.folio.core.SyncLook
import app.folio.core.SyncNow
import app.folio.core.Task
import app.folio.core.linkTarget
import app.folio.core.tr
import app.folio.core.trOf
import app.folio.ui.Shape
import app.folio.ui.at
import java.time.LocalDate
import java.time.LocalTime
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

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
    data object Arrange : Place
    data object Crews : Place
    data object Cloud : Place
    data object Published : Place
    data object Synced : Place
    data object Copies : Place
    data object Lockup : Place
    data object Quill : Place
    data object QuillWeb : Place
    data object QuillTasks : Place
    data object QuillApps : Place
    data object CalLinks : Place
    data class CalAccount(val id: String) : Place
    data object Links : Place
    data object Voices : Place
    data class Paper(val page: String, val block: String, val hash: String, val name: String) : Place
    data object Music : Place
    data object MusicSetup : Place
    data object Player : Place
    data class Shelf(val of: app.folio.core.MusicShelf) : Place
    data class LinkChan(val id: String) : Place
    data class QuillApp(val id: String) : Place
    data object QuillUsage : Place
    data object QuillMemory : Place
    data object Assistant : Place
    data object Trash : Place
    data object Graph : Place
    data object Recording : Place
    data class Meeting(val page: String, val block: String) : Place
    data object Ears : Place
    data object About : Place
    data object Licenses : Place
    data class Kanban(val page: String, val block: String, val writable: Boolean) : Place
    data class Drive(val page: String, val block: String, val writable: Boolean) : Place
    data class Data(val page: String, val block: String, val writable: Boolean) : Place

    /** With the bar at the bottom, the tree at the side and the palette above. */
    val framed get() = this == Home || this == Tabs || this is Page
}


val Problem.said: String
    get() = when (this) {
        is Problem.Offline -> text
        is Problem.NeedsPassword -> text
        is Problem.Confirm -> text
        is Problem.WrongSecret -> text
        is Problem.Deleting -> text
        is Problem.Damaged -> text
        is Problem.Other -> text
    }

/** How many days of the calendar are read at each side of the one seen. */
private const val FAR = 100L

/** A meeting to be recorded: [on] a page that exists, or in one of its own. */
class Starting(val on: String?)

/** Everything the screens show. Calls to the core are made one after another in [calls], away from the interface. */
class Phone(app: Application) : AndroidViewModel(app) {
    private val phone = app as FolioPhone
    val calls = phone.calls

    /** For what waits for another machine, out of the row of [calls]. */
    val core get() = phone.folio

    var place: Place by mutableStateOf(Place.Opening)
        private set
    private val behind = ArrayDeque<Place>()
    /** Whether the last step went forward, for the way the screens move. */
    var forward by mutableStateOf(true)
        private set

    var email: String? by mutableStateOf(null)
        internal set
    var notebook: Notebook? by mutableStateOf(null)
        private set
    var notebooks: List<NotebookRow> by mutableStateOf(emptyList())
        internal set
    var tree: List<PageRow> by mutableStateOf(emptyList())
        private set
    var recent: List<Recent> by mutableStateOf(emptyList())
        private set
    /** What was changed on two devices at once. */
    var clashes: List<Clash> by mutableStateOf(emptyList())
        private set
    var open: List<Task> by mutableStateOf(emptyList())
        private set
    var done: List<Task> by mutableStateOf(emptyList())
        private set
    /** The day seen in the calendar, and what there is some weeks around it. */
    var day: LocalDate by mutableStateOf(LocalDate.now())
        private set
    var events: List<CalEvent> by mutableStateOf(emptyList())
        private set
    var calendars: List<CalendarRow> by mutableStateOf(emptyList())
        private set
    var meetings: List<MeetingItem> by mutableStateOf(emptyList())
        private set
    /** Recordings that never ended. */
    var lost: List<Lost> by mutableStateOf(emptyList())
        internal set
    val meets = phone.meets
    val renew = phone.renew
    /** What comes next, this week. */
    var soon: CalEvent? by mutableStateOf(null)
        private set
    var writes by mutableStateOf(true)
        private set
    /** Grows when it is another notebook or a day far from the one before. */
    var calendarRead by mutableIntStateOf(0)
        private set
    /** The event just written: its day shows it, whatever the hour. */
    var kept: EventDraft? by mutableStateOf(null)
    private var around: LocalDate? = null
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
    /** The templates are being looked at. */
    var stencils by mutableStateOf(false)
    /** A meeting about to be recorded. */
    var meeting: Starting? by mutableStateOf(null)
    /** Shared from another app: it is asked where it goes as soon as there is a notebook open. */
    var sent: Sent? by mutableStateOf(null)
    /** How the window is laid out now. */
    var shape by mutableStateOf(Shape.Phone)
    /** The part of the settings being seen, where they have two columns. */
    var settingsAt by mutableIntStateOf(0)
    /** Where each page was left. */
    val spots = HashMap<String, Pair<Int, Int>>()
    val likes = phone.likes
    val synced = Synced(this)
    val copies = Copies(this)
    val quill = QuillState(this, phone, viewModelScope)

    var page: PageState? by mutableStateOf(null)
        private set
    /** Said for a moment at the bottom. */
    var notice: String? by mutableStateOf(null)
    /** Grows when another device changes something. */
    var edits by mutableIntStateOf(0)
        private set
    /** Grows when files arrive: pictures look again. */
    var files by mutableIntStateOf(0)
        private set

    /** Ask whether the person wants to be told of their tasks. */
    var askNotices by mutableStateOf(false)
        private set
    /** Grows when they may have changed their mind in Android's settings. */
    var noticesLooked by mutableIntStateOf(0)
        private set
    /** Asked for from outside. */
    private class Wanted(val notebook: String, val page: String, val day: String?, /** Only that it is open. */ val only: Boolean = false)
    private var wanted: Wanted? = null

    val people = People(this)
    val crews = Crews(this)
    val pages = Pages(this)
    val talks = Talks(this)
    val linked = Linked(this)
    val desk = Desk(this)
    val music = Music(this) { phone.folio.tunes() }
    /** The server of the account lets this app use its passkeys. */
    var passkeys by mutableStateOf(false)
    /** The open notebook is only of this phone because this person left it. */
    var out by mutableStateOf(false)

    private var looking: Job? = null

    /** How many times the core said how the sync goes. */
    private var heard = 0

    init {
        phone.watched = true
        phone.shown = { notebook }
        viewModelScope.launch {
            phone.said.collect {
                when (it) {
                    is Said.Changed -> {
                        edits++
                        page?.let { p -> if (it.tree || p.id in it.pages || it.pages.isEmpty()) p.reload() }
                        look()
                    }
                    Said.Files -> files++
                    is Said.Sync -> { heard++; if (it.now.look == SyncLook.FAILED && sync.look != SyncLook.FAILED) desk.trouble(false); sync = it.now }
                    is Said.Ticked -> change { it.it.on(this) }
                    is Said.Invitations -> { people.heard(it.said); crews.heard() }
                    Said.Moved -> people.see()
                    Said.People -> { people.changed(); talks.load() }
                    Said.Talked -> talks.load()
                    is Said.Liked -> { synced.load(); quill.look(); if (it.language) respeak() }
                    Said.Synced -> synced.load()
                    Said.Asking -> call({}, { cloudAsking() }) { l -> if (guest == null || l.none { it.link == guest?.link }) guest = l.firstOrNull() }
                    Said.SignedOut -> {
                        people.signedOut(); crews.signedOut()
                        email = null; cloudHome = null; cloudTakes = emptyList(); guest = null
                        notice = tr("mobile-signed-out")
                    }
                }
            }
        }
        viewModelScope.launch { while (true) { kotlinx.coroutines.delay(60_000); copies.look() } }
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
            people.follow()
        }
    }

    override fun onCleared() {
        phone.watched = false
        phone.shown = { null }
    }

    val noticesAllowed get() = phone.reminders.allowed()

    fun noticesAsked() {
        askNotices = false
        noticesLooked++
        phone.reminders.asked()
    }

    /** From a notice: the page of its task. To a [page], or if there is none to a [day] of the calendar. */
    fun goTo(notebook: String, page: String, day: String? = null) {
        wanted = Wanted(notebook, page, day)
        arrive()
    }

    /** The block to go to once its page is there. */
    var seek: String? by mutableStateOf(null)

    /** A `folio://` address, from here or from another app: it only ever goes somewhere. */
    fun follow(link: String) {
        val t = linkTarget(link) ?: return
        seek = t.block
        if (t.notebook == null && notebook != null) go(Place.Page(t.page)) else goTo(t.notebook.orEmpty(), t.page)
    }

    /** Asked for from the icon or the widget; it waits for the notebook. */
    private var asked: String? = null
    private var which: String? = null

    /** What a widget opens with, in `ui/Doors.kt`. */
    var door: Door? by mutableStateOf(null)
    /** A new event, when the calendar is there. */
    var making by mutableStateOf(false)

    /** [into]: the notebook it is for. */
    fun ask(what: String, one: String? = null, into: String? = null) {
        asked = what
        which = one
        if (into != null && notebook?.id() != into) {
            wanted = Wanted(into, "", null, true)
            return arrive()
        }
        answer()
    }

    private fun answer() {
        val what = asked ?: return
        if (notebook == null || place == Place.Opening || wanted != null) return
        asked = null
        door = null
        treeOpen = false
        palette = false
        catching = false
        meeting = null
        if (what == MainActivity.TASKS || what == MainActivity.EVENT || !place.framed) go(Place.Home)
        when (what) {
            MainActivity.TASK -> catching = true
            MainActivity.PAGE -> newPage(null)
            MainActivity.SEARCH -> palette = true
            MainActivity.TASKS -> section = 1
            MainActivity.QUILL -> go(Place.Quill)
            MainActivity.CHAT -> { which?.let(quill::read); quill.show() }
            MainActivity.MEETING -> if (meets.now != null) go(Place.Recording) else section = 3
            MainActivity.ASK -> { quill.show(); quill.typing = true }
            MainActivity.ASK_PHOTO -> door = Door.AskPhoto
            MainActivity.ASK_VOICE -> door = Door.AskVoice
            MainActivity.DICTATE -> door = Door.Dictate
            MainActivity.SHOT -> door = Door.Shot
            MainActivity.RECORD -> newMeeting()
            MainActivity.EVENT -> { section = 2; making = true }
        }
    }

    private fun arrive() {
        val w = wanted ?: return
        // Of the notebook that is open, whichever it is.
        val nb = w.notebook.ifEmpty { if (place == Place.Opening) return; notebook?.id() ?: return run { wanted = null } }
        if (notebook?.id() == nb) {
            wanted = null
            if (w.only) return
            if (w.page.isNotEmpty()) return go(Place.Page(w.page))
            w.day?.let { runCatching { see(LocalDate.parse(it)) } }
            section = 2
            return home()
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

    /** Closed from its own cross: if it was the one being seen, the one beside comes. */
    fun shutTab(id: String) {
        if ((place as? Place.Page)?.id != id) return closeTab(id)
        val i = tabs.indexOf(id)
        val next = tabs.getOrNull(i + 1) ?: tabs.getOrNull(i - 1)
        leavePage()
        forward = false
        enter(if (next != null) Place.Page(next) else Place.Home)
        closeTab(id)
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

    /** The tree, over the page: from anywhere. */
    fun showTree() {
        if (!place.framed) home()
        treeOpen = true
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
        val from = (place as? Place.Canvas)?.page ?: (place as? Place.Data)?.page ?: (place as? Place.Kanban)?.page
        if (p is Place.Page) page = notebook?.let { PageState(this, it, p.id, viewModelScope).apply { entered = from == p.id } }
        place = p
    }

    private fun leavePage() {
        page?.flush()
        if (page != null) pages.freshen(5_000)
        page = null
    }

    // -- a notebook with a password

    val finger get() = phone.finger
    /** The one that is open has a password. */
    var secret by mutableStateOf(false)
        private set
    /** The key that opens it with the finger. */
    var quick: String? by mutableStateOf(null)
        private set
    private var shutsAfter: UInt? = null
    private var leftAt = 0L

    /** Out of sight. */
    fun left() {
        page?.flush()
        if (page != null) pages.freshen(0)
        if (people.faces.isNotEmpty() || people.read > 0) tellHere(false)
        leftAt = SystemClock.elapsedRealtime()
        linked.rest()
        desk.rest()
        quill.learnOff()
        music.rest()
        val n = notebook ?: return
        // The setting may have come from another device.
        if (secret && meets.going == null) viewModelScope.launch(calls) { runCatching { phone.folio.outOfSight(true) } }
        if (secret) viewModelScope.launch { shutsAfter = withContext(calls) { runCatching { n.shutsAfter() }.getOrNull() } }
    }

    /** Shut it: its password or the finger open it again. */
    fun shut() {
        if (notebook == null) return
        page?.flush()
        quill.leave()
        people.leave()
        pages.leave()
        talks.leave()
        linked.leave()
        desk.leave()
        catching = false
        meeting = null
        treeOpen = false
        palette = false
        notebook = null
        secret = false
        quick = null
        tree = emptyList()
        recent = emptyList()
        open = emptyList()
        done = emptyList()
        events = emptyList()
        meetings = emptyList()
        lost = emptyList()
        soon = null
        show(Place.Notebooks)
        viewModelScope.launch {
            withContext(calls) { phone.folio.closeNotebook(); Lent.clear(phone) }
            listNotebooks()
        }
    }

    /** Take [n] away from this phone, as [how] does it. */
    fun takeAway(n: NotebookRow, failed: (String) -> Unit, how: Folio.() -> Unit, then: () -> Unit) {
        val open = notebook?.id() == n.id
        if (open) page?.flush()
        call({ failed(it.said); viewModelScope.launch { listNotebooks() } }, {
            how()
            if (n.here) runCatching { phone.reminders.forget(n.id); phone.widgets.forget(n.id) }
        }) {
            if (open) shut() else viewModelScope.launch { listNotebooks() }
            then()
        }
    }

    // -- meetings

    /** With the microphone allowed already. */
    fun record(title: String, on: String?, far: Boolean = false) {
        val n = notebook ?: return
        if (meets.now?.look?.over == false) return go(Place.Recording)
        page?.flush()
        call(f = { n.meetingRecord(title.ifBlank { app.folio.ui.meetingName() }, on, far) }, then = ::recording)
    }

    /** Its name and where it goes, before anything is recorded. */
    fun newMeeting(on: String? = null) { if (meets.now?.look?.over == false) go(Place.Recording) else meeting = Starting(on) }

    fun renameMeeting(page: String, block: String, title: String) = change { meetingRename(page, block, title) }

    fun dropMeeting(page: String, block: String) {
        if (place == Place.Meeting(page, block)) goBack()
        change { meetingDelete(page, block) }
    }

    /** What is being recorded, thrown away. */
    fun dropRecording() {
        val r = meets.going ?: return
        call(f = { r.dropIt() }, then = { meets.refresh() })
    }

    fun nameRecording(title: String) {
        val r = meets.going ?: return
        call(f = { r.rename(title) }, then = { meets.refresh(); look() })
    }

    /** Once this notebook lets its recordings go to Quill Cloud. */
    fun far(then: () -> Unit) {
        val n = notebook ?: return
        call(f = { n.meetCloudAllowed() }, then = { yes ->
            if (yes) then() else quill.asked = Asked("Quill Cloud", quill.hears?.who.orEmpty(), tr("quillset-cloud-sent-audio")) { call(f = { n.meetCloudAllow() }, then = { then() }) }
        })
    }

    fun hear(page: String, block: String, far: Boolean = false) {
        val n = notebook ?: return
        call(f = { n.meetingHear(page, block, far) }, then = ::recording)
    }

    fun recover(l: Lost, far: Boolean = false) {
        val n = notebook ?: return
        call(f = { n.meetingRecover(l.id, far) }, then = ::recording)
    }

    fun forget(l: Lost) {
        lost = lost - l
        change { meetingForget(l.id) }
    }

    private fun recording(r: Recording) {
        meets.follow(r)
        go(Place.Recording)
    }

    /** It ended: its page takes the place of the recording. */
    fun recorded() {
        val r = meets.now ?: return
        if (!r.look.over) return
        val here = place == Place.Recording
        meets.seen()
        look()
        page?.reload()
        if (r.look == RecordLook.DROPPED) {
            if (here) goBack()
            return
        }
        // What there is left of the ink is another.
        if (r.far) quill.look()
        if (r.look == RecordLook.FAILED || r.look == RecordLook.KEPT) {
            notice = r.trouble
            if (here) goBack()
            return
        }
        if (here && r.notebook == notebook?.id()) {
            forward = true
            enter(Place.Meeting(r.page, r.block))
        } else if (here) goBack() else notice = tr("mobile-meet-ready")
    }

    /** From now on the finger opens [n]. */
    fun fingerOn(screen: Activity, n: Notebook, password: String, failed: (String) -> Unit = { notice = it }, done: () -> Unit = {}) = viewModelScope.launch {
        try {
            val key = withContext(calls) { n.quickMake(password) }
            val old = n.quick()
            if (finger.keep(screen, key.reference, key.secret, n.name())) {
                withContext(calls) { n.quickKeep(key) }
                old?.let(finger::drop)
                if (notebook === n) quick = key.reference
            }
            done()
        } catch (e: Problem) {
            failed(e.said)
        }
    }

    fun fingerOff() {
        val n = notebook ?: return
        val old = quick
        quick = null
        call(f = { n.quickDrop() }, then = { old?.let(finger::drop) })
    }

    /** It opened with the password there was. */
    fun fingerGone() {
        quick?.let(finger::drop)
        quick = null
    }

    /** [how] closes the open notebook and opens it another way: whoever was asking it lets go. */
    fun <T> turn(work: Work, failed: (String) -> Unit, how: Folio.() -> T, then: (T) -> Unit) {
        page?.flush()
        looking?.cancel()
        quill.leave()
        people.leave()
        pages.leave()
        talks.leave()
        linked.leave()
        desk.leave()
        fingerGone()
        work.go(failed, { how() }, then)
    }

    /** What was to turn did not: the notebook is the one it was, opened again. */
    fun lookAgain() = call({}, { current() }) { if (it != null) { notebook = it; look() } }

    fun listAgain() { viewModelScope.launch { listNotebooks() } }

    /** A notebook just made, which was not opened yet. */
    fun openNew(id: String) {
        page?.flush()
        call({ if (it !is Problem.NeedsPassword) notice = it.said; viewModelScope.launch { listNotebooks(); if (place != Place.Notebooks) go(Place.Notebooks) } }, { open(id, null) }, ::opened)
    }

    /** The app is in front again. */
    fun back() {
        noticesLooked++
        music.follow()
        renew.look()
        val after = shutsAfter
        shutsAfter = null
        val away = SystemClock.elapsedRealtime() - leftAt
        fun due(minutes: UInt?) = minutes != null && meets.going == null && away >= minutes.toLong() * 60_000
        if (due(after)) return shut()
        // Android stopped Folio before it had read when the notebook shuts: it is read now.
        val n = notebook
        if (after == null && secret && n != null) viewModelScope.launch { if (due(withContext(calls) { runCatching { n.shutsAfter() }.getOrNull() }) && notebook === n) shut() }
        if (n != null) {
            viewModelScope.launch(calls) { phone.folio.outOfSight(false); phone.folio.online(true) }
            look()
            readDiary()
            linked.follow()
            desk.follow()
            quill.learnOn()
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

    /** The account, and what takes its space, as they were last read. */
    var cloudHome by mutableStateOf<app.folio.core.CloudHome?>(null)
    var cloudTakes by mutableStateOf(emptyList<app.folio.core.CloudTakes>())

    fun lockedSync() = phone.folio.cloudLockedSync()

    /** The device that asks for the keys. */
    var guest by mutableStateOf<app.folio.core.CloudGuest?>(null)

    fun readEmail() = call({}, { email() }) { email = it }

    fun signedIn() {
        call(f = { email() }, then = { email = it; people.follow() })
        if (notebook != null) goBack() else viewModelScope.launch {
            listNotebooks()
            show(Place.Notebooks)
        }
    }

    /** The notebooks stay on the phone. */
    fun deleteAccount(password: String, failed: (String) -> Unit, then: () -> Unit) = call({ failed(it.said) }, { deleteAccount(password) }) { at ->
        email = null
        notice = trOf("mobile-account-goes", mapOf("date" to java.time.Instant.ofEpochMilli(at).atZone(java.time.ZoneId.systemDefault()).toLocalDate().let { app.folio.ui.longDay(it) }))
        then()
    }

    fun signOut() = call(f = { signOut() }, then = { email = null; cloudHome = null; cloudTakes = emptyList(); people.signedOut(); crews.signedOut(); pages.leave() })

    /** Read again the list, if it is on the screen. */
    fun relist() { if (place == Place.Notebooks) viewModelScope.launch { listNotebooks() } }

    /** It goes to the cloud again, as one of this account. */
    fun putUp() = call(f = { putUp() }, then = { out = false; look() })

    /** Tell the others where this person is. */
    fun tellHere(on: Boolean) {
        val at = page?.takeIf { place is Place.Page }
        val l = at?.current
        val (text, cursor) = l?.text.orEmpty() to (l?.cursor ?: 0)
        val (id, block) = at?.id to l?.id
        call({}, { here(on, id, block, text, cursor.toUInt()) })
    }

    suspend fun listNotebooks() {
        notebooks = withContext(calls) { phone.folio.notebooks() }
    }

    fun opened(n: Notebook) {
        // The person chose another one.
        if (place != Place.Opening && wanted?.notebook != n.id()) wanted = null
        notebook = n
        tree = emptyList()
        favorites = emptyList()
        spots.clear()
        section = 0
        day = LocalDate.now()
        around = null
        events = emptyList()
        meetings = emptyList()
        lost = emptyList()
        soon = null
        tabs = likes.tabs(n.id())
        secret = n.hasPassword()
        quick = null
        shutsAfter = null
        if (secret) call(f = { n.quick() }, then = { if (notebook === n) quick = it?.takeIf(finger::has) })
        show(Place.Home)
        quill.leave()
        people.leave()
        pages.leave()
        talks.leave()
        linked.leave()
        desk.leave()
        // What was written with no connection.
        pages.freshen(15_000)
        call(f = { staysOut() }, then = { out = it })
        people.see()
        arrive()
        answer()
        viewModelScope.launch(calls) { phone.widgets.shortcuts() }
        look()
        readDiary()
        linked.follow()
        desk.follow()
        quill.learnOn()
        linked.look()
    }

    /** For the pictures of the screens. */
    internal fun pretend(all: List<Clash>) { clashes = all }

    fun settle(c: Clash, how: ClashAnswer) {
        val n = notebook ?: return
        page?.flush()
        call(failed = { notice = tr("cloud-conflict-failed") }, f = { n.settle(c.id, how) }) { clashes = clashes.filter { it.id != c.id }; page?.reload(); look() }
    }

    /** The phone's own calendars that are seen here, read again. */
    fun readDiary() {
        val n = notebook ?: return
        if (!Diary.may(phone)) return
        call(failed = { }, f = {
            // A few months back and a year ahead, as on a computer.
            n.deviceShown().calendars.count { id -> runCatching { n.deviceEvents(id, Diary.events(phone, id, 180, 400)) }.getOrDefault(false) }
        }, then = { look() })
    }

    /** The one whose old recordings were looked at already. */
    private var tidied: Notebook? = null

    /** Read again what the screens list. */
    fun look() {
        val n = notebook ?: return
        desk.soon()
        looking?.cancel()
        looking = viewModelScope.launch {
            val today = LocalDate.now().toString()
            val before = heard
            val r = withContext(calls) { runCatching { Lists(n.tree(), n.favorites(), n.recent(12u), n.tasks(false, today), n.tasks(true, today), phone.folio.state()) } }
            if (tidied !== n) {
                tidied = n
                withContext(calls) { runCatching { n.meetingsTidy(likes.keepSound) } }
            }
            val met = withContext(calls) { runCatching { n.meetings() to n.meetingsLost() } }.getOrNull()
            if (met != null && notebook === n) { meetings = met.first; lost = met.second }
            readEvents(n)
            withContext(calls) { runCatching { n.clashes() } }.getOrNull()?.let { if (notebook === n) clashes = it }
            r.getOrNull()?.let {
                tree = it.tree
                favorites = it.favorites
                val gone = tabs.filter { t -> it.tree.none { p -> p.id == t } }
                if (gone.isNotEmpty()) keepTabs(tabs - gone.toSet())
                recent = it.recent
                open = it.open
                done = it.done
                // What was said while this was read is newer, and is not said twice.
                if (heard == before) sync = it.sync
            }
            askNotices = withContext(calls) { runCatching { phone.reminders.plan(n); phone.widgets.write(n) }; phone.reminders.unasked }
        }
    }

    private suspend fun readEvents(n: Notebook) {
        val at = day
        val now = java.time.LocalDateTime.now()
        val today = now.toLocalDate()
        val r = withContext(calls) { runCatching { Dates(n.calendars(), n.events("${at.minusDays(FAR)}", "${at.plusDays(FAR)}"), n.events("$today", "${today.plusDays(7)}"), n.writable()) } }.getOrNull() ?: return
        if (notebook !== n) return
        calendars = r.calendars
        writes = r.writes
        soon = r.soon.firstOrNull { !it.allDay && LocalDate.parse(it.lastDay).atStartOfDay().plusMinutes(it.endMinute.toLong()) > now }
        // Another day was chosen meanwhile, and it is far: that one is read by itself.
        if (at != day && around != null && kotlin.math.abs(java.time.temporal.ChronoUnit.DAYS.between(at, day)) > FAR - 45) return
        events = r.events
        if (around == null) calendarRead++
        around = at
    }

    private class Dates(val calendars: List<CalendarRow>, val events: List<CalEvent>, val soon: List<CalEvent>, val writes: Boolean)

    /** Another day in the calendar. */
    fun see(d: LocalDate) {
        day = d
        val n = notebook ?: return
        // A month and its sides are always there before they are seen.
        if (around?.let { kotlin.math.abs(java.time.temporal.ChronoUnit.DAYS.between(it, d)) > FAR - 45 } != false) viewModelScope.launch { readEvents(n) }
    }

    /** At once, and as it is told afterwards. */
    fun moveEvent(e: CalEvent, to: EventDraft, reach: Reach) {
        events = events.map { if (it.key == e.key) it.copy(day = to.day, minute = to.minute, lastDay = to.lastDay, endMinute = to.endMinute) else it }
        changeEvents(e.calendar) { changeEvent(e.at(), to, reach) }
    }

    /** One of an account goes to its server at once. */
    fun changeEvents(calendar: String, f: Notebook.() -> Unit) {
        val n = notebook ?: return
        call(f = { n.f() }, then = {
            look()
            if (calendars.any { it.id == calendar && !it.own }) linked.send(calendar)
        })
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

    fun fromTemplate(t: Stencil, day: String) {
        val n = notebook ?: return
        stencils = false
        call(f = { n.useTemplate(t.id, t.mine, null, day) }, then = { look(); go(Place.Page(it)) })
    }

    fun duplicatePage(id: String) {
        val n = notebook ?: return
        call(f = { n.duplicatePage(id) }, then = { look(); go(Place.Page(it)) })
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

    /** What was written in a line, to the end of [to] or to the inbox. */
    fun caught(line: String, to: String?) {
        val today = LocalDate.now().toString()
        notebook?.let { likes.into(it.id(), to.orEmpty()) }
        page?.takeIf { it.id == to }?.flush()
        change { catchTask(line, today, to) }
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
                    for ((b, name) in s.pictures) n.keepPicture(to, b, name)
                    s.files.count { u ->
                        if (c.contentResolver.getType(u)?.startsWith("image/") == true) readPicture(c, u)?.let { (b, name) -> n.keepPicture(to, b, name) } == null
                        else Lent.take(c, u)?.let { f -> try { n.keepFile(to, f.path) } finally { f.delete() } } == null
                    }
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
        respeak()
    }

    private fun respeak() {
        viewModelScope.launch {
            withContext(calls) { phone.speak(); phone.widgets.shortcuts(); phone.widgets.draw() }
            spoken++
            look()
        }
    }

    /** Grows when the language changes. */
    var spoken by mutableIntStateOf(0)
        private set
}
