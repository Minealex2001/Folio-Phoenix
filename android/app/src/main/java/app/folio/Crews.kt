package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.Crew
import app.folio.core.CrewBook
import app.folio.core.CrewInvited
import app.folio.core.Duty
import app.folio.core.Folio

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

    fun load() = phone.call({ failed = it.said }, { crews() }) { all = it; failed = null }

    /** What the server says of teams changed, maybe. */
    fun heard() {
        phone.call({}, { crewInvitations() }) { invitations = it }
        if (all != null) load()
    }

    /** Do it, and read them again. */
    private fun <T> act(f: Folio.() -> T, then: (T) -> Unit = {}) {
        if (busy) return
        busy = true
        wrong = null
        phone.call({ busy = false; wrong = it.said }, f) { busy = false; then(it); load() }
    }

    fun invite(c: Crew, email: String?, duty: Duty, then: (String) -> Unit) = act({ inviteToCrew(c.id, email, duty) }, then)
    fun withdraw(c: Crew, id: String, then: () -> Unit) = act({ withdrawFromCrew(c.id, id) }) { then() }
    fun duty(c: Crew, account: String, duty: Duty, then: () -> Unit) = act({ setDuty(c.id, account, duty) }) { then() }
    fun remove(c: Crew, account: String, then: () -> Unit) = act({ removeFromCrew(c.id, account) }) { then(); phone.relist() }
    fun leave(c: Crew, then: () -> Unit) = act({ leaveCrew(c.id) }) { then(); phone.relist() }
    fun password(b: CrewBook, password: String, then: () -> Unit) = act({ chooseCrewPassword(b.id, password) }) { then() }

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
        invitations = emptyList()
        answering = null
    }
}
