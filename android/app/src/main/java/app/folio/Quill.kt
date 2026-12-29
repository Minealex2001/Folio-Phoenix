package app.folio

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.MeetCloud
import app.folio.core.Notebook
import app.folio.core.Problem
import app.folio.core.QuillAnswer
import app.folio.core.QuillChat
import app.folio.core.QuillChatRow
import app.folio.core.QuillCloud
import app.folio.core.QuillEars
import app.folio.core.QuillNow
import app.folio.core.QuillPage
import app.folio.core.QuillPainter
import app.folio.core.QuillTurn
import app.folio.core.QuillWho
import app.folio.core.QuillWriter
import app.folio.core.WriterInk
import app.folio.core.WriterLook
import app.folio.core.WriterState
import app.folio.core.WriterWhat
import app.folio.core.tr
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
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

/** The things Quill does, which may each have its model. */
const val CHAT = "chat"
const val EDITOR = "editor"
const val SUMMARY = "meetingSummary"
const val QUESTIONS = "meetingQuestions"
const val MEMORY = "memory"

/** Quill inside a page: what is asked of some blocks, and what it proposes. */
class Pen(val page: PageState, val blocks: List<String>, val from: Int, val to: Int, val blank: Boolean, val whole: Boolean) : WriterInk {
    var now: WriterLook? by mutableStateOf(null)
    /** Asked before the notebook said yes. */
    var waiting: WriterWhat? by mutableStateOf(null)
    var writer: QuillWriter? = null
    /** What answers here, which may not be what the chat uses. */
    var by: QuillNow? by mutableStateOf(null)
    var ideas: List<String> by mutableStateOf(emptyList())
    private val main = Handler(Looper.getMainLooper())

    override fun look(now: WriterLook) { main.post { this.now = now } }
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
    /** The steps come first. */
    var planning by mutableStateOf(false)
    /** The pages that go with this chat. */
    var pages: List<QuillPage> by mutableStateOf(emptyList())
        private set
    /** This notebook's words may go where [now] is. */
    var allowed by mutableStateOf(false)
        private set
    var talk by mutableStateOf(Talk(false))
        private set
    var draft by mutableStateOf("")
    /** A photograph for the next question (JPEG). */
    var photo: ByteArray? by mutableStateOf(null)
    /** What sums up a meeting, and whether this notebook said yes to it. */
    var sums: QuillNow? by mutableStateOf(null)
    var maySum by mutableStateOf(false)
    /** Being asked for something in a page. */
    var pen: Pen? by mutableStateOf(null)
        private set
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

    /** Goes up when it learnt something by itself. */
    var learnt by mutableIntStateOf(0)
        private set
    private var learning: Job? = null

    /** While the app is seen: what is ready is learnt, if a model was chosen for it. [Meanwhile] goes on when it is not. */
    fun learnOn() {
        learning?.cancel()
        learning = scope.launch {
            while (true) {
                delay(60_000)
                val n = phone.notebook ?: continue
                if (phone.meets.going != null) continue
                if (withContext(Dispatchers.IO) { runCatching { n.quillLearn(false) }.getOrDefault(0u) } > 0u) learnt++
            }
        }
    }

    fun learnOff() { learning?.cancel(); learning = null }

    /** Another notebook has other conversations. */
    fun leave() {
        learnOff()
        talk.chat?.stop()
        talk = Talk(false)
        waiting = null
        draft = ""
        photo = null
        drawing = false
        planning = false
        pages = emptyList()
        asked = null
        open = false
        penAway()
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
            withContext(phone.calls) { runCatching { Triple(app.folio.quillNowFor(SUMMARY), n.quillAllowedFor(SUMMARY), app.folio.quillLimitPassed()) }.getOrNull() }?.let {
                sums = it.first; maySum = it.second
                it.third?.let { s -> phone.notice = s }
            }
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

    /** A question about [page], in a conversation of its own. */
    fun about(page: String, text: String) {
        fresh(false)
        open = true
        withPage = false
        look()
        withChat({ it.attach(page); it.pages() }) { pages = it; ask(text) }
    }

    fun hide() { open = false }

    fun fresh(temporary: Boolean) {
        talk.chat?.stop()
        talk = Talk(temporary)
        waiting = null
        pages = emptyList()
    }

    fun read(id: String) {
        val n = phone.notebook ?: return
        if (talk.chat?.id() == id) return
        val t = Talk(false)
        phone.call(f = { n.quillOpen(id, false, t).let { Triple(it, it.turns(), it.pages()) } }, then = { (c, turns, with) ->
            talk.chat?.stop()
            t.chat = c
            t.turns.addAll(turns)
            talk = t
            pages = with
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

    fun ask(text: String, plan: Boolean = planning) {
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
            c.askWith(said, about, shot, plan)
        }, then = { went ->
            if (went) { draft = ""; photo = null; waiting = null } else if (!t.busy) { draft = said; waiting = said; look() }
        })
    }

    // -- in a page

    /** About [blocks] (some letters of the only one, from [from] to [to]), or the whole page when there are none. */
    fun pen(page: PageState, blocks: List<String>, from: Int = 0, to: Int = 0, blank: Boolean = false) {
        val n = phone.notebook ?: return
        page.flush()
        look()
        val p = Pen(page, blocks, from, to, blank, blocks.isEmpty())
        pen = p
        if (blank) phone.call({}, { n.writerIdeas(page.id) }) { p.ideas = it }
    }

    fun write(what: WriterWhat) {
        val n = phone.notebook ?: return
        val p = pen ?: return
        p.waiting = null
        phone.call(f = { n.quillWrite(p.page.id, p.blocks, p.from.toUInt(), p.to.toUInt(), what, p) to quillNowFor(EDITOR) }, then = { (w, by) ->
            p.by = by
            if (w != null && pen !== p) w.stop() else if (w != null) p.writer = w else p.waiting = what
        })
    }

    fun penStop() { pen?.writer?.let { scope.launch(Dispatchers.IO) { it.stop() } } }
    fun penAgain() { pen?.writer?.let { phone.call(f = { it.again() }) } }
    fun penAdjust(change: String) { pen?.writer?.let { phone.call(f = { it.adjust(change) }) } }

    /** It is written, unless the words are others by now. */
    fun penAccept(below: Boolean) {
        val p = pen ?: return
        val w = p.writer ?: return
        p.page.flush()
        phone.call(f = { w.accept(below) }, then = { done ->
            if (done) { pen = null; p.page.reload(); phone.look() } else p.now = p.now?.copy(state = WriterState.FAILED, why = tr("quillui-inline-changed"))
        })
    }

    fun penAway() {
        penStop()
        pen = null
    }

    // -- what goes with it

    private fun <T> withChat(f: (QuillChat) -> T, then: (T) -> Unit) {
        val n = phone.notebook ?: return
        val t = talk
        phone.call(f = { f(t.chat ?: n.quillOpen(null, t.temporary, t).also { t.chat = it }) }, then = then)
    }

    fun attach(page: String) = withChat({ it.attach(page); it.pages() }) { pages = it }
    fun detach(page: String) = withChat({ it.detach(page); it.pages() }) { pages = it }

    // -- plans

    fun planGo(turn: Int) { phone.page?.flush(); withChat({ it.planGo(turn.toUInt()) }) {} }
    fun planSteps(turn: Int, steps: List<String>) = withChat({ it.planSteps(turn.toUInt(), steps) }) {}
    fun planDrop(turn: Int, back: Boolean) = withChat({ it.planDrop(turn.toUInt(), back) }) {}
    fun planChange(turn: Int, what: String) = withChat({ it.planChange(turn.toUInt(), what) }) {}

    /** A flow is a chat of its own. */
    fun launch(prompt: String, plan: Boolean) {
        fresh(false)
        ask(prompt, plan)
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

    /** The notebook says yes to what one thing uses, and what waited is asked. */
    fun allow(task: String = CHAT, then: () -> Unit = { waiting?.let(::ask) }) {
        val n = phone.notebook ?: return
        phone.call(f = { n.quillAllowFor(task) }, then = { if (task == CHAT) allowed = true; look(); then() })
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

    /** One more, with its key. */
    fun connect(provider: String, region: String?, model: String, key: String, then: (Problem?) -> Unit) =
        phone.call(failed = then, f = { quillConnect(provider, "", region, model, key) }, then = { look(); then(null) })

    fun onlyEu(on: Boolean) = phone.call(f = { setQuillCloudEu(on) }, then = { look() })

    fun drop(provider: String) = phone.call(f = { quillDrop(provider) }, then = { look() })
}
