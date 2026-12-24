package app.folio

import androidx.compose.foundation.text.input.TextFieldBuffer
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.folio.core.BlockRow
import app.folio.core.Cover
import app.folio.core.Notebook
import app.folio.core.PageView
import app.folio.core.Problem
import app.folio.core.UndoLook
import app.folio.core.merge
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.UUID

/** Backspace at the start of a field is only seen if there is something to delete: a space nobody sees. */
const val START = " "

/** A block on the screen. */
class Line(row: BlockRow) {
    val id: String = row.id
    var row by mutableStateOf(row)
    /** What is being written, after [START]. The keyboard and Folio write on the same one: there is no copy to fall behind. */
    val state = TextFieldState(START + row.text)
    var field: TextFieldValue
        get() = TextFieldValue(state.text.toString(), state.selection)
        set(v) = state.edit {
            if (v.text != asCharSequence().toString()) replace(0, length, v.text)
            selection = TextRange(v.selection.start.coerceIn(0, length), v.selection.end.coerceIn(0, length))
        }
    /** The text [field] was written from: what the notebook has, or will once the calls on their way are done. */
    var base: String = row.text
    var saving: Job? = null

    val text get() = field.text.removePrefix(START)

    fun put(text: String, cursor: Int) {
        field = TextFieldValue(START + text, TextRange((START.length + cursor).coerceIn(START.length, START.length + text.length)))
    }
}

/**
 * An open page. What is written goes to the notebook a moment later, from the text it was written on, so that what
 * another device writes in the same block meanwhile stays. Changes of the notebook are shown once none of ours is on its way.
 */
class PageState(private val phone: Phone, private val nb: Notebook, val id: String, private val scope: CoroutineScope) {
    var title by mutableStateOf<String?>(null)
        private set
    var icon by mutableStateOf<String?>(null)
        private set
    var writable by mutableStateOf(false)
        private set
    var gone by mutableStateOf(false)
        private set
    var cover: Cover? by mutableStateOf(null)
        private set
    var tags: List<String> by mutableStateOf(emptyList())
        private set
    var properties: List<String> by mutableStateOf(emptyList())
        private set
    var edited: Long? by mutableStateOf(null)
        private set
    var favorite by mutableStateOf(false)
        private set
    var can by mutableStateOf(UndoLook(false, false))
        private set
    val lines = mutableStateListOf<Line>()
    /** The block with the cursor. */
    var focus by mutableStateOf<String?>(null)
    /** The blocks chosen, to do something to all of them. */
    var chosen: Set<String> by mutableStateOf(emptySet())
    /** Something is being written or chosen: the bar of the app goes. */
    val busy get() = focus != null || chosen.isNotEmpty() || panel
    /** What is at its other side is open. */
    var panel by mutableStateOf(false)
    /** Just made: it starts in its title. */
    var fresh = false

    private var titleSaving: Job? = null
    private var titleBase = ""
    private var onTheirWay = 0
    private var made = 0
    private var again = false

    init { reload() }

    val current get() = lines.firstOrNull { it.id == focus }

    fun reload() {
        if (onTheirWay > 0) {
            again = true
            return
        }
        val at = made
        scope.launch {
            val (v, u) = try {
                withContext(phone.calls) { nb.page(id) to nb.undoLook(id) }
            } catch (_: Problem) {
                gone = true
                return@launch
            }
            if (made == at) { can = u; take(v) } else reload()
        }
    }

    private fun take(v: PageView) {
        if (title == null || (titleSaving == null && title == titleBase)) title = v.title
        titleBase = v.title
        icon = v.icon
        writable = v.writable
        cover = v.cover
        tags = v.tags
        properties = v.properties
        edited = v.editedMs
        favorite = v.favorite
        if (chosen.isNotEmpty()) chosen = chosen.intersect(v.rows.map { it.id }.toSet())
        val old = lines.associateBy { it.id }
        val new = v.rows.map { r ->
            val l = old[r.id] ?: return@map Line(r)
            if (l.base != r.text) {
                val m = merge(l.base, l.text, r.text, (l.field.selection.start - START.length).coerceAtLeast(0).toUInt())
                if (m.text != l.text) l.put(m.text, m.cursor.toInt())
                l.base = r.text
                if (l.text != r.text) save(l)
            }
            if (l.row != r) l.row = r
            l
        }
        if (new.size != lines.size || new.indices.any { new[it] !== lines[it] }) {
            lines.clear()
            lines.addAll(new)
        }
    }

    /** Something done to the notebook, in its order. The page is read again after the last one. */
    private fun act(then: () -> Unit = {}, f: () -> Unit) {
        made++
        onTheirWay++
        scope.launch {
            try {
                withContext(phone.calls) { f() }
                then()
            } catch (e: Problem) {
                phone.notice = e.said
                again = true
            } finally {
                if (--onTheirWay == 0) {
                    if (again) {
                        again = false
                        reload()
                    } else can = withContext(phone.calls) { nb.undoLook(id) }
                }
            }
        }
    }

    private fun save(l: Line) {
        l.saving?.cancel()
        l.saving = scope.launch {
            delay(300)
            write(l)
        }
    }

    private fun write(l: Line) {
        l.saving?.cancel()
        l.saving = null
        val (base, text) = l.base to l.text
        if (base == text) return
        l.base = text
        act { nb.writeText(id, l.id, base, text) }
    }

    fun rename(t: String) {
        title = t
        titleSaving?.cancel()
        titleSaving = scope.launch {
            delay(400)
            writeTitle()
        }
    }

    private fun writeTitle() {
        titleSaving?.cancel()
        titleSaving = null
        val t = title ?: return
        if (t == titleBase) return
        titleBase = t
        act { nb.renamePage(id, t) }
    }

    /** Write down now what waits. */
    fun flush() {
        if (gone) return
        if (titleSaving != null) writeTitle()
        lines.forEach { if (it.saving != null || it.text != it.base) write(it) }
    }

    // -- writing

    /**
     * What was just typed in [l], before anybody sees it: Enter, a `# ` at the start or a Backspace where nothing is left are
     * something else than text. The text is right at once; what they do to the page comes right after.
     */
    fun typed(l: Line, b: TextFieldBuffer) {
        val old = l.text
        var all = b.asCharSequence().toString()
        if (!all.startsWith(START)) {
            // Backspace at the start: the space nobody sees is what was deleted.
            if (all == old) {
                b.revertAllChanges()
                b.selection = TextRange(START.length)
                return after { back(l) }
            }
            // Everything at once, as handwriting and some keyboards do.
            b.replace(0, 0, START)
            all = b.asCharSequence().toString()
        }
        if (b.selection.min < START.length) b.selection = TextRange(b.selection.start.coerceAtLeast(START.length), b.selection.end.coerceAtLeast(START.length))
        if (l.row.kind != "code") {
            val enter = all.indexOf('\n')
            if (enter >= 0) {
                val rest = all.substring(enter + 1)
                b.replace(enter, b.length, "")
                b.selection = TextRange(b.length)
                return after { split(l, rest) }
            }
        }
        val text = all.substring(START.length)
        if (text == old) return
        // `# `, `- `, `[] `… at the start of a paragraph.
        val mark = if (l.row.kind == "paragraph") SHORTCUTS.firstOrNull { text.startsWith(it.first) && !old.startsWith(it.first) } else null
        if (mark != null) {
            b.replace(START.length, START.length + mark.first.length, "")
            return after { if (l.row.kind == "paragraph") kind(l, mark.second) }
        }
        after { save(l) }
    }

    /** Once what is being typed is in its place. */
    private fun after(f: () -> Unit) { scope.launch(Dispatchers.Main) { f() } }

    private fun split(l: Line, rest: String) {
        val before = l.text
        l.saving?.cancel()
        l.saving = null
        // Enter in an empty item leaves the list.
        if (before.isEmpty() && rest.isEmpty() && l.row.kind != "paragraph" && l.row.task == null) {
            l.put("", 0)
            write(l)
            return kind(l, "paragraph")
        }
        val next = UUID.randomUUID().toString()
        val base = l.base
        l.base = before
        val same = l.row.kind in LISTS
        val row = l.row.copy(id = next, text = rest, done = false, kind = if (same) l.row.kind else "paragraph", number = l.row.number + 1u, task = null, icon = null)
        val i = lines.indexOf(l)
        lines.add(i + 1, Line(row).also { it.put(rest, 0) })
        focus = next
        again = true
        act { nb.split(id, l.id, base, before, rest, next) }
    }

    private fun back(l: Line) {
        l.put(l.text, 0)
        write(l)
        val i = lines.indexOf(l)
        val text = l.text
        again = true
        made++
        onTheirWay++
        scope.launch {
            val to = try {
                withContext(phone.calls) { nb.back(id, l.id, text) }
            } catch (e: Problem) {
                phone.notice = e.said
                null
            }
            if (to != null && to.block != l.id) lines.getOrNull(i - 1)?.takeIf { it.id == to.block }?.let { p ->
                if (p.row.writable) {
                    p.put(p.text + text, to.cursor.toInt())
                    p.base = p.text
                    focus = p.id
                }
                lines.remove(l)
            }
            if (--onTheirWay == 0 && again) {
                again = false
                reload()
            }
        }
    }

    fun kind(l: Line, kind: String) {
        l.row = l.row.copy(kind = kind)
        write(l)
        again = true
        act { nb.setKind(id, l.id, kind) }
    }

    fun tick(l: Line) {
        l.row = l.row.copy(done = !l.row.done)
        val now = l.row.done
        act { nb.setDone(id, l.id, now) }
    }

    fun indent(l: Line, by: Int) {
        again = true
        act { nb.indent(id, l.id, by) }
    }

    fun shift(l: Line, by: Int) {
        val i = lines.indexOf(l)
        if (i + by !in lines.indices) return
        lines.add(i + by, lines.removeAt(i))
        again = true
        act { nb.shift(id, l.id, by) }
    }

    fun delete(l: Line) {
        l.saving?.cancel()
        val i = lines.indexOf(l)
        lines.remove(l)
        focus = lines.getOrNull(i - 1)?.takeIf { it.row.writable }?.id
        again = true
        act { nb.deleteBlock(id, l.id) }
    }

    // -- several, and those dragged

    fun choose(id: String) { focus = null; chosen = if (id in chosen) chosen - id else chosen + id }

    fun duplicate(ids: Set<String>) = all(ids) { nb.duplicate(id, it) }

    fun deleteAll(ids: Set<String>) {
        lines.removeAll { it.id in ids }
        all(ids) { nb.deleteBlocks(id, it) }
        chosen = emptySet()
    }

    fun moveTo(ids: Set<String>, page: String) {
        lines.removeAll { it.id in ids }
        all(ids) { nb.moveBlocks(id, it, page) }
        chosen = emptySet()
    }

    fun kindAll(ids: Set<String>, kind: String) = lines.filter { it.id in ids && it.row.writable && it.row.task == null }.forEach { kind(it, kind) }

    private fun all(ids: Set<String>, f: (List<String>) -> Unit) {
        flush()
        again = true
        val l = ids.toList()
        act { f(l) }
    }

    /** Dropped where it is now in [lines]. */
    fun placed(l: Line) {
        val i = lines.indexOf(l)
        val after = lines.getOrNull(i - 1)?.id
        flush()
        again = true
        act { nb.place(id, l.id, after) }
    }

    /** The whole text marked with a colour, or without it if it was that one. */
    fun highlight(l: Line, color: String?) {
        val now = HIGHLIGHT.matchEntire(l.text)
        val text = now?.groupValues?.get(2) ?: l.text
        val same = now != null && now.groupValues[1].ifEmpty { "yellow" } == color
        if (text.isEmpty()) return
        l.put(if (color == null || same) text else if (color == "yellow") "==$text==" else "=={$color}$text==", 0)
        write(l)
        again = true
    }

    fun undo(redo: Boolean) {
        flush()
        again = true
        act { if (redo) nb.redo(id) else nb.undo(id) }
    }

    /** What the page has besides its text. */
    fun set(f: Notebook.() -> Unit) {
        again = true
        act { nb.f() }
        phone.look()
    }

    /** [text] where the cursor is. */
    fun insert(l: Line, text: String) {
        val (a, b) = l.field.selection.min to l.field.selection.max
        val t = l.field.text
        l.field = TextFieldValue(t.substring(0, a) + text + t.substring(b), TextRange(a + text.length))
        save(l)
    }

    fun picture(bytes: ByteArray, name: String) {
        val at = current
        at?.let(::write)
        val after = at?.id ?: lines.lastOrNull()?.id
        val next = UUID.randomUUID().toString()
        again = true
        act { nb.addPicture(id, after, bytes, name, next) }
    }

    /** A block of [kind] after the one with the cursor, or at the end. */
    fun add(kind: String, then: (String) -> Unit = {}) {
        val at = current
        val next = UUID.randomUUID().toString()
        focus = if (kind == "divider" || kind == "canvas") null else next
        again = true
        val after = at?.id ?: lines.lastOrNull()?.id
        at?.let(::write)
        act({ then(next) }) { nb.add(id, after, kind, "", null, next) }
    }

    /** Below the last block: an empty paragraph to write in. */
    fun tail() {
        if (!writable) return
        val l = lines.lastOrNull()
        if (l != null && l.row.writable && l.row.task == null && l.text.isEmpty()) focus = l.id else {
            focus = null
            add("paragraph")
        }
    }

    /** [mark] around what is selected, or around the cursor. */
    fun wrap(l: Line, mark: String) {
        val (a, b) = l.field.selection.min to l.field.selection.max
        val t = l.field.text
        l.field = TextFieldValue(t.substring(0, a) + mark + t.substring(a, b) + mark + t.substring(b), TextRange(a + mark.length, b + mark.length))
        save(l)
    }

    private companion object {
        val HIGHLIGHT = Regex("==(?:\\{([a-z]+)\\})?(.+)==")
        val LISTS = setOf("bullet", "numbered", "todo")
        val SHORTCUTS = listOf("### " to "h3", "## " to "h2", "# " to "h1", "- " to "bullet", "* " to "bullet", "1. " to "numbered", "[] " to "todo", "[ ] " to "todo", "> " to "quote")
    }
}
