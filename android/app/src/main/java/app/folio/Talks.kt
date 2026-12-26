package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.Notebook
import app.folio.core.Talk

/** What is said in the open notebook: the comments of the page that is open, and the chat. */
class Talks(private val phone: Phone) {
    var now by mutableStateOf<Talk?>(null)
    /** The chat, not the comments. */
    var chat by mutableStateOf(false)
        private set
    /** What the field of the comments is for; `null`: it is not there. */
    var writing by mutableStateOf<Writing?>(null)
        private set
    var draft by mutableStateOf("")
    /** The field of the chat. */
    var saying by mutableStateOf("")
    /** The last message deleted, and what it was. */
    var gone by mutableStateOf<Pair<String, String>?>(null)
        private set
    /** They are on screen. */
    var seeing = false
        set(on) { field = on; if (on) seen() }

    sealed interface Writing {
        data class New(val block: String, val quote: String) : Writing
        data class Answer(val to: String) : Writing
        data class Again(val id: String) : Writing
    }

    val can get() = now?.can == true
    val news get() = now?.let { it.newChat + it.newHere + it.newElsewhere > 0u } == true

    /** Up to when it was told that somebody said something. */
    private var told = -1L

    fun load() {
        val n = phone.notebook ?: return
        val page = phone.page?.id
        phone.call({}, { n.talk(page) }) {
            if (phone.notebook !== n || phone.page?.id != page) return@call
            now = it
            if (told >= 0 && it.newsMs > told && !seeing) it.news?.let { say -> phone.notice = say }
            told = maxOf(told, it.newsMs)
            if (seeing) seen()
        }
    }

    fun show(chat: Boolean) {
        this.chat = chat
        if (seeing) seen()
    }

    private fun seen() {
        val (n, t) = (phone.notebook ?: return) to (now ?: return)
        val page = if (chat) null else phone.page?.id ?: return
        if ((if (chat) t.newChat else t.newHere) == 0u) return
        phone.call({}, { n.talkSeen(page) }) { load() }
    }

    fun write(w: Writing, text: String = "") {
        chat = false
        writing = w
        draft = text
    }

    fun rest() {
        writing = null
        draft = ""
    }

    private fun act(f: Notebook.() -> Unit) {
        val n = phone.notebook ?: return
        phone.call(null, { n.f() }) { load() }
    }

    fun send() {
        val (w, text) = (writing ?: return) to draft.trim()
        if (text.isEmpty()) return
        val page = phone.page?.id ?: return
        act {
            when (w) {
                is Writing.New -> comment(page, w.block, w.quote, text)
                is Writing.Answer -> answerComment(w.to, text)
                is Writing.Again -> changeSaid(w.id, text)
            }
        }
        rest()
    }

    fun say() {
        val text = saying.trim()
        if (text.isEmpty()) return
        saying = ""
        act { sayInChat(text) }
    }

    fun change(id: String, text: String) = act { changeSaid(id, text) }

    fun settle(id: String, done: Boolean) = act { settleComment(id, done) }

    fun delete(id: String) {
        val n = phone.notebook ?: return
        phone.call(null, { n.deleteSaid(id) }) { was -> gone = was?.let { id to it }; load() }
    }

    fun putBack() {
        val (id, was) = gone ?: return
        gone = null
        act { putBackSaid(id, was) }
    }

    fun forget() { gone = null }

    /** Another notebook, or none. */
    fun leave() {
        rest()
        now = null
        saying = ""
        gone = null
        chat = false
        told = -1L
    }
}
