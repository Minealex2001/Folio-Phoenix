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
    private fun tell(k: String) { if (!quiet && k in setOf("theme", "accent", "serif", "language", "tools", "pull", "slide-bar", "slide-block")) heard() }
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
    var aloud by mutableStateOf(kept.getBoolean("aloud", false))
        private set
    /** With the phone locked, tasks and events can be added. Nothing is read. */
    var lockedNotes by mutableStateOf(kept.getBoolean("locked-notes", true))
        private set
    fun sendAtEnd(v: Boolean) { sendAtEnd = v; keep("send-at-end", v) }
    fun aloud(v: Boolean) { aloud = v; keep("aloud", v) }
    fun lockedNotes(v: Boolean) { lockedNotes = v; keep("locked-notes", v) }

    /** The calendar where the last event went. */
    var calendar by mutableStateOf(kept.getString("calendar", "")!!)
        private set
    fun calendar(v: String) { calendar = v; keep("calendar", v) }

    /** The calendar as a list of what comes. */
    var agenda by mutableStateOf(kept.getBoolean("agenda", false))
        private set
    fun agenda(v: Boolean) { agenda = v; keep("agenda", v) }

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
