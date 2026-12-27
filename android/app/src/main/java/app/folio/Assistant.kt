package app.folio

import android.Manifest
import android.app.KeyguardManager
import android.app.role.RoleManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.speech.tts.TextToSpeech
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.lifecycleScope
import app.folio.core.MediaKey
import app.folio.core.Moment
import app.folio.core.Notebook
import app.folio.core.Order
import app.folio.core.QuillAnswer
import app.folio.core.QuillMay
import app.folio.core.Reach
import app.folio.core.Told
import app.folio.core.order
import app.folio.core.tr
import app.folio.core.trWith
import app.folio.core.understood
import app.folio.ui.AssistantWindow
import app.folio.ui.FolioTheme
import app.folio.ui.dayText
import app.folio.ui.timeText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.LocalDate
import java.util.Locale

/** A button of what is shown. */
class Deed(val name: String, val act: () -> Unit)

/** One of several, or a way out. */
class Way(val icon: String, val title: String, val sub: String?, val act: () -> Unit)

/** What the window shows under the words that were said. */
sealed interface Seen {
    data object Listening : Seen
    data object Typing : Seen
    data object Thinking : Seen
    /** What Quill says, in `Assistant.talk`. */
    data object Answer : Seen
    /** Something done, or about to be: the last of the [deeds] is the one that is expected. */
    class Card(val icon: String? = null, val title: String = "", val sub: String? = null, val says: String? = null, val undo: Deed? = null, val deeds: List<Deed> = emptyList(), val ways: List<Way> = emptyList(), val glad: Boolean = false) : Seen
}

/** What only a window can do. */
interface Stage {
    val locked: Boolean
    fun start(i: Intent): Boolean
    fun need(permission: String, then: (Boolean) -> Unit)
    fun unlock(then: () -> Unit)
    fun close()
}

/**
 * Quill as the assistant of the phone: it hears, does what it is asked of the phone, writes tasks and events down, and
 * the rest it answers from the notes. It lives while its window does.
 */
class Assistant(val app: FolioPhone, private val scope: CoroutineScope, private val window: Stage) : Heard {
    var seen: Seen by mutableStateOf(Seen.Listening)
        private set
    var words by mutableStateOf("")
    /** How loud, 0 to 1. */
    var level by mutableFloatStateOf(0f)
        private set
    var talk by mutableStateOf(Talk(false))
        private set
    private val hands = Hands(app, window::start)
    private var voice: Voice? = null
    /** It opened the notebook itself: nobody else has it. */
    private var own: Notebook? = null
    private var wrote = false
    val locked get() = window.locked

    // -- hearing

    fun listen() {
        voice?.stop()
        words = ""
        level = 0f
        window.need(Manifest.permission.RECORD_AUDIO) { may ->
            if (!may) return@need type(tr("mobile-assist-no-mic"))
            seen = Seen.Listening
            voice = Voice(app, tongueOf(app), this).also { it.start() }
        }
    }

    /** Why it is written and not said. */
    var why: String? by mutableStateOf(null)
        private set

    fun type(because: String? = null) {
        voice?.stop()
        voice = null
        why = because
        seen = Seen.Typing
    }

    /** Enough: what was heard goes. */
    fun enough() { if (words.isBlank()) voice?.finish() else { voice?.stop(); hear(words) } }

    override fun part(text: String) { if (seen == Seen.Listening) words = text }
    override fun loud(level: Float) { this.level = level }
    override fun said(text: String) {
        if (seen != Seen.Listening) return
        words = text
        if (app.likes.sendAtEnd) hear(text) else type()
    }
    override fun nothing() { if (seen == Seen.Listening) type() }
    override fun failed() { if (seen == Seen.Listening) type(tr("mobile-assist-no-voice")) }

    // -- doing

    fun hear(text: String) {
        val t = text.trim()
        if (t.isEmpty()) return
        voice?.stop()
        voice = null
        words = t
        seen = Seen.Thinking
        val o = order(t)
        // Nothing of the notes, nor of the people, is seen or used on a locked phone.
        val free = when (o) {
            is Order.Torch, is Order.Silent, Order.Vibrate, is Order.Volume, is Order.Media, is Order.Timer, is Order.Alarm -> true
            is Order.Task, is Order.Event -> app.likes.lockedNotes
            else -> false
        }
        if (window.locked && !free) {
            seen = Seen.Card(says = tr("mobile-assist-locked"), deeds = listOf(Deed(tr("mobile-assist-unlock")) { window.unlock { hear(t) } }))
            return
        }
        when (o) {
            is Order.Torch -> torch(o.on)
            is Order.Silent -> silent(o.on)
            Order.Vibrate -> { hands.vibrate(); done("smartphone", tr("mobile-assist-vibrates"), undo = Deed(tr("mobile-assist-off")) { silent(false) }) }
            is Order.Volume -> { hands.volume(o.steps); done(if (o.steps == -100) "volume-x" else "volume-2", tr(if (o.steps > 0) "mobile-assist-louder" else "mobile-assist-softer")) }
            is Order.Media -> { hands.media(o.what); if (o.what == MediaKey.PLAY) done("play", tr("mobile-assist-playing")) else done(if (o.what == MediaKey.PAUSE) "pause" else "music", tr(if (o.what == MediaKey.PAUSE) "mobile-assist-paused" else "mobile-assist-skipped")) }
            is Order.Listen -> out(hands.listen(o.what))
            is Order.Timer -> {
                val n = o.seconds.toInt()
                if (!hands.timer(n)) none() else if (n == 0) window.close()
                else done("clock", "%d:%02d".format(n / 60, n % 60).let { if (n >= 3600) "%d:%02d:%02d".format(n / 3600, n / 60 % 60, n % 60) else it }, tr("mobile-assist-clock"), Deed(tr("mobile-assist-see")) { out(hands.timers()) })
            }
            is Order.Alarm -> if (!hands.alarm(o.hour.toInt(), o.minute.toInt())) none() else done("bell", timeText(o.hour * 60u + o.minute), tr("mobile-assist-clock"), Deed(tr("mobile-assist-see")) { out(hands.alarms()) })
            is Order.Call -> person(o.who) { number -> window.need(Manifest.permission.CALL_PHONE) { out(hands.call(number, it)) } }
            is Order.Write -> person(o.who, false) { number -> out(hands.write(number, o.text, o.whatsapp)) }
            is Order.Open -> open(o.name)
            is Order.Go -> out(hands.go(o.place))
            Order.Wifi -> out(hands.net())
            Order.Bluetooth -> out(hands.bluetooth())
            is Order.Web -> out(hands.web(o.text))
            is Order.Task -> note("tasks", "mobile-assist-task", { it.tellTask(o.line, today(), app.likes.into(it.id()).ifEmpty { null }) }) { understood(o.line, today()).let { u -> Told("", "", u.title, u.day, u.minute, "") } }
            is Order.Event -> note("calendar", "mobile-assist-event", { it.tellEvent(o.line, today(), app.likes.calendar.ifEmpty { null }) }) { understood(o.line, today()).let { u -> Told("", "", u.title, u.day ?: today(), u.minute, "") } }
            Order.Ask -> ask(t)
        }
    }

    private fun today() = LocalDate.now().toString()

    private fun done(icon: String, title: String, sub: String? = null, undo: Deed? = null) { seen = Seen.Card(icon, title, sub, undo = undo, glad = true) }

    /** To another app: this window is over. */
    private fun out(went: Boolean) = if (went) window.close() else none()

    private fun none() { seen = Seen.Card(says = tr("mobile-assist-no-app"), ways = elsewhere()) }

    private fun torch(on: Boolean) {
        if (!hands.torch(on)) seen = Seen.Card(says = tr("mobile-assist-no-torch"))
        else done("zap", tr(if (on) "mobile-assist-torch-on" else "mobile-assist-torch-off"), undo = Deed(tr(if (on) "mobile-assist-off" else "mobile-assist-on")) { torch(!on) })
    }

    private fun silent(on: Boolean) {
        if (hands.silent(on)) done(if (on) "volume-x" else "volume-2", tr(if (on) "mobile-assist-silent" else "mobile-assist-sound"), if (on) tr("mobile-assist-silent-sub") else null, Deed(tr(if (on) "mobile-assist-off" else "mobile-undo")) { silent(!on) })
        else seen = Seen.Card("volume-x", tr("mobile-assist-silent-ask"), tr("mobile-assist-silent-ask-sub"), deeds = listOf(Deed(tr("mobile-assist-to-settings")) { out(window.start(Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS))) }))
    }

    /** Whom it is about: nobody is called without a yes. */
    private fun person(who: String, ask: Boolean = true, act: (String) -> Unit) {
        val number = who.filter { it.isDigit() || it == '+' }
        if (number.length >= 3 && who.none { it.isLetter() }) return sure(Person(who, null, number), ask, act)
        window.need(Manifest.permission.READ_CONTACTS) { may ->
            if (!may) { seen = Seen.Card(says = tr("mobile-assist-no-people")); return@need }
            scope.launch {
                val all = withContext(Dispatchers.IO) { hands.people(who) }
                seen = when (all.size) {
                    0 -> Seen.Card(says = trWith("mobile-assist-nobody", "name", who))
                    1 -> return@launch sure(all[0], ask, act)
                    else -> Seen.Card(says = tr("mobile-assist-which"), ways = all.map { p -> Way(if (ask) "phone" else "send", p.name, listOfNotNull(p.kind, p.number).joinToString(" · ")) { act(p.number) } })
                }
            }
        }
    }

    private fun sure(p: Person, ask: Boolean, act: (String) -> Unit) {
        if (!ask) return act(p.number)
        seen = Seen.Card("phone", p.name, p.kind, deeds = listOf(Deed(tr("mobile-no"), window::close), Deed(tr("mobile-assist-call")) { act(p.number) }))
    }

    private fun open(name: String) {
        scope.launch {
            val i = withContext(Dispatchers.IO) { hands.app(name) }
            if (i != null) return@launch out(window.start(i))
            // Not an app: perhaps a page.
            val n = notebook()
            val page = n?.let { withContext(app.calls) { runCatching { it.search(name) }.getOrNull() } }?.firstOrNull { it.title.contains(name.removePrefix("página de ").removePrefix("página "), true) }
            if (page != null) out(window.start(Intent(app, MainActivity::class.java).setAction(page.page).putExtra(Reminders.NOTEBOOK, n.id()).putExtra(Reminders.PAGE, page.page)))
            else seen = Seen.Card(says = trWith("mobile-assist-not-found", "name", name), ways = elsewhere())
        }
    }

    // -- the notebook

    /** The one that is open in Folio, or the one of last time. `null`: it has a password, or there is none. */
    private suspend fun notebook(): Notebook? {
        app.shown()?.let { return it }
        if (app.watched) return null
        own?.let { return it }
        return withContext(app.calls) { runCatching { app.folio.resume(); app.folio.openLast() }.getOrNull() }.also { own = it }
    }

    private fun shut() { seen = Seen.Card(says = tr("mobile-assist-shut"), deeds = listOf(Deed(tr("mobile-assist-folio")) { out(window.start(Intent(app, MainActivity::class.java))) })) }

    /** A task or an event, with the same leave Quill needs for them. */
    private fun note(rule: String, asks: String, write: (Notebook) -> Told, look: () -> Told) {
        scope.launch {
            val n = notebook() ?: return@launch shut()
            val may = withContext(app.calls) { app.folio.quillRules().firstOrNull { it.id == rule }?.may } ?: QuillMay.ASK
            val icon = if (rule == "tasks") "circle-check" else "calendar"
            fun sub(t: Told) = listOfNotNull(t.day?.let { dayText(it) + (t.minute?.let { m -> ", " + timeText(m) } ?: "") }, t.into.ifEmpty { null }).joinToString(" · ").ifEmpty { null }
            fun go() {
                scope.launch {
                    val t = withContext(app.calls) { runCatching { write(n) }.getOrNull() }
                    if (t == null) { seen = Seen.Card(says = tr("mobile-assist-failed")); return@launch }
                    wrote = true
                    app.said.tryEmit(Said.Changed(setOf(t.page), true))
                    seen = Seen.Card(icon, t.title, sub(t), tr("mobile-assist-done"), glad = true, undo = Deed(tr("mobile-undo")) {
                        scope.launch {
                            withContext(app.calls) { runCatching { if (rule == "tasks") n.deleteBlock(t.page, t.id) else n.deleteEvent(Moment(t.id, "", t.day!!, t.minute ?: 0u), Reach.ALL) } }
                            app.said.tryEmit(Said.Changed(setOf(t.page), true))
                            seen = Seen.Card(says = tr("mobile-assist-undone"))
                        }
                    })
                }
            }
            when (may) {
                QuillMay.ALWAYS -> go()
                QuillMay.NEVER -> seen = Seen.Card(says = tr("mobile-assist-never"), deeds = listOf(Deed(tr("mobile-settings")) { toQuill() }))
                QuillMay.ASK -> {
                    val t = look()
                    fun rule(m: QuillMay) = scope.launch { withContext(app.calls) { runCatching { app.folio.setQuillRule(rule, m) } } }
                    seen = Seen.Card(icon, t.title, sub(t), tr(asks), deeds = listOf(
                        Deed(tr("mobile-assist-may-never")) { rule(QuillMay.NEVER); window.close() },
                        Deed(tr("mobile-assist-may-always")) { rule(QuillMay.ALWAYS); go() },
                        Deed(tr("mobile-assist-may-once"), ::go),
                    ))
                }
            }
        }
    }

    private fun toQuill() = out(window.start(Intent(app, MainActivity::class.java).setAction(MainActivity.QUILL)))

    private fun ask(text: String) {
        if (talk.busy) return
        scope.launch {
            val n = notebook() ?: return@launch shut()
            val (now, may) = withContext(app.calls) { runCatching { app.folio.quillNow() to n.quillAllowed() }.getOrNull() } ?: return@launch shut()
            if (now == null) {
                seen = Seen.Card(says = tr("mobile-assist-nobody-answers"), deeds = listOf(Deed(tr("mobile-assist-choose"), ::toQuill)), ways = elsewhere())
                return@launch
            }
            if (!may) {
                seen = Seen.Card(says = trWith("mobile-quill-consent", "to", now.place), deeds = listOf(Deed(tr("mobile-no"), window::close), Deed(tr("quillset-consent-then-ask")) {
                    scope.launch { withContext(app.calls) { runCatching { n.quillAllow() } }; ask(text) }
                }))
                return@launch
            }
            val t = talk
            t.busy = true
            seen = Seen.Answer
            val went = withContext(app.calls) { runCatching { (t.chat ?: n.quillOpen(null, false, t).also { t.chat = it }).ask(text, null) }.getOrDefault(false) }
            if (!went) { t.busy = false; seen = Seen.Card(says = tr("mobile-assist-failed"), ways = elsewhere()) }
        }
    }

    fun decide(call: String, a: QuillAnswer) { val c = talk.chat ?: return; wrote = true; scope.launch(Dispatchers.IO) { c.decide(call, a) } }

    /** Where else it can be asked. */
    fun elsewhere(): List<Way> = listOfNotNull(
        Way("search", tr("mobile-assist-google"), null) { out(hands.web(words)) },
        hands.gemini(words)?.let { i -> Way("sparkles", tr("mobile-assist-gemini"), null) { out(window.start(i)) } },
    )

    fun page(id: String) {
        val n = app.shown() ?: own ?: return
        out(window.start(Intent(app, MainActivity::class.java).setAction(id).putExtra(Reminders.NOTEBOOK, n.id()).putExtra(Reminders.PAGE, id)))
    }

    /** The same conversation, in Folio. */
    fun inFolio() = out(window.start(Intent(app, MainActivity::class.java).setAction(MainActivity.CHAT).putExtra(MainActivity.WHICH, talk.chat?.id())))

    fun close() = window.close()

    // -- aloud

    private var mouth: TextToSpeech? = null

    fun say(text: String) {
        val plain = text.replace(Regex("\\[\\d{1,2}]"), "").replace(Regex("[*_`#>]"), "").take(TextToSpeech.getMaxSpeechInputLength())
        val m = mouth
        if (m != null) { m.speak(plain, TextToSpeech.QUEUE_FLUSH, null, "answer"); return }
        mouth = TextToSpeech(app) { ok -> if (ok == TextToSpeech.SUCCESS) mouth?.run { language = Locale.forLanguageTag(tongueOf(app)); speak(plain, TextToSpeech.QUEUE_FLUSH, null, "answer") } }
    }

    fun hush() { mouth?.stop() }

    /** The window is gone. */
    fun end() {
        voice?.stop()
        mouth?.shutdown()
        talk.chat?.stop()
        val mine = own != null
        own = null
        CoroutineScope(app.calls).launch {
            if (mine && !app.watched) app.folio.closeNotebook()
            app.helping = false
            // What was written goes to the cloud, the widget and the notices.
            if (mine && wrote && !app.watched) Meanwhile.now(app)
        }
    }

    companion object {
        /** Whether Folio is what the button opens. `null`: this Android does not say. */
        fun chosen(c: Context): Boolean? {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return null
            val r = c.getSystemService(RoleManager::class.java) ?: return null
            return if (r.isRoleAvailable(RoleManager.ROLE_ASSISTANT)) r.isRoleHeld(RoleManager.ROLE_ASSISTANT) else null
        }

        /** Android lets nobody choose itself: only its settings do. */
        fun choose(c: Context) = listOf(Settings.ACTION_VOICE_INPUT_SETTINGS, Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS, Settings.ACTION_SETTINGS).any { a ->
            runCatching { c.startActivity(Intent(a).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess
        }

        fun tongueOf(app: FolioPhone): String {
            val here = Locale.getDefault()
            val l = app.likes.language
            return if (l.isEmpty() || l == here.language) here.toLanguageTag() else if (l == "es") "es-ES" else "en-US"
        }
    }
}

/**
 * The window over whatever is on the screen. Android opens it for `ACTION_ASSIST`, which is enough to be the assistant of
 * the phone (https://source.android.com/docs/core/permissions/android-roles): a `VoiceInteractionService` would also
 * have to bring the voice recognition of all the other apps.
 */
class AssistActivity : ComponentActivity(), Stage {
    private lateinit var a: Assistant
    private var asked: ((Boolean) -> Unit)? = null
    private val ask = registerForActivityResult(ActivityResultContracts.RequestPermission()) { ok -> asked?.also { asked = null }?.invoke(ok) }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val app = application as FolioPhone
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) setShowWhenLocked(true)
        app.helping = true
        a = Assistant(app, lifecycleScope, this)
        // The core first: it is what speaks the person's language.
        lifecycleScope.launch {
            withContext(app.calls) { app.folio; app.speak() }
            setContent { FolioTheme(app.likes) { AssistantWindow(a) } }
            a.listen()
        }
    }

    /** The button again: it listens again. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (::a.isInitialized) a.listen()
    }

    override fun onStop() {
        super.onStop()
        // Something else is in front, and it is not asking for a leave.
        if (asked == null && !isChangingConfigurations) finish()
    }

    override fun onDestroy() {
        super.onDestroy()
        a.end()
    }

    override val locked get() = getSystemService(KeyguardManager::class.java).isDeviceLocked

    override fun start(i: Intent) = runCatching { startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess

    override fun need(permission: String, then: (Boolean) -> Unit) {
        if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) return then(true)
        // It cannot be asked for over the lock.
        if (locked) return then(false)
        asked = then
        ask.launch(permission)
    }

    override fun unlock(then: () -> Unit) {
        getSystemService(KeyguardManager::class.java).requestDismissKeyguard(this, object : KeyguardManager.KeyguardDismissCallback() {
            override fun onDismissSucceeded() = then()
        })
    }

    override fun close() = finish()
}
