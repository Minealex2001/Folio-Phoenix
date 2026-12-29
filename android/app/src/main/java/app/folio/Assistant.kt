package app.folio

import android.Manifest
import android.app.KeyguardManager
import android.app.role.RoleManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import android.view.HapticFeedbackConstants
import androidx.lifecycle.lifecycleScope
import app.folio.core.MediaKey
import app.folio.core.Moment
import app.folio.core.Notebook
import app.folio.core.Order
import app.folio.core.QuillAnswer
import app.folio.core.QuillCard
import app.folio.core.QuillMay
import app.folio.core.Reach
import app.folio.core.Told
import app.folio.core.Reply
import app.folio.core.QuillEngine
import app.folio.core.QuillReach
import app.folio.core.QuillShut
import app.folio.core.QuillTurn
import app.folio.core.QuillWeb
import app.folio.core.Via
import app.folio.core.afterPhrase
import app.folio.core.cityNear
import app.folio.core.orders
import app.folio.core.reply
import app.folio.core.tr
import app.folio.core.trWith
import app.folio.core.understood
import app.folio.core.weatherChoice
import app.folio.core.weatherCities
import app.folio.ui.AssistantWindow
import app.folio.ui.FolioTheme
import app.folio.ui.Pose
import app.folio.ui.Prop
import app.folio.ui.dayText
import app.folio.ui.spoken
import app.folio.ui.timeText
import app.folio.ui.trOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.time.LocalDate
import java.util.Locale
import kotlin.coroutines.resume

/** A button of what is shown. */
class Deed(val name: String, val act: () -> Unit)

/** One of several, or a way out. */
class Way(val icon: String, val title: String, val sub: String? = null, val on: Boolean = false, val act: () -> Unit)

/** Takes back what was done, or goes to see it. [then]: what is seen after it. */
class Undo(val name: String, val then: Seen.Done? = null, val act: () -> Unit)

/** A message before it goes. */
class Letter(val who: String, val number: String?, val via: Via, val text: String, val fresh: Boolean = false)

/** What the window shows: a bar, always, and over it what there is to read or to choose. */
sealed interface Seen {
    data object Idle : Seen
    data object Listening : Seen
    data object Typing : Seen
    /** [step]: what it is at. */
    class Thinking(val step: String? = null, val prop: Prop? = null) : Seen
    /** What Quill says, in `Assistant.talk`. */
    data object Answer : Seen
    class Done(val icon: String, val title: String, val sub: String? = null, val prop: Prop? = null, val undo: Undo? = null) : Seen
    class Several(val rows: List<Done>) : Seen
    /** Somebody is to be called. */
    class Sure(val who: String, val kind: String?, val yes: () -> Unit) : Seen
    /** A question: said or touched. The last of the [deeds] is the one that is expected. */
    class Asks(val says: String?, val you: String? = null, val item: Done? = null, val ways: List<Way> = emptyList(), val deeds: List<Deed> = emptyList(), val hint: String? = null, val prop: Prop? = null, val mic: Boolean = false) : Seen
    class Draft(val it: Letter, val again: Boolean = false) : Seen
    /** Another city: what is written looks for it. */
    class Towns(val pick: (String) -> Unit) : Seen
    class Locked(val open: () -> Unit) : Seen
    class Failed(val why: String, val ways: List<Way> = emptyList(), val deed: Deed? = null) : Seen
}

/** What only a window can do. */
interface Stage {
    val locked: Boolean
    fun start(i: Intent): Boolean
    fun need(permission: String, then: (Boolean) -> Unit)
    fun unlock(then: () -> Unit)
    fun close()
    /** It is felt in the hand. */
    fun buzz(what: Chime) {}
}

/**
 * Quill as the assistant of the phone: it hears, does what it is asked of the phone, writes tasks and events down, and
 * the rest it answers from the notes. It lives while its window does.
 */
class Assistant(val app: FolioPhone, private val scope: CoroutineScope, private val window: Stage) : Heard {
    var seen: Seen by mutableStateOf(Seen.Idle)
        private set
    /** What stays over the bar while the conversation goes on. */
    var kept: Seen? by mutableStateOf(null)
        private set
    var words by mutableStateOf("")
    /** How loud, 0 to 1. */
    var level by mutableFloatStateOf(0f)
        private set
    var talk by mutableStateOf(Talk(false))
        private set
    private val likes = app.likes
    private val hands = Hands(app, window::start)
    private val sounds = Chimes(app, likes)
    val mouth = Mouth(app, likes, tongueOf(app))
    private val focus = Mouth.Focus(app)
    private var voice: Voice? = null
    /** It opened the notebook itself: nobody else has it. */
    private var own: Notebook? = null
    private var wrote = false
    val locked get() = window.locked
    /** It was asked aloud: it is answered aloud. */
    var spoke = false
        private set
    /** What takes the next words before they are a new order. `false`: they are not for it. */
    private var waits: ((String) -> Boolean)? = null
    /** What is left of an order of several. */
    private var rest: List<() -> Unit> = emptyList()
    private var later: Job? = null

    private fun play(what: Chime) { sounds.play(what); if (likes.buzzes) window.buzz(what) }

    private fun aloud() = !asleep && (likes.aloud == "always" || (likes.aloud == "spoken" && spoke))

    /** [say]: the same, aloud. [listens]: and then it waits for an answer, if this is spoken. */
    private fun show(s: Seen, say: String? = null, listens: Boolean = false, waits: ((String) -> Boolean)? = null) {
        later?.cancel()
        mouth.hush()
        seen = s
        kept = null
        this.waits = waits
        if (!window.locked) bare = true
        when (s) { is Seen.Done, is Seen.Several -> play(Chime.Done); is Seen.Failed -> play(Chime.Fail); else -> {} }
        fun after() { if (listens && spoke && seen === s) listen(true) }
        if (say != null && aloud()) mouth.say(say, ::after) else if (listens && spoke) soon(900, ::after)
        if ((s is Seen.Done || s is Seen.Failed) && rest.isNotEmpty()) soon(if (s is Seen.Done) 1500 else 1800, ::next)
    }

    private fun soon(ms: Long, f: () -> Unit) { later?.cancel(); later = scope.launch { delay(ms); f() } }

    // -- being there

    private var here = SystemClock.elapsedRealtime()
    private var nudged = 0L
    /** How many times a touch outside did not close it: it is answered with a movement. */
    var nudges by mutableIntStateOf(0)
        private set

    /** It is on the screen from now on. */
    fun arrived() { here = SystemClock.elapsedRealtime() }

    /** There is something going on, or to read. */
    private val going get() = body != null || when (seen) { Seen.Idle -> false; Seen.Listening, Seen.Typing -> words.isNotBlank(); else -> true }

    /** A touch outside. With something there, only the second closes it; and none does while it is still coming. */
    fun outside() {
        val now = SystemClock.elapsedRealtime()
        if (now - here < COMING) return
        if (!going || (nudges > 0 && now - nudged < TWICE)) return close()
        nudged = now
        nudges++
        if (likes.buzzes) window.buzz(Chime.Listen)
    }

    /** How long the screen is kept on for what is seen now, at most. From then on, it goes off when the phone says. */
    fun lit(): Long = when (val s = seen) {
        Seen.Idle -> if (kept != null) reading() else 0
        Seen.Listening -> 60_000
        is Seen.Thinking -> 180_000
        Seen.Answer -> if (talk.busy && turn?.card == null) 300_000 else if (mouth.on) 240_000 else if (turn?.card != null) WAITING else reading()
        is Seen.Done, is Seen.Several, is Seen.Locked -> 20_000
        is Seen.Failed -> if (tall(s)) WAITING else 20_000
        else -> WAITING
    }

    private fun reading() = (15_000 + (turn?.text?.length ?: 0) * 70L).coerceIn(30_000, WAITING)

    private var asleep = false
    private var since = 0L
    /** Something of it was seen with the phone unlocked: it is not for whoever finds it locked. */
    private var bare = false
    /** What was there, while the phone is locked. */
    private var aside: Pair<Seen, Seen?>? = null
    private var veil: Seen? = null

    /** The screen went off: it hears and says no more, and what there was waits. `false`: there was nothing. */
    fun sleep(): Boolean {
        if (asleep) return true
        asleep = true
        since = SystemClock.elapsedRealtime()
        mouth.hush()
        if (seen == Seen.Listening) quiet() else deaf()
        return going
    }

    /** It is seen again. */
    fun wake() {
        if (asleep && SystemClock.elapsedRealtime() - since > LONG) return close()
        val slept = asleep
        asleep = false
        if (window.locked) {
            if (!slept || !bare || aside != null) return
            aside = seen to kept
            kept = null
            seen = Seen.Locked { window.unlock(::wake) }.also { veil = it }
        } else aside?.let { (s, k) ->
            aside = null
            if (seen === veil) { seen = s; kept = k }
            veil = null
        }
    }

    // -- hearing

    /** «Oye Quill» opened it, and nothing else has been said yet: since when. */
    private var called = 0L

    /** «Oye Quill» opened it, it was never said that it may send what it hears, and nobody has touched it since. */
    private var unsure = false
    /** Closes it if nobody answers. */
    private var doubt: Job? = null
    /** It was answered with something else. */
    private var other = false

    /** Somebody is there: the button, the microphone or the keyboard. */
    fun touched(writes: Boolean = false) {
        unsure = false
        if (writes) doubt?.cancel() else if (doubt?.isActive == true) expects()
    }

    /** A yes: it is kept, and not asked again. */
    private fun meant() { if (unsure) likes.oyeSends(true); unsure = false; other = false; doubt?.cancel() }

    /** An answer is waited for, not counting what is being said on either side. */
    private fun expects() {
        doubt?.cancel()
        doubt = scope.launch {
            var left = ANSWER
            for (i in 0 until 30_000 / 250) {
                if (left <= 0) break
                delay(250)
                val saying = words.isNotBlank() && (seen == Seen.Listening || seen == Seen.Typing)
                if (!mouth.on && !saying) left -= 250
            }
            forget()
        }
    }

    /** It goes as it came, and what was heard is nowhere. */
    private fun forget() {
        val d = doubt
        doubt = null
        later?.cancel()
        deaf()
        mouth.hush()
        waits = null
        rest = emptyList()
        words = ""
        close()
        d?.cancel()
    }

    /** What was heard is seen before it goes to [who], and only a yes sends it. */
    private fun sends(text: String, who: String, then: () -> Unit) {
        val says = trWith("assist-oye-send", "who", who)
        val yes = { meant(); words = text; then() }
        show(Seen.Asks(says, text, deeds = listOf(Deed(tr("assist-not-now"), ::forget), Deed(tr("assist-oye-send-yes"), yes)), hint = tr("assist-say-or-tap"), mic = true), says, true) { t ->
            when (reply(t)) {
                Reply.Yes -> { yes(); true }
                Reply.No -> { forget(); true }
                // Something else is asked once; twice, it is a conversation of others.
                else -> if (other) { forget(); true } else { other = true; false }
            }
        }
        expects()
    }

    /** It was opened by the phrase: [first] is what was being said. */
    fun called(first: Sound) {
        unsure = !likes.oyeSends
        other = false
        called = SystemClock.elapsedRealtime()
        if (likes.ownMic && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) return listen(first = first)
        // This phone's recogniser takes no sound but its own: what is said is heard from now on.
        first.end()
        scope.launch { app.oye.settle(); play(Chime.Listen); listen(silent = true) }
    }

    /** [on]: what there is stays, and what is said goes with it. */
    fun listen(on: Boolean = false, first: Sound? = null, silent: Boolean = false) {
        if (asleep) return
        if (first == null && !silent) called = 0L
        later?.cancel()
        voice?.stop()
        mouth.hush()
        words = ""
        level = 0f
        if (!on) waits = null
        val stays = if (on) kept ?: seen.takeIf { tall(it) } else null
        window.need(Manifest.permission.RECORD_AUDIO) { may ->
            if (!may) { first?.end(); return@need type(tr("mobile-assist-no-mic")) }
            kept = stays
            seen = Seen.Listening
            if (!silent) play(Chime.Listen)
            focus.take(true)
            val f = called != 0L
            // What it opened with is only known to begin by the phrase the first time.
            voice = Voice(app, tongueOf(app), this, likes.ownMic, { likes.ownMic(false) }, first, if (f) PATIENCE else 8000) { if (f) afterPhrase(it) else it }.also { it.start() }
        }
    }

    private fun deaf() { voice?.stop(); voice = null; focus.drop(); level = 0f }

    /** Why it is written and not said. */
    var why: String? by mutableStateOf(null)
        private set

    fun type(because: String? = null) {
        called = 0L
        later?.cancel()
        deaf()
        mouth.hush()
        why = because
        kept = if (waits != null) kept ?: seen.takeIf { tall(it) } else null
        seen = Seen.Typing
    }

    /** Enough: what was heard goes. */
    fun enough() { if (words.isBlank()) voice?.finish() else hear(words, true) }

    override fun part(text: String) { if (seen == Seen.Listening) words = text }
    override fun loud(level: Float) { this.level = level }
    override fun said(text: String) {
        if (seen != Seen.Listening) return
        words = text
        if (likes.sendAtEnd) hear(text, true) else type()
    }
    override fun nothing() {
        if (seen != Seen.Listening) return
        if (doubt?.isActive == true) return listen(true, silent = true)
        if (called == 0L) return quiet()
        // The phrase alone, and the order comes now; or it was not said, and it goes as it came.
        if (SystemClock.elapsedRealtime() - called < PATIENCE) listen(silent = true) else close()
    }
    override fun failed() { if (seen == Seen.Listening) type(tr("mobile-assist-no-voice")) }

    /** Nobody speaks: what there was goes on being there. */
    private fun quiet() {
        deaf()
        val k = kept
        if (k != null && k != Seen.Answer) { seen = k; kept = null } else seen = Seen.Idle
    }

    fun tall(s: Seen?): Boolean = when (s) {
        is Seen.Several, is Seen.Asks, is Seen.Draft, is Seen.Towns -> true
        is Seen.Failed -> s.ways.isNotEmpty() || s.deed != null
        Seen.Answer -> turn.let { it != null && (it.text.isNotEmpty() || it.card != null || it.trouble != null || it.changes.isNotEmpty()) }
        else -> false
    }

    /** What is over the bar. */
    val body: Seen? get() = seen.takeIf { tall(it) } ?: kept.takeIf { seen == Seen.Idle || seen == Seen.Listening || seen == Seen.Typing }

    // -- doing

    fun hear(text: String, spoken: Boolean = false) {
        val t = text.trim()
        if (t.isEmpty()) return
        later?.cancel()
        doubt?.cancel()
        deaf()
        called = 0L
        spoke = spoken
        words = t
        val w = waits
        if (w != null) { if (w(t)) return; waits = null }
        kept = null
        rest = emptyList()
        seen = Seen.Thinking()
        go(orders(t), t)
    }

    /** Nothing of the notes, nor of the people, is seen or used on a locked phone. */
    private fun free(o: Order) = !window.locked || when (o) {
        is Order.Torch, is Order.Silent, Order.Vibrate, is Order.Volume, is Order.Media, is Order.Timer, is Order.Alarm -> true
        is Order.Task, is Order.Event -> likes.lockedNotes
        else -> false
    }

    private fun go(all: List<Order>, t: String) {
        val now = all.filter { free(it) && it.quick() }
        val done = now.map { at(it) }
        val rows = done.filterIsInstance<Seen.Done>()
        // What leaves the window goes last: it is the end of it.
        val slow = all.filterNot { it in now }.sortedBy { it is Order.Open || it is Order.Go || it is Order.Listen || it is Order.Web || it is Order.Call || it is Order.Write }
        rest = done.filterNot { it is Seen.Done }.map { s -> { show(s) } } + slow.map { o -> { if (free(o)) slow(o, t) else show(Seen.Locked { window.unlock { if (o == Order.Ask) hear(t, spoke) else go(listOf(o), t) } }) } }
        when {
            rows.isEmpty() -> next()
            rows.size == 1 -> show(rows[0], rows[0].say())
            else -> { show(Seen.Several(rows), rows.joinToString(". ") { it.say() }); if (rest.isNotEmpty()) soon(1800, ::next) }
        }
    }

    private fun next() { val f = rest.firstOrNull() ?: return; rest = rest.drop(1); f() }

    private fun Seen.Done.say() = listOfNotNull(title, sub).joinToString(". ")

    /** Done at once, with nothing to ask. */
    private fun Order.quick() = this is Order.Torch || this is Order.Silent || this == Order.Vibrate || this is Order.Volume || this is Order.Media || this is Order.Alarm || (this is Order.Timer && seconds > 0u)

    private fun at(o: Order): Seen = when (o) {
        is Order.Torch -> if (hands.torch(o.on)) torch(o.on) else Seen.Failed(tr("mobile-assist-no-torch"))
        is Order.Silent -> if (hands.silent(o.on)) silent(o.on)
            else Seen.Asks(tr("mobile-assist-silent-ask"), item = Seen.Done("volume-x", tr("mobile-assist-silent-ask-sub")), deeds = listOf(Deed(tr("mobile-assist-to-settings")) { out(window.start(Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS))) }), prop = Prop.Mute)
        Order.Vibrate -> { hands.vibrate(); Seen.Done("smartphone", tr("mobile-assist-vibrates"), undo = Undo(tr("mobile-undo"), silent(false, false)) { hands.silent(false) }) }
        is Order.Volume -> { hands.volume(o.steps); if (o.steps == -100) Seen.Done("volume-x", tr("mobile-assist-softer"), prop = Prop.Mute) else Seen.Done("volume-2", tr(if (o.steps > 0) "mobile-assist-louder" else "mobile-assist-softer"), prop = Prop.Speaker) }
        is Order.Media -> {
            hands.media(o.what)
            val on = Seen.Done("play", tr("mobile-assist-playing"), prop = Prop.Music)
            when (o.what) {
                MediaKey.PLAY -> Seen.Done("music", tr("mobile-assist-playing"), prop = Prop.Music, undo = Undo(tr("assist-stop"), Seen.Done("pause", tr("mobile-assist-paused"))) { hands.media(MediaKey.PAUSE) })
                MediaKey.PAUSE -> Seen.Done("pause", tr("mobile-assist-paused"), undo = Undo(tr("mobile-undo"), on) { hands.media(MediaKey.PLAY) })
                else -> Seen.Done("music", tr("mobile-assist-skipped"), prop = Prop.Music)
            }
        }
        is Order.Timer -> {
            val n = o.seconds.toInt()
            if (!hands.timer(n)) none() else Seen.Done("timer", if (n >= 3600) "%d:%02d:%02d".format(n / 3600, n / 60 % 60, n % 60) else "%d:%02d".format(n / 60, n % 60), tr("assist-a-timer"), Prop.Timer, Undo(tr("mobile-assist-see")) { hands.timers() })
        }
        is Order.Alarm -> if (!hands.alarm(o.hour.toInt(), o.minute.toInt())) none() else Seen.Done("bell", timeText(o.hour * 60u + o.minute), tr("assist-an-alarm"), Prop.Alarm, Undo(tr("mobile-assist-see")) { hands.alarms() })
        else -> none()
    }

    private fun torch(on: Boolean, back: Boolean = true): Seen.Done =
        Seen.Done("zap", tr(if (on) "mobile-assist-torch-on" else "mobile-assist-torch-off"), prop = if (on) Prop.Torch else null, undo = if (!back) null else Undo(tr(if (on) "assist-torch-off" else "mobile-assist-on"), torch(!on, false)) { hands.torch(!on) })

    private fun silent(on: Boolean, back: Boolean = true): Seen.Done =
        Seen.Done(if (on) "volume-x" else "volume-2", tr(if (on) "mobile-assist-silent" else "mobile-assist-sound"), if (on) tr("mobile-assist-silent-sub") else null, if (on) Prop.Mute else Prop.Speaker, if (!back) null else Undo(tr("mobile-undo"), silent(!on, false)) { hands.silent(!on) })

    /** The button of what was done. */
    fun undo(d: Seen.Done) { val u = d.undo ?: return; later?.cancel(); u.act(); u.then?.let { show(it) } }

    private fun slow(o: Order, t: String) {
        when (o) {
            is Order.Listen -> leave(Seen.Done("music", o.what, prop = Prop.Music)) { hands.listen(o.what) }
            is Order.Timer -> out(hands.timer(0))
            is Order.Call -> person(o.who) { p -> if (p != null) sure(p) else nobody(o.who) }
            is Order.Write -> write(o)
            is Order.Open -> open(o.name)
            is Order.Go -> leave(Seen.Done("map-pin", o.place, prop = Prop.Pin)) { hands.go(o.place) }
            Order.Wifi -> out(hands.net())
            Order.Bluetooth -> out(hands.bluetooth())
            is Order.Web -> {
                val f = { leave(Seen.Done("search", o.text, prop = Prop.Window)) { hands.web(o.text) } }
                if (unsure) sends(o.text, "Google", f) else f()
            }
            is Order.Task -> note("tasks", "mobile-assist-task", { it.tellTask(o.line, today(), likes.into(it.id()).ifEmpty { null }) }) { understood(o.line, today()).let { u -> Told("", "", u.title, u.day, u.minute, "") } }
            is Order.Event -> note("calendar", "mobile-assist-event", { it.tellEvent(o.line, today(), likes.calendar.ifEmpty { null }) }) { understood(o.line, today()).let { u -> Told("", "", u.title, u.day ?: today(), u.minute, "") } }
            // What was not understood of the sentence is asked on its own, after what was done.
            is Order.Rest -> { words = o.text; ask(o.text) }
            else -> ask(t)
        }
    }

    private fun today() = LocalDate.now().toString()

    /** To another app: this window is over. */
    private fun out(went: Boolean) { if (went) window.close() else show(none()) }

    /** The same, once it has been seen what goes. */
    private fun leave(d: Seen.Done, f: () -> Boolean) = parting(d) { out(f()) }

    private fun parting(d: Seen.Done, f: () -> Unit) {
        rest = emptyList()
        show(d)
        val still = Settings.Global.getFloat(app.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
        soon(if (still) 250 else 750, f)
    }

    private fun none() = Seen.Failed(tr("mobile-assist-no-app"), elsewhere())

    // -- people

    /** Whom it is about. `null`: nobody has that name, or, [without] leave to look, it is not known. */
    private fun person(who: String, without: Boolean = false, act: (Person?) -> Unit) {
        val number = who.filter { it.isDigit() || it == '+' }
        if (number.length >= 3 && who.none { it.isLetter() }) return act(Person(who, null, number))
        window.need(Manifest.permission.READ_CONTACTS) { may ->
            if (!may) return@need if (without) act(null) else show(Seen.Failed(tr("mobile-assist-no-people")))
            scope.launch {
                val all = withContext(Dispatchers.IO) { hands.people(who) }
                if (all.size < 2) return@launch act(all.firstOrNull())
                val says = tr("mobile-assist-which")
                val ways = all.map { p -> Way("phone", p.name, listOfNotNull(p.kind, p.number).joinToString(" · ")) { act(p) } }
                show(Seen.Asks(says, words, ways = ways, hint = tr("assist-say-or-tap"), prop = Prop.Phone, mic = true), says, true, among(ways))
            }
        }
    }

    /** One of the rows, by what it says. */
    private fun among(ways: List<Way>) = { t: String ->
        val said = plain(t).trim('.', ' ')
        val one = ways.filter { w -> val n = plain(w.title); n == said || n in said || (said.length > 2 && said in n) || w.sub?.let { s -> plain(s.substringBefore(" ·")).let { it.length > 2 && it in said } } == true }.singleOrNull()
        when { one != null -> { one.act(); true }; reply(t) == Reply.No -> { rest(); true }; else -> false }
    }

    /** Nothing more is wanted of this. */
    fun rest() { rest = emptyList(); show(Seen.Idle) }

    private fun nobody(who: String) = show(Seen.Failed(trWith("mobile-assist-nobody", "name", who)))

    /** Nobody is called without a yes. */
    private fun sure(p: Person) {
        val go = { parting(Seen.Done("phone", p.name, tr("assist-calling"), Prop.Phone)) { window.need(Manifest.permission.CALL_PHONE) { out(hands.call(p.number, it)) } } }
        show(Seen.Sure(p.name, p.kind, go), trWith("assist-call-sure", "name", p.name), true) { t -> when (reply(t)) { Reply.Yes -> { go(); true }; Reply.No -> { rest(); true }; else -> false } }
    }

    // -- messages

    private fun write(o: Order.Write) {
        scope.launch {
            val r = withContext(app.calls) { runCatching { app.folio.quillReachOf(o.who) }.getOrNull() }
            // By what is said now, if it is said: that does not change what is remembered.
            val via = o.via ?: r?.via?.takeIf { it in hands.ways() }
            fun on(who: String, number: String?) = if (via != null) text(who, number, via, o.text, false) else by(who, number, o.who, o.text)
            if (r?.number != null) return@launch on(r.name, r.number)
            person(o.who, true) { p ->
                // It was kept without a number, and now there is one.
                if (p != null && r != null) reach(QuillReach(r.name, p.number, r.via))
                on(p?.name ?: r?.name ?: o.who, p?.number)
            }
        }
    }

    private fun reach(r: QuillReach) { scope.launch { withContext(app.calls) { runCatching { app.folio.setQuillReach(r) } } } }

    /** By what: it is asked once, and kept by the name that was said. */
    private fun by(who: String, number: String?, keep: String, text: String) {
        val says = if (number != null) trWith("assist-by-what", "name", who) else trWith("assist-by-what-nobody", "name", who)
        fun pick(v: Via) {
            reach(QuillReach(keep, number, v))
            text(who, number, v, text, true)
        }
        // Without a number, only what asks for one itself.
        val ways = hands.ways().filter { number != null || it == Via.WHATS_APP || it == Via.SHARE }.map { v -> Way(iconOf(v), nameOf(v), tr(when (v) { Via.SMS -> "assist-via-sends"; Via.SHARE -> "assist-via-other-sub"; else -> "assist-via-left" })) { pick(v) } }
        show(Seen.Asks(says, words, ways = ways, hint = tr("assist-say-or-tap"), prop = Prop.Plane), says, true) { t -> (reply(t) as? Reply.By)?.let { pick(it.via); true } ?: among(ways)(t) }
    }

    private fun text(who: String, number: String?, via: Via, text: String, fresh: Boolean) {
        if (text.isNotBlank()) return draft(Letter(who, number, via, text, fresh))
        val says = trWith("assist-what-say", "name", who)
        show(Seen.Asks(says, words, hint = tr("assist-dictate"), prop = Prop.Plane, mic = true), says, true) { t -> if (reply(t) == Reply.No) rest() else draft(Letter(who, number, via, t, fresh)); true }
    }

    /** Before it goes: it is seen, changed by speaking, and sent with a yes or by its button, as the person chose. */
    private fun draft(of: Letter, again: Boolean = false, changing: Boolean = false) {
        val l = Letter(of.who, of.number, of.via, of.text.trim().replaceFirstChar { it.titlecase() }, of.fresh)
        val says = tr(if (l.via == Via.SMS) "assist-send-ask" else "assist-open-ask")
        show(Seen.Draft(l, again), if (likes.bySaying) (if (again) tr("assist-yes-or-no") else l.text.trimEnd('.') + ". " + says) else null, likes.bySaying && !again) { t -> changed(l, t, changing) }
    }

    private fun changed(l: Letter, t: String, changing: Boolean): Boolean {
        when (val r = reply(t)) {
            Reply.Yes -> if (likes.bySaying) send(l) else draft(l)
            Reply.No -> rest()
            is Reply.Text -> draft(Letter(l.who, l.number, l.via, r.text))
            is Reply.By -> if (r.via in hands.ways()) draft(Letter(l.who, l.number, r.via, l.text)) else draft(l)
            // Never sent for a doubt.
            Reply.Other -> if (changing) draft(Letter(l.who, l.number, l.via, t)) else if (orders(t) != listOf(Order.Ask)) return false else draft(l, true)
        }
        return true
    }

    /** What is said or written next is the message. */
    fun change(l: Letter) {
        waits = { t -> changed(l, t, true) }
        if (spoke) listen(true) else { words = l.text; type() }
    }

    fun send(l: Letter) {
        if (l.via != Via.SMS || l.number == null) return leave(Seen.Done("send", nameOf(l.via), l.who, Prop.Plane)) { hands.write(l.number, l.text, l.via) }
        window.need(Manifest.permission.SEND_SMS) { may ->
            if (!may) return@need out(hands.write(l.number, l.text, l.via))
            show(Seen.Thinking(tr("assist-sending"), Prop.Plane))
            hands.send(l.number, l.text) { ok ->
                if (ok) show(Seen.Done("send", tr("assist-sent"), trWith("assist-sent-to", "name", l.who), Prop.Plane), tr("assist-sent"))
                else show(Seen.Failed(tr("assist-not-sent"), deed = Deed(tr("assist-open-messages")) { out(hands.write(l.number, l.text, l.via)) }))
            }
        }
    }

    private fun open(name: String) {
        scope.launch {
            val i = withContext(Dispatchers.IO) { hands.app(name) }
            if (i != null) return@launch leave(if (hands.camera(i)) Seen.Done("camera", tr("assist-camera"), prop = Prop.Camera) else Seen.Done("external-link", name.replaceFirstChar(Char::uppercase), prop = Prop.Window)) { window.start(i) }
            // Not an app: perhaps a page.
            val n = notebook()
            val page = n?.let { withContext(app.calls) { runCatching { it.search(name) }.getOrNull() } }?.firstOrNull { it.title.contains(name.removePrefix("página de ").removePrefix("página "), true) }
            if (page != null) out(window.start(Intent(app, MainActivity::class.java).setAction(page.page).putExtra(Reminders.NOTEBOOK, n.id()).putExtra(Reminders.PAGE, page.page)))
            else show(Seen.Failed(trWith("mobile-assist-not-found", "name", name), elsewhere()))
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

    private fun shut() = show(Seen.Failed(tr("mobile-assist-shut"), deed = Deed(tr("mobile-assist-folio")) { out(window.start(Intent(app, MainActivity::class.java))) }))

    /** A task or an event, with the same leave Quill needs for them. */
    private fun note(rule: String, asks: String, write: (Notebook) -> Told, look: () -> Told) {
        scope.launch {
            val n = notebook() ?: return@launch shut()
            val may = withContext(app.calls) { app.folio.quillRules().firstOrNull { it.id == rule }?.may } ?: QuillMay.ASK
            val (icon, prop) = if (rule == "tasks") "circle-check" to Prop.Check else "calendar" to Prop.Calendar
            fun sub(t: Told) = listOfNotNull(t.day?.let { dayText(it) + (t.minute?.let { m -> ", " + timeText(m) } ?: "") }, t.into.ifEmpty { null }).joinToString(" · ").ifEmpty { null }
            fun go() {
                scope.launch {
                    val t = withContext(app.calls) { runCatching { write(n) }.getOrNull() } ?: return@launch show(Seen.Failed(tr("mobile-assist-failed")))
                    wrote = true
                    app.said.tryEmit(Said.Changed(setOf(t.page), true))
                    show(Seen.Done(icon, t.title, sub(t), prop, Undo(tr("mobile-undo"), Seen.Done("undo-2", tr("mobile-assist-undone"), t.title)) {
                        scope.launch {
                            withContext(app.calls) { runCatching { if (rule == "tasks") n.deleteBlock(t.page, t.id) else n.deleteEvent(Moment(t.id, "", t.day!!, t.minute ?: 0u), Reach.ALL) } }
                            app.said.tryEmit(Said.Changed(setOf(t.page), true))
                        }
                    }), tr("mobile-assist-done"))
                }
            }
            when (may) {
                QuillMay.ALWAYS -> go()
                QuillMay.NEVER -> show(Seen.Failed(tr("mobile-assist-never"), deed = Deed(tr("mobile-settings"), ::toQuill)))
                QuillMay.ASK -> {
                    val t = look()
                    fun keep(m: QuillMay) = scope.launch { withContext(app.calls) { runCatching { app.folio.setQuillRule(rule, m) } } }
                    show(Seen.Asks(tr(asks), words, Seen.Done(icon, t.title, sub(t)), deeds = listOf(
                        Deed(tr("mobile-assist-may-never")) { keep(QuillMay.NEVER); rest() },
                        Deed(tr("mobile-assist-may-always")) { keep(QuillMay.ALWAYS); go() },
                        Deed(tr("mobile-assist-may-once"), ::go),
                    ), hint = tr("assist-say-or-tap"), prop = prop, mic = true), tr(asks), true) { r -> when (reply(r)) { Reply.Yes -> { go(); true }; Reply.No -> { rest(); true }; else -> false } }
                }
            }
        }
    }

    private fun toQuill() = out(window.start(Intent(app, MainActivity::class.java).setAction(MainActivity.QUILL)))

    /** What was asked of Quill the last time, and which of the turns it is. */
    private var asked = ""
    /** Who answers. */
    var who = ""
        private set
    private var from by mutableIntStateOf(0)
    val turn: QuillTurn? get() = talk.turns.getOrNull(from)

    private fun ask(text: String) {
        if (talk.busy) { talk.chat?.stop(); talk.busy = false }
        scope.launch {
            val n = notebook() ?: return@launch shut()
            val (now, may) = withContext(app.calls) { runCatching { app.folio.quillNow() to n.quillAllowed() }.getOrNull() } ?: return@launch shut()
            if (now == null) return@launch show(Seen.Failed(tr("mobile-assist-nobody-answers"), elsewhere(), Deed(tr("mobile-assist-choose"), ::toQuill)))
            who = now.name
            if (!may) {
                val yes = { meant(); scope.launch { withContext(app.calls) { runCatching { n.quillAllow() } }; ask(text) }; Unit }
                show(Seen.Asks(trWith("mobile-quill-consent", "to", now.place), text, deeds = listOf(Deed(tr("mobile-no")) { if (unsure) forget() else rest() }, Deed(tr("quillset-consent-then-ask"), yes))))
                if (unsure) expects()
                return@launch
            }
            if (unsure && !now.local) return@launch sends(text, now.name) { ask(text) }
            withContext(app.calls) { runCatching { app.folio.quillWeb().on }.getOrDefault(false) }.let { on -> if (on || likes.whereabouts != "here") tellCity() }
            val t = talk
            t.busy = true
            asked = text
            from = t.turns.size
            web = null
            show(Seen.Answer)
            if (aloud()) mouth.begin { if (likes.goesOn && spoke && seen == Seen.Answer) listen(true) }
            val went = withContext(app.calls) { runCatching { (t.chat ?: n.quillOpen(null, false, t).also { t.chat = it }).run { wide(likes.allNotebooks); if (unsure) askHeard(text) else ask(text, null) } }.getOrDefault(false) }
            if (!went) { t.busy = false; show(Seen.Failed(tr("mobile-assist-failed"), elsewhere())) }
        }
    }

    /** The answer, as it is written: it is said as it comes. */
    private fun came(t: QuillTurn, busy: Boolean) {
        if (seen != Seen.Answer) return
        val over = t.working == null && !busy
        val c = t.card
        if (c != null) {
            if (c.web) { if (web?.card?.call != c.call) internet(c) }
            else if (waits == null) {
                waits = { r -> when (reply(r)) { Reply.Yes -> { if (!c.forever) decide(c.call, QuillAnswer.ONCE); true }; Reply.No -> if (c.onlyNo) { decide(c.call, QuillAnswer.NEVER); true } else false; else -> false } }
            }
        } else waits = null
        val known = t.cites.map { it.n.toString() }.toSet()
        // A bold that is not closed yet is two asterisks, and then it is not: it waits.
        val sure = if (!over && Regex("\\*\\*").findAll(t.text).count() % 2 == 1) t.text.substringBeforeLast("**") else t.text
        if (t.text.isNotEmpty() || over) mouth.more(spoken(sure, known), over && c == null)
        if (over && t.trouble != null) { mouth.hush(); play(Chime.Fail) }
    }

    /** Silence: what is written stays. */
    fun hush() = mouth.hush()

    fun decide(call: String, a: QuillAnswer) {
        val c = talk.chat ?: return
        waits = null
        kept = null
        seen = Seen.Answer
        wrote = true
        scope.launch(Dispatchers.IO) { c.decide(call, a) }
    }

    // -- internet, the first time

    /** What is being asked before it is looked for. */
    private class Net(val card: QuillCard, val now: QuillWeb, var engine: QuillEngine?) {
        /** It depends on where the person is: it is asked, or the city that is known goes with it. */
        val place = card.needsPlace || card.note == tr("quillcore-web-ask-note-city")
        /** One page that was asked for by its address, and not a search. */
        val page = card.title == tr("quillcore-web-ask-page")
    }
    private var web: Net? = null

    private fun internet(card: QuillCard) {
        scope.launch {
            // «Donde esté» is read only now that it is needed.
            if (card.needsPlace) tellCity()
            val now = withContext(app.calls) { runCatching { app.folio.quillWeb() }.getOrNull() } ?: return@launch
            val usable = now.engines.filter { it.usable && it.id != null }
            web = Net(card, now, usable.firstOrNull { it.id == now.engine } ?: usable.firstOrNull())
            net(true)
            if (unsure) expects()
        }
    }

    private fun net(first: Boolean = false) {
        val w = web ?: return
        doubt?.cancel()
        val city = city()
        val ways = listOfNotNull(
            if (w.page) Way("globe", w.card.into, null) { site(w.card.lines.firstOrNull()?.text ?: return@Way) } else w.engine?.let { e -> Way("globe", e.name, tr(if (w.place && city != "") "assist-web-only-place" else "assist-web-only")) { engines() } },
            if (!w.place) null else if (city != null) Way("map-pin", city.ifEmpty { tr("assist-no-city") }, tr(if (likes.whereabouts == "here") "assist-here-sub" else if (likes.whereabouts == "weather") "assist-from-weather" else "assist-where-chosen")) { places() }
            else Way("map-pin", tr("assist-where-ask"), tr("assist-where-why")) { places() },
        )
        val yes = { if (w.place && city == null) places() else allow() }
        val says = w.card.title
        show(Seen.Asks(says, asked, ways = ways, deeds = listOf(Deed(tr("assist-not-now")) { answer(QuillAnswer.NEVER) }, Deed(tr("assist-allow"), yes)), hint = tr("assist-in-settings")), says.takeIf { first }, first) { t ->
            when (reply(t)) { Reply.Yes -> { yes(); true }; Reply.No -> { answer(QuillAnswer.NEVER); true }; else -> false }
        }
    }

    private fun allow() {
        val w = web ?: return
        meant()
        scope.launch {
            tellCity()
            // (asked again only for having been heard: what was chosen in the settings stays)
            if (!w.now.on || !(w.page || w.engine?.id == w.now.engine)) withContext(app.calls) { runCatching { app.folio.setQuillWeb(true, w.engine?.id, w.now.url, null) } }
            answer(QuillAnswer.ONCE)
        }
    }

    private fun answer(a: QuillAnswer) {
        val w = web ?: return
        doubt?.cancel()
        mouth.hush()
        if (aloud()) mouth.begin { if (likes.goesOn && spoke && seen == Seen.Answer) listen(true) }
        decide(w.card.call, a)
    }

    private fun engines() {
        val w = web ?: return
        doubt?.cancel()
        val ways = w.now.engines.filter { it.id != null && it.usable }.map { e -> Way("globe", e.name, e.about.ifEmpty { null }, e.id == w.engine?.id) { w.engine = e; net() } } +
            Way("search", tr("assist-engine-other"), tr("assist-engine-other-sub")) { toQuill() }
        show(Seen.Asks(null, ways = ways, hint = tr("assist-web-with")))
    }

    private fun places() {
        doubt?.cancel()
        show(Seen.Asks(null, ways = wheres(app, likes, { f -> window.need(Manifest.permission.ACCESS_COARSE_LOCATION, f) }, { show(Seen.Towns { likes.whereabouts("city:$it"); net() }); words = "" }) {
            scope.launch { if (likes.whereabouts == "here" && !tellCity()) { show(Seen.Failed(tr("assist-no-place"), listOf(Way("map-pin", tr("assist-where-ask")) { likes.whereabouts("weather"); places() }))) } else net() }
        }, hint = tr("assist-where-ask"), prop = Prop.Pin))
    }

    /** The city that goes with a question. `null`: nobody has said; empty: none. */
    private fun city(): String? = when (val w = likes.whereabouts) {
        "here" -> near
        "none" -> ""
        "weather" -> weatherChoice(likes.weather).city
        else -> w.removePrefix("city:")
    }

    /** That of where the phone is. It is read once, and is nowhere but here. */
    private var near: String? = null

    /** Only its name is told. `false`: it is not known where this is. */
    private suspend fun tellCity(): Boolean {
        if (likes.whereabouts == "here" && near == null && app.checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED) {
            val at = suspendCancellableCoroutine { c -> hands.where { if (c.isActive) c.resume(it) } }
            near = at?.let { withContext(Dispatchers.IO) { cityNear(it.latitude, it.longitude)?.name } }
        }
        val c = city()
        withContext(app.calls) { runCatching { app.folio.setQuillCity(c) } }
        return c != null
    }

    /** The cities of what is written. */
    suspend fun towns(text: String) = withContext(Dispatchers.IO) { runCatching { weatherCities(text) }.getOrDefault(emptyList()) }

    /** Where else it can be asked. */
    fun elsewhere(): List<Way> = listOfNotNull(
        Way("search", tr("mobile-assist-google")) { out(hands.web(words)) },
        hands.gemini(words)?.let { i -> Way("sparkles", tr("mobile-assist-gemini")) { out(window.start(i)) } },
    )

    /** [of]: another notebook than the open one. */
    fun page(id: String, of: String? = null) {
        val n = of ?: (app.shown() ?: own ?: return).id()
        out(window.start(Intent(app, MainActivity::class.java).setAction(id).putExtra(Reminders.NOTEBOOK, n).putExtra(Reminders.PAGE, id)))
    }

    /** Whoever answers may see [all] of them from now on, and the same is asked again. */
    fun lets(all: List<QuillShut>) {
        val q = turn?.question ?: return
        touched()
        scope.launch {
            withContext(app.calls) { for (n in all) runCatching { app.folio.aside(n.id)?.use { it.quillAllow() } } }
            ask(q)
        }
    }

    fun site(url: String) = out(window.start(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url))))

    /** The same conversation, in Folio. */
    fun inFolio() = out(window.start(Intent(app, MainActivity::class.java).setAction(MainActivity.CHAT).putExtra(MainActivity.WHICH, talk.chat?.id())))

    fun close() = window.close()

    /** The window is gone. */
    fun end() {
        later?.cancel()
        doubt?.cancel()
        deaf()
        mouth.end()
        sounds.end()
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

    // The last of all: in a window it runs at once, before anything written under it exists.
    init { scope.launch { snapshotFlow { turn to talk.busy }.collect { (t, busy) -> if (t != null) came(t, busy) } } }

    companion object {
        /** How long an order is waited for after the phrase. */
        private const val PATIENCE = 5000L
        /** And a yes, before what was heard goes out of the phone. */
        private const val ANSWER = 8000L
        /** A touch while it comes was for what was below. */
        const val COMING = 800L
        /** The second touch outside is one if it comes this soon. */
        const val TWICE = 2000L
        /** For an answer of the person, the screen is on this long. */
        const val WAITING = 120_000L
        /** What waited longer than this with the screen off is of another moment. */
        const val LONG = 10 * 60_000L
        fun iconOf(v: Via) = when (v) { Via.WHATS_APP -> "message-square"; Via.SMS -> "smartphone"; Via.TELEGRAM -> "send"; Via.SHARE -> "external-link" }
        fun nameOf(v: Via) = tr(when (v) { Via.WHATS_APP -> "assist-via-whatsapp"; Via.SMS -> "assist-via-sms"; Via.TELEGRAM -> "assist-via-telegram"; Via.SHARE -> "assist-via-other" })

        /** Where the person is, for what is near: the same four in the window and in the settings. */
        fun wheres(app: FolioPhone, likes: Likes, need: ((Boolean) -> Unit) -> Unit, other: () -> Unit, then: () -> Unit): List<Way> {
            val at = likes.whereabouts
            val sky = weatherChoice(likes.weather).city
            fun pick(w: String) = { likes.whereabouts(w); then() }
            return listOfNotNull(
                Way("map-pin", tr("assist-here"), tr("assist-here-sub"), at == "here") { need { if (it) pick("here")() } },
                sky?.let { Way("house", it, tr("assist-of-weather"), at == "weather", pick("weather")) },
                Way("search", if (at.startsWith("city:")) at.removePrefix("city:") else tr("assist-other-city"), if (at.startsWith("city:")) tr("assist-other-city") else null, at.startsWith("city:"), other),
                Way("x", tr("assist-no-city"), tr("assist-no-city-sub"), at == "none", pick("none")),
            )
        }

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
            return when (val l = app.likes.language) {
                "", here.language -> here.toLanguageTag()
                "en" -> "en-US"
                "pt" -> "pt-BR"
                else -> "$l-ES"
            }
        }
    }
}

/**
 * The window over whatever is on the screen. Android opens it for `ACTION_ASSIST`, which is enough to be the assistant of
 * the phone (https://source.android.com/docs/core/permissions/android-roles); from Android 12 on, by way of `QuillService`.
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
        app.oye.hold(HOLD, true)
        val first = app.oye.take()
        // With the phone on the table and its screen off: as the button would.
        if (first != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) setTurnScreenOn(true)
        a = Assistant(app, lifecycleScope, this)
        // The core first: it is what speaks the person's language.
        lifecycleScope.launch {
            withContext(app.calls) { app.folio; app.speak() }
            setContent { FolioTheme(app.likes) { AssistantWindow(a) } }
            if (first != null) a.called(first) else { app.oye.settle(); a.listen() }
        }
    }

    /** The button again, or the phrase: it listens again. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val app = application as FolioPhone
        app.oye.hold(HOLD, true)
        val first = app.oye.take()
        if (first != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) setTurnScreenOn(true)
        a.arrived()
        a.wake()
        if (first != null) a.called(first) else { a.touched(); a.listen() }
    }

    override fun onStart() {
        super.onStart()
        (application as FolioPhone).oye.hold(HOLD, true)
        a.wake()
    }

    /** The phone is unlocked with this in front. */
    override fun onWindowFocusChanged(has: Boolean) { super.onWindowFocusChanged(has); if (has) a.wake() }

    override fun onStop() {
        super.onStop()
        if (asked != null || isChangingConfigurations) return
        // The screen went off by itself: what there was is there when it is on again.
        if (!getSystemService(PowerManager::class.java).isInteractive && a.sleep()) return (application as FolioPhone).oye.hold(HOLD, false)
        // Something else is in front.
        finish()
    }

    override fun onDestroy() {
        super.onDestroy()
        a.end()
        (application as FolioPhone).oye.hold(HOLD, false)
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

    override fun buzz(what: Chime) {
        window.decorView.performHapticFeedback(if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R || what == Chime.Listen) HapticFeedbackConstants.VIRTUAL_KEY else if (what == Chime.Done) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.REJECT)
    }

    private companion object { const val HOLD = "window" }
}
