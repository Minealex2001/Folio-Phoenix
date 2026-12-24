package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.folio.core.BlockRow
import app.folio.core.Notebook
import app.folio.core.PageView
import app.folio.core.Problem
import app.folio.core.merge
import kotlinx.coroutines.CoroutineScope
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
    /** What is being written, after [START]. */
    var field by mutableStateOf(TextFieldValue(START + row.text, TextRange(START.length + row.text.length)))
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
    val lines = mutableStateListOf<Line>()
    /** The block with the cursor. */
    var focus by mutableStateOf<String?>(null)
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
            val v = try {
                withContext(phone.calls) { nb.page(id) }
            } catch (_: Problem) {
                gone = true
                return@launch
            }
            if (made == at) take(v) else reload()
        }
    }

    private fun take(v: PageView) {
        if (title == null || (titleSaving == null && title == titleBase)) title = v.title
        titleBase = v.title
        icon = v.icon
        writable = v.writable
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
    private fun act(f: () -> Unit) {
        made++
        onTheirWay++
        scope.launch {
            try {
                withContext(phone.calls) { f() }
            } catch (e: Problem) {
                phone.notice = e.said
                again = true
            } finally {
                if (--onTheirWay == 0 && again) {
                    again = false
                    reload()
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
        if (titleSaving != null) writeTitle()
        lines.forEach { if (it.saving != null || it.text != it.base) write(it) }
    }

    // -- writing

    fun typed(l: Line, v: TextFieldValue) {
        if (!v.text.startsWith(START)) {
            // The space nobody sees was deleted.
            if (v.text.length < l.field.text.length) return back(l)
            return l.put(v.text.trimStart(), v.selection.start)
        }
        val at = v.text.indexOf('\n')
        if (at >= 0 && l.row.kind != "code") return split(l, v.text.substring(START.length, at), v.text.substring(at + 1))
        val old = l.text
        // The cursor never goes before that space.
        l.field = if (v.selection.min < START.length) v.copy(selection = TextRange(v.selection.start.coerceAtLeast(START.length), v.selection.end.coerceAtLeast(START.length))) else v
        if (l.text != old) {
            if (shortcut(l)) return
            save(l)
        }
    }

    /** `# `, `- `, `[] `… at the start of a paragraph. */
    private fun shortcut(l: Line): Boolean {
        if (l.row.kind != "paragraph") return false
        val (mark, kind) = SHORTCUTS.firstOrNull { l.text.startsWith(it.first) } ?: return false
        l.put(l.text.removePrefix(mark), 0)
        kind(l, kind)
        return true
    }

    private fun split(l: Line, before: String, rest: String) {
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
        l.put(before, before.length)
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

    /** A block of [kind] after the one with the cursor, or at the end. */
    fun add(kind: String) {
        val at = current
        val next = UUID.randomUUID().toString()
        if (kind != "divider") focus = next
        again = true
        val after = at?.id ?: lines.lastOrNull()?.id
        at?.let(::write)
        act { nb.add(id, after, kind, "", null, next) }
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
        val LISTS = setOf("bullet", "numbered", "todo")
        val SHORTCUTS = listOf("### " to "h3", "## " to "h2", "# " to "h1", "- " to "bullet", "* " to "bullet", "1. " to "numbered", "[] " to "todo", "[ ] " to "todo", "> " to "quote")
    }
}
