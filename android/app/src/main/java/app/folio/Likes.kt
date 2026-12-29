package app.folio

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** What can be in the bar at the bottom. */
enum class Tool(val icon: String, val label: String) {
    Tree("panel-left", "mobile-pages"),
    Search("search", "mobile-search"),
    New("plus", "mobile-new"),
    Tabs("square", "mobile-tabs"),
    Quill("quill", "mobile-quill"),
    Back("chevron-left", "mobile-back-next"),
    Record("mic", "mobile-record"),
}

/** How much larger or smaller everything is drawn. */
fun sized(c: Context): Context {
    val k = when (c.getSharedPreferences("likes", Context.MODE_PRIVATE).getString("size", null)) { "compact" -> .92f; "large" -> 1.14f; else -> return c }
    return c.createConfigurationContext(android.content.res.Configuration(c.resources.configuration).apply { densityDpi = (densityDpi * k).toInt() })
}

/** How this phone is liked. Some of it goes to the person's other devices (`Synced.kt`); the rest stays on it. */
class Likes(c: Context) {
    private val kept = c.getSharedPreferences("likes", Context.MODE_PRIVATE)

    /** `auto`, `light` or `dark`. */
    var theme by mutableStateOf(kept.getString("theme", "auto")!!)
        private set
    /** `green`, `amber`, `blue` or `violet`. */
    var accent by mutableStateOf(kept.getString("accent", "green")!!)
        private set
    var serif by mutableStateOf(kept.getBoolean("serif", true))
        private set
    /** `es`, `en`, or empty: that of the phone. */
    var language by mutableStateOf(kept.getString("language", "")!!)
        private set
    /** In their order, and whether they are there. */
    var tools by mutableStateOf(read())
        private set
    var pull by mutableStateOf(kept.getBoolean("pull", true))
        private set
    var slideBar by mutableStateOf(kept.getBoolean("slide-bar", true))
        private set
    var slideBlock by mutableStateOf(kept.getBoolean("slide-block", true))
        private set
    /** Whether a finger draws on a canvas, or only moves it. */
    var fingers by mutableStateOf(kept.getBoolean("fingers", true))
        private set
    /** There is a pen: from then on the fingers move the canvas, unless the person says something else. */
    var penSeen by mutableStateOf(kept.getBoolean("pen", false))
        private set
    /** The colours chosen last beside those that are always there, the newest first. */
    var side by mutableStateOf(kept.getBoolean("side", true))
        private set
    fun side(v: Boolean) { side = v; keep("side", v) }
    /** What is said of a page, open beside it. */
    var panel by mutableStateOf(kept.getBoolean("panel", false))
        private set
    fun panel(v: Boolean) { panel = v; keep("panel", v) }
    var inks by mutableStateOf(kept.getString("inks", "")!!.split(' ').filter { it.isNotEmpty() })
        private set
    /** The kinds of block put last, the newest first. */
    var kinds by mutableStateOf(kept.getString("kinds", "")!!.split(' ').filter { it.isNotEmpty() })
        private set

    private fun read(): List<Pair<Tool, Boolean>> {
        val said = kept.getString("tools", null)?.split(' ')?.mapNotNull { t -> Tool.entries.firstOrNull { it.name == t.drop(1) }?.let { it to t.startsWith('+') } }.orEmpty()
        // Those of a newer Folio go after.
        return said + Tool.entries.filter { t -> said.none { it.first == t } }.map { it to (it != Tool.Back && it != Tool.Record) }
    }

    /** One of those that are shared changed here. */
    var heard: () -> Unit = {}
    @Volatile private var quiet = false
    private fun tell(k: String) { if (!quiet && k in setOf("theme", "accent", "serif", "language", "tools", "pull", "slide-bar", "slide-block", "keep-sound", "skip-silence", "home-parts", "scene", "tint", "moving", "clock", "weather")) heard() }
    /** What is put here came from elsewhere. */
    fun quietly(f: () -> Unit) { quiet = true; try { f() } finally { quiet = false } }
    /** Empty: as Folio comes. */
    fun toolsSaid(): String = kept.getString("tools", null).orEmpty()
    fun takeTools(v: String) { kept.edit().apply { if (v.isEmpty()) remove("tools") else putString("tools", v) }.apply(); tools = read() }

    private fun keep(k: String, v: String) { kept.edit().putString(k, v).apply(); tell(k) }
    private fun keep(k: String, v: Boolean) { kept.edit().putBoolean(k, v).apply(); tell(k) }

    fun theme(v: String) { theme = v; keep("theme", v) }
    fun accent(v: String) { accent = v; keep("accent", v) }
    fun serif(v: Boolean) { serif = v; keep("serif", v) }
    fun language(v: String) { language = v; keep("language", v) }
    fun pull(v: Boolean) { pull = v; keep("pull", v) }
    fun slideBar(v: Boolean) { slideBar = v; keep("slide-bar", v) }
    fun slideBlock(v: Boolean) { slideBlock = v; keep("slide-block", v) }
    fun fingers(v: Boolean) { fingers = v; keep("fingers", v) }
    fun pen() { penSeen = true; keep("pen", true); fingers(false) }
    fun tools(v: List<Pair<Tool, Boolean>>) { tools = v; keep("tools", v.joinToString(" ") { (t, on) -> (if (on) "+" else "-") + t.name }) }
    fun ink(hex: String) { inks = (listOf(hex) + (inks - hex)).take(6); keep("inks", inks.joinToString(" ")) }
    /** The emojis chosen last as icons, the newest first. */
    var icons by mutableStateOf(kept.getString("icons", "")!!.split(' ').filter { it.isNotEmpty() })
        private set
    fun iconUsed(icon: String) { icons = (listOf(icon) + (icons - icon)).take(24); keep("icons", icons.joinToString(" ")) }
    fun used(kind: String) { kinds = (listOf(kind) + (kinds - kind)).take(4); keep("kinds", kinds.joinToString(" ")) }

    // The assistant of the phone.
    /** What was said goes when the person stops speaking. */
    var sendAtEnd by mutableStateOf(kept.getBoolean("send-at-end", true))
        private set
    /** When what is answered is said aloud: `spoken` (if it was asked so), `always` or `never`. */
    var aloud by mutableStateOf(kept.getString("say", null) ?: if (!kept.contains("aloud")) "spoken" else if (kept.getBoolean("aloud", false)) "always" else "never")
        private set
    /** The name Android gives to a voice. Empty: its own choice. */
    var voice by mutableStateOf(kept.getString("voice", "")!!)
        private set
    /** `slow`, `normal` or `fast`. */
    var pace by mutableStateOf(kept.getString("pace", "normal")!!)
        private set
    /** Once it has answered, it listens again. */
    var goesOn by mutableStateOf(kept.getBoolean("goes-on", true))
        private set
    var sounds by mutableStateOf(kept.getBoolean("sounds", true))
        private set
    var buzzes by mutableStateOf(kept.getBoolean("buzzes", true))
        private set
    /** A «yes» sends a message; if not, only a press of its button. */
    var bySaying by mutableStateOf(kept.getBoolean("by-saying", true))
        private set
    /** Where the person is, for what is near: `here`, `weather` (its city), `none`, or a city as the core writes it. */
    var whereabouts by mutableStateOf(kept.getString("whereabouts", "weather")!!)
        private set
    /** Whether the recogniser of this phone takes the sound from Folio (`Voice`). */
    var ownMic by mutableStateOf(kept.getBoolean("own-mic", true))
        private set
    /** With the phone locked, tasks and events can be added. Nothing is read. */
    var lockedNotes by mutableStateOf(kept.getBoolean("locked-notes", true))
        private set
    /** What it answers from: all the notebooks, or the one opened last. */
    var allNotebooks by mutableStateOf(kept.getBoolean("assist-all", true))
        private set
    fun allNotebooks(v: Boolean) { allNotebooks = v; keep("assist-all", v) }
    /** It listens for «Oye Quill». Only on this phone. */
    var oye by mutableStateOf(kept.getBoolean("oye", false))
        private set
    fun oye(v: Boolean) { oye = v; keep("oye", v) }
    /** What is said after «Oye Quill» may go to who answers: it was said once. */
    var oyeSends by mutableStateOf(kept.getBoolean("oye-sends", false))
        private set
    fun oyeSends(v: Boolean) { oyeSends = v; keep("oye-sends", v) }
    fun sendAtEnd(v: Boolean) { sendAtEnd = v; keep("send-at-end", v) }
    fun aloud(v: String) { aloud = v; keep("say", v) }
    fun voice(v: String) { voice = v; keep("voice", v) }
    fun pace(v: String) { pace = v; keep("pace", v) }
    fun goesOn(v: Boolean) { goesOn = v; keep("goes-on", v) }
    fun sounds(v: Boolean) { sounds = v; keep("sounds", v) }
    fun buzzes(v: Boolean) { buzzes = v; keep("buzzes", v) }
    fun bySaying(v: Boolean) { bySaying = v; keep("by-saying", v) }
    fun whereabouts(v: String) { whereabouts = v; keep("whereabouts", v) }
    fun ownMic(v: Boolean) { ownMic = v; keep("own-mic", v) }
    fun lockedNotes(v: Boolean) { lockedNotes = v; keep("locked-notes", v) }

    /** The calendar where the last event went. */
    var calendar by mutableStateOf(kept.getString("calendar", "")!!)
        private set
    fun calendar(v: String) { calendar = v; keep("calendar", v) }

    /** The calendar as a list of what comes. */
    var agenda by mutableStateOf(kept.getBoolean("agenda", false))
        private set
    fun agenda(v: Boolean) { agenda = v; keep("agenda", v) }

    /** `compact`, `normal` or `large`: only of this phone. */
    var size by mutableStateOf(kept.getString("size", "normal")!!)
        private set
    fun size(v: String) { size = v; keep("size", v) }
    /** To see what is written when Folio fails. */
    var tellFalls by mutableStateOf(kept.getBoolean("tell-falls", false))
        private set
    fun tellFalls(v: Boolean) { tellFalls = v; keep("tell-falls", v) }

    // Home (`ui/Home.kt`).
    /** Its parts in their order, by their names. Empty: as it comes; `-`: none. */
    var partsSaid by mutableStateOf(kept.getString("home-parts", "")!!)
        private set
    val parts: List<String> get() = partsSaid.ifEmpty { "today next writing" }.split(' ').filter { it.isNotEmpty() && it != "-" }
    fun parts(v: List<String>) = takeParts(v.joinToString(" ").ifEmpty { "-" })
    fun takeParts(v: String) { partsSaid = v; keep("home-parts", v) }
    var scene by mutableStateOf(kept.getString("scene", "hills")!!)
        private set
    var tint by mutableStateOf(kept.getString("tint", "accent")!!)
        private set
    var moving by mutableStateOf(kept.getBoolean("moving", true))
        private set
    fun scene(v: String) { scene = v; keep("scene", v) }
    fun tint(v: String) { tint = v; keep("tint", v) }
    fun moving(v: Boolean) { moving = v; keep("moving", v) }
    /** How its clock tells the time and whose weather it says, as the core writes them. */
    var clock by mutableStateOf(kept.getString("clock", "")!!)
        private set
    var weather by mutableStateOf(kept.getString("weather", "")!!)
        private set
    fun clock(v: String) { clock = v; keep("clock", v) }
    fun weather(v: String) { weather = v; keep("weather", v) }
    /** A picture of one's own instead of the landscape (a file of this phone), and which part of it is seen. */
    var picture by mutableStateOf(kept.getString("picture", "")!!)
        private set
    var framing by mutableStateOf(kept.getFloat("framing", .5f))
        private set
    fun picture(v: String) { picture = v; keep("picture", v) }
    fun framing(v: Float) { framing = v; kept.edit().putFloat("framing", v).apply() }

    // Meetings.
    /** How long their audio is kept (`KEPT`). */
    var keepSound by mutableStateOf(kept.getString("keep-sound", "always")!!)
        private set
    var skipSilence by mutableStateOf(kept.getBoolean("skip-silence", false))
        private set
    fun keepSound(v: String) { keepSound = v; keep("keep-sound", v) }
    /** Whose voice is whose, at the end of a recording, and what is done with those that are known. The core reads them in `said()`. */
    var splitVoices by mutableStateOf(kept.getBoolean("split-voices", true))
        private set
    var knowVoices by mutableStateOf(kept.getBoolean("know-voices", true))
        private set
    var keepVoices by mutableStateOf(kept.getBoolean("keep-voices", true))
        private set
    var guestsFirst by mutableStateOf(kept.getBoolean("guests-first", true))
        private set
    fun splitVoices(v: Boolean) { splitVoices = v; keep("split-voices", v) }
    fun knowVoices(v: Boolean) { knowVoices = v; keep("know-voices", v) }
    fun keepVoices(v: Boolean) { keepVoices = v; keep("keep-voices", v) }
    fun guestsFirst(v: Boolean) { guestsFirst = v; keep("guests-first", v) }
    fun skipSilence(v: Boolean) { skipSilence = v; keep("skip-silence", v) }

    /** The page where the last task went, in a notebook. Empty: the inbox. */
    fun into(notebook: String): String = kept.getString("into $notebook", "")!!
    fun into(notebook: String, page: String) = keep("into $notebook", page)

    /** The pages open in a notebook. */
    fun tabs(notebook: String): List<String> = kept.getString("tabs $notebook", "")!!.split(' ').filter { it.isNotEmpty() }
    fun tabs(notebook: String, v: List<String>) = keep("tabs $notebook", v.joinToString(" "))

    /** What is shut in the tree of a notebook. */
    fun shut(notebook: String): List<String> = kept.getString("shut $notebook", "")!!.split(' ').filter { it.isNotEmpty() }
    fun shut(notebook: String, v: List<String>) = keep("shut $notebook", v.joinToString(" "))
}
