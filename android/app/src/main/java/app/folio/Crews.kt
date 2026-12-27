package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.Crew
import app.folio.core.CrewBook
import app.folio.core.CrewCould
import app.folio.core.CrewEvent
import app.folio.core.CrewInvited
import app.folio.core.CrewOwn
import app.folio.core.Duty
import app.folio.core.Enter
import app.folio.core.Folio
import app.folio.core.Problem

/** The teams of the account, and the invitations to others. */
class Crews(private val phone: Phone) {
    /** `null`: not read yet. */
    var all by mutableStateOf<List<Crew>?>(null)
    var failed by mutableStateOf<String?>(null)
    var busy by mutableStateOf(false)
        private set
    var invitations by mutableStateOf(emptyList<CrewInvited>())
    /** The one being answered. */
    var answering by mutableStateOf<CrewInvited?>(null)
    var wrong by mutableStateOf<String?>(null)

    /** What waits for the password of the account, and is done again with it. */
    var proof by mutableStateOf<((String) -> Unit)?>(null)
    /** The notebooks of this person that could be a team's. */
    var could by mutableStateOf(emptyList<CrewCould>())
        private set
    /** What happened in each team this person administrates. */
    var events by mutableStateOf(emptyMap<String, List<CrewEvent>>())
        private set

    /** Put by hand, in the pictures. */
    internal fun shown(could: List<CrewCould>, crew: String, said: List<CrewEvent>) { this.could = could; events = mapOf(crew to said) }

    fun load() = phone.call({ failed = it.said }, { crews() }) {
        all = it
        failed = null
        if (it.any { c -> c.gives }) phone.call({}, { crewCould() }) { l -> could = l }
        for (c in it) if (c.leads) phone.call({}, { crewEvents(c.id) }) { l -> events = events + (c.id to l) }
    }

    /** What the server says of teams changed, maybe. */
    fun heard() {
        phone.call({}, { crewInvitations() }) { invitations = it }
        if (all != null) load()
    }

    /** Do it, and read them again. */
    private fun <T> act(f: Folio.() -> T, prove: ((String) -> Unit)? = null, then: (T) -> Unit = {}) {
        if (busy) return
        busy = true
        wrong = null
        phone.call({ busy = false; if (it is Problem.Confirm && prove != null) proof = prove else wrong = it.said }, f) { busy = false; then(it); load() }
    }

    fun invite(c: Crew, email: String?, duty: Duty, then: (String) -> Unit) = act({ inviteToCrew(c.id, email, duty) }, then = then)
    fun withdraw(c: Crew, id: String, then: () -> Unit) = act({ withdrawFromCrew(c.id, id) }) { then() }
    fun duty(c: Crew, account: String, duty: Duty, then: () -> Unit) = act({ setDuty(c.id, account, duty) }) { then() }
    fun remove(c: Crew, account: String, then: () -> Unit) = act({ removeFromCrew(c.id, account) }) { then(); phone.relist() }
    fun leave(c: Crew, then: () -> Unit) = act({ leaveCrew(c.id) }) { then(); phone.relist() }
    fun password(b: CrewBook, password: String, then: () -> Unit) = act({ chooseCrewPassword(b.id, password) }) { then() }

    fun make(name: String, icon: String, then: () -> Unit) = act({ makeCrew(name, icon) }) { then() }
    fun rename(c: Crew, name: String, icon: String, then: () -> Unit) = act({ renameCrew(c.id, name, icon) }) { then() }
    fun dissolve(c: Crew, then: () -> Unit) = act({ dissolveCrew(c.id) }) { then(); phone.relist() }
    fun enter(c: Crew, b: CrewBook, enter: Enter, own: List<CrewOwn>, then: () -> Unit) = act({ crewEnter(c.id, b.id, enter, own) }) { then() }

    fun bring(c: Crew, b: CrewCould, password: String? = null, then: () -> Unit): Unit =
        act({ bringToCrew(c.id, b.id, b.name, password) }, { bring(c, b, it, then) }) { proof = null; then(); phone.relist() }

    fun give(c: Crew, b: CrewBook, account: String, password: String? = null, then: () -> Unit): Unit =
        act({ giveFromCrew(c.id, b.id, account, password) }, { give(c, b, account, it, then) }) { proof = null; then(); phone.relist() }

    fun answer(i: CrewInvited) {
        wrong = null
        answering = i
    }

    fun answer(i: CrewInvited, yes: Boolean) = act({ answerCrew(i.id, yes); crewInvitations() }) {
        invitations = it
        answering = if (yes) i.copy(waiting = true) else null
    }

    fun signedOut() {
        all = null
        could = emptyList()
        events = emptyMap()
        proof = null
        invitations = emptyList()
        answering = null
    }
}
