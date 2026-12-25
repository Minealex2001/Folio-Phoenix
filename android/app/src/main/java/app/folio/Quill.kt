package app.folio

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.Notebook
import app.folio.core.Problem
import app.folio.core.QuillAnswer
import app.folio.core.QuillChat
import app.folio.core.QuillChatRow
import app.folio.core.QuillCloud
import app.folio.core.QuillEars
import app.folio.core.MeetCloud
import app.folio.core.QuillNow
import app.folio.core.QuillPainter
import app.folio.core.QuillTurn
import app.folio.core.QuillWho
import app.folio.core.tr
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A conversation as the screen has it. What the core says of another one does not reach it. */
class Talk(val temporary: Boolean) : QuillEars {
    val turns = mutableStateListOf<QuillTurn>()
    var chat: QuillChat? = null
    /** From when it is asked until it ended. */
    var busy by mutableStateOf(false)
    private val main = Handler(Looper.getMainLooper())

    override fun turn(at: UInt, turn: QuillTurn) {
        main.post { put(at.toInt(), turn) }
    }

    private fun put(at: Int, turn: QuillTurn) {
        if (at < turns.size) turns[at] = turn else if (at == turns.size) turns.add(turn)
        if (at == turns.lastIndex) busy = turn.working != null
    }
}

/** What has to be said yes to before [sent] goes to [name], and what goes on then. */
class Asked(val name: String, val who: List<QuillWho>, val sent: String, val yes: () -> Unit)

/** Quill, over any screen: always the same conversation until another is chosen. */
class QuillState(private val phone: Phone, private val app: FolioPhone, private val scope: CoroutineScope) {
    var open by mutableStateOf(false)
        private set
    /** What it answers with. `null`: nothing was chosen. */
    var now: QuillNow? by mutableStateOf(null)
        internal set
    /** Quill Cloud, where the account has it. */
    var cloud: QuillCloud? by mutableStateOf(null)
        internal set
    /** Who would draw a picture. `null`: nobody. */
    var painter: QuillPainter? by mutableStateOf(null)
        internal set
    /** Quill Cloud can transcribe meetings. */
    var hears: MeetCloud? by mutableStateOf(null)
        internal set
    var asked: Asked? by mutableStateOf(null)
    /** What is written is a picture to make. */
    var drawing by mutableStateOf(false)
    /** This notebook's words may go where [now] is. */
    var allowed by mutableStateOf(false)
        private set
    var talk by mutableStateOf(Talk(false))
        private set
    var draft by mutableStateOf("")
    /** A photograph for the next question (JPEG). */
    var photo: ByteArray? by mutableStateOf(null)
    /** The keyboard comes with the window. */
    var typing by mutableStateOf(false)
    /** It is not for whoever answers now. */
    val blind get() = photo != null && now?.sees == false
    /** The page behind goes with the question. */
    var withPage by mutableStateOf(true)
    /** Asked before the notebook said yes. */
    var waiting: String? by mutableStateOf(null)
    var chats: List<QuillChatRow> by mutableStateOf(emptyList())
        private set
    val gemini = app.gemini

    val page get() = phone.page?.takeIf { withPage }

    /** Another notebook has other conversations. */
    fun leave() {
        talk.chat?.stop()
        talk = Talk(false)
        waiting = null
        draft = ""
        photo = null
        drawing = false
        asked = null
        open = false
        look()
    }

    fun look() {
        val n = phone.notebook ?: return
        suspend fun put() {
            val r = withContext(phone.calls) { runCatching { Triple(app.folio.quillNow() to app.folio.quillCloud(), n.quillAllowed(), n.quillChats()) } }.getOrNull() ?: return
            now = r.first.first
            cloud = r.first.second
            allowed = r.second
            chats = r.third
            val more = withContext(phone.calls) { runCatching { app.folio.quillPainter() to app.folio.meetCloud() }.getOrNull() } ?: return
            painter = more.first
            hears = more.second
            if (more.first == null) drawing = false
        }
        scope.launch {
            put()
            // What is left of the ink, and who may answer: the server knows.
            if (withContext(Dispatchers.IO) { runCatching { app.folio.quillCloudLook() }.getOrDefault(false) }) put()
        }
        scope.launch { gemini.look() }
    }

    /** With something written already, or asked at once. */
    fun show(text: String = "", ask: Boolean = false) {
        open = true
        withPage = true
        look()
        if (ask) ask(text) else if (text.isNotEmpty()) draft = text
    }

    fun hide() { open = false }

    fun fresh(temporary: Boolean) {
        talk.chat?.stop()
        talk = Talk(temporary)
        waiting = null
    }

    fun read(id: String) {
        val n = phone.notebook ?: return
        if (talk.chat?.id() == id) return
        val t = Talk(false)
        phone.call(f = { n.quillOpen(id, false, t).let { it to it.turns() } }, then = { (c, turns) ->
            talk.chat?.stop()
            t.chat = c
            t.turns.addAll(turns)
            talk = t
        })
    }

    fun forget(id: String) {
        val n = phone.notebook ?: return
        if (talk.chat?.id() == id) fresh(false)
        phone.call(f = { n.quillDeleteChat(id); n.quillChats() }, then = { chats = it })
    }

    fun rename(id: String, name: String) {
        val n = phone.notebook ?: return
        phone.call(f = { n.quillRenameChat(id, name); n.quillChats() }, then = { chats = it })
    }

    fun ask(text: String) {
        val n = phone.notebook ?: return
        val said = text.trim()
        val t = talk
        if (said.isEmpty() || t.busy || blind) return
        val shot = photo
        // What was just written in the page is there to be read.
        phone.page?.flush()
        val about = page?.id
        phone.call(failed = { t.busy = false; phone.notice = it.said }, f = {
            if (quillNow() == null || !n.quillAllowed()) return@call false
            val c = t.chat ?: n.quillOpen(null, t.temporary, t).also { t.chat = it }
            c.askWith(said, about, shot)
        }, then = { went ->
            if (went) { draft = ""; photo = null; waiting = null } else if (!t.busy) { draft = said; waiting = said; look() }
        })
    }

    // -- pictures

    /** Its card: nothing is sent yet. */
    fun picture(text: String) {
        val n = phone.notebook ?: return
        val said = text.trim()
        val t = talk
        if (said.isEmpty() || t.busy) return
        phone.call(f = { (t.chat ?: n.quillOpen(null, t.temporary, t).also { t.chat = it }).askPicture(said) }, then = { went -> if (went) { draft = ""; drawing = false } })
    }

    fun draw(key: ULong) {
        val (n, c) = (phone.notebook ?: return) to (talk.chat ?: return)
        phone.call(f = { c.draw(key) }, then = { went ->
            val p = painter
            if (!went && p != null) asked = Asked(p.name, p.who, tr("quillset-cloud-sent-picture")) { phone.call(f = { n.quillAllowDraw() }, then = { draw(key) }) }
        })
    }

    fun drawAgain(key: ULong) {
        val c = talk.chat ?: return
        phone.call(f = { c.drawMore(key) }, then = { it?.let(::draw) })
    }

    fun drawStop(key: ULong) = act { it.drawStop(key) }
    fun drawNo(key: ULong) = act { it.drawNo(key) }

    fun drawPut(key: ULong, page: String) {
        val c = talk.chat ?: return
        phone.page?.flush()
        phone.call(f = { c.drawPut(key, page) }, then = { phone.look(); phone.page?.reload() })
    }

    /** The notebook says yes, and what waited is asked. */
    fun allow(then: () -> Unit = { waiting?.let(::ask) }) {
        val n = phone.notebook ?: return
        phone.call(f = { n.quillAllow() }, then = { allowed = true; then() })
    }

    fun again() {
        val c = talk.chat ?: return
        phone.call(f = { c.again() })
    }

    // Not behind what the core is doing: they are for now.
    private fun act(f: (QuillChat) -> Unit) { talk.chat?.let { scope.launch(Dispatchers.IO) { f(it) } } }

    fun stop() = act { it.stop() }
    fun decide(call: String, a: QuillAnswer) = act { it.decide(call, a) }

    fun undo(change: Long, again: Boolean) {
        val c = talk.chat ?: return
        phone.page?.flush()
        phone.call(f = { c.undo(change, again) }, then = { phone.look(); phone.page?.reload() })
    }

    fun use(provider: String, region: String?, model: String, key: String?, then: (Problem?) -> Unit = {}) =
        phone.call(failed = then, f = { quillUse(provider, region, model, key) }, then = { look(); then(null) })

    fun onlyEu(on: Boolean) = phone.call(f = { setQuillCloudEu(on) }, then = { look() })

    fun drop(provider: String) = phone.call(f = { quillDrop(provider) }, then = { look() })
}
