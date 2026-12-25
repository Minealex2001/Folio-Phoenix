package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.Face
import app.folio.core.Folio
import app.folio.core.Invited
import app.folio.core.Part
import app.folio.core.Shared
import app.folio.core.isCrewLink
import app.folio.core.isPageLink

/** What the phone knows of sharing: who is in the open notebook, who has it open, and who invites this account. */
class People(private val phone: Phone) {
    /** The sheet of «Compartir». */
    var open by mutableStateOf(false)
        private set
    var now by mutableStateOf<Shared?>(null)
    var failed by mutableStateOf<String?>(null)
    var busy by mutableStateOf(false)
        private set
    var faces by mutableStateOf(emptyList<Face>())
    /** Grows when who is in the notebook changes: where this person is has to be told again. */
    var read by mutableIntStateOf(0)
        private set

    var invitations by mutableStateOf(emptyList<Invited>())
    /** The one being answered. */
    var answering by mutableStateOf<Invited?>(null)
    /** The link of one is asked for. */
    var pasting by mutableStateOf(false)
    var wrong by mutableStateOf<String?>(null)

    fun show() {
        if (phone.notebook == null) return
        open = true
        failed = null
        now = null
        load()
    }

    fun close() {
        open = false
        failed = null
    }

    fun load() {
        val n = phone.notebook
        phone.call({ if (now == null) failed = it.said }, { sharing() }) { if (phone.notebook === n) now = it }
    }

    fun changed() {
        read++
        see()
        if (open) load()
    }

    fun see() { phone.call({}, { faces() }) { faces = it } }

    /** Another notebook, or none. */
    fun leave() {
        close()
        now = null
        faces = emptyList()
    }

    /** Do it, and read again who is in. */
    private fun <T> act(f: Folio.() -> T, then: (T) -> Unit = {}) {
        if (busy) return
        busy = true
        failed = null
        phone.call({ busy = false; failed = it.said; load() }, f) { busy = false; then(it); load() }
    }

    fun invite(email: String?, part: Part, then: (String) -> Unit) = act({ invite(email, part) }, then)
    fun withdraw(id: String) = act({ withdraw(id) })
    fun calendars(on: Boolean) {
        now = now?.copy(calendars = on)
        act({ letCalendars(on) }) { phone.look() }
    }
    fun part(account: String, part: Part) = act({ setPart(account, part) })
    fun remove(account: String) = act({ removePerson(account) })
    fun give(account: String) = act({ giveTo(account) })

    fun leaveShared() {
        if (busy) return
        busy = true
        failed = null
        phone.call({ busy = false; failed = it.said }, { leaveShared() }) {
            busy = false
            leave()
            phone.look()
            phone.out = true
        }
    }

    // -- invitations to this account

    fun heard(said: List<String>) {
        said.firstOrNull()?.let { phone.notice = it }
        phone.call({}, { invitations() }) { all ->
            invitations = all
            if (answering?.let { a -> all.none { it.id == a.id } } == true) answering = null
        }
        phone.relist()
    }

    /** The link of one that was touched in another app, until there is an account to answer with. */
    private var touched: String? = null

    fun link(link: String) {
        touched = link
        follow()
    }

    /** The account is known, or somebody signed in. */
    fun follow() {
        val l = touched ?: return
        if (phone.place == Place.Opening) return
        if (phone.email == null) return run { if (phone.place != Place.SignIn) phone.go(Place.SignIn) }
        touched = null
        wrong = null
        pasting = true
        paste(l)
    }

    fun answer(i: Invited) {
        wrong = null
        pasting = false
        answering = i
    }

    fun paste(link: String) {
        if (busy) return
        busy = true
        wrong = null
        if (isPageLink(link)) return phone.call({ busy = false; wrong = it.said }, { pageOf(link) }) { busy = false; pasting = false; phone.pages.found(it) }.let {}
        phone.call({ busy = false; wrong = it.said }, { if (isCrewLink(link)) crewInvitationOf(link) to null else null to invitationOf(link) }) { (crew, notebook) ->
            busy = false
            pasting = false
            crew?.let(phone.crews::answer)
            notebook?.let(::answer)
        }
    }

    fun accept(i: Invited, password: String?) {
        if (busy) return
        busy = true
        wrong = null
        phone.call({ busy = false; wrong = it.said }, { accept(i.id, password); invitations() }) {
            busy = false
            invitations = it
            answering = i.copy(waiting = true)
        }
    }

    fun decline(i: Invited) {
        if (busy) return
        busy = true
        wrong = null
        phone.call({ busy = false; wrong = it.said }, { decline(i.id); invitations() }) {
            busy = false
            invitations = it
            answering = null
        }
    }

    fun signedOut() {
        leave()
        invitations = emptyList()
        answering = null
        pasting = false
    }
}
