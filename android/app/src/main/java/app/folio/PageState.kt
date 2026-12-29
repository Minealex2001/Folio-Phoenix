package app.folio

import androidx.compose.foundation.text.input.TextFieldBuffer
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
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
import app.folio.core.PropRow
import app.folio.core.UndoLook
import app.folio.core.isMarkdown
import app.folio.core.merge
import app.folio.core.paintAll
import app.folio.core.paintPart
import app.folio.core.tr
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A block on the screen. */
class Line(row: BlockRow) {
    var id by mutableStateOf(row.id)
    /** What it is on the screen: the same after an Enter, when it goes on as the block below. */
    val key: String = UUID.randomUUID().toString()
    var row by mutableStateOf(row)
    /** What is being written, and nothing else: a keyboard that writes by hand counts its letters. The keyboard and Folio write on the same one: there is no copy to fall behind. */
    val state = TextFieldState(row.text)
    var field: TextFieldValue
        get() = TextFieldValue(state.text.toString(), state.selection)
        set(v) = state.edit {
            if (v.text != asCharSequence().toString()) replace(0, length, v.text)
            selection = TextRange(v.selection.start.coerceIn(0, length), v.selection.end.coerceIn(0, length))
        }
    /** The text [field] was written from: what the notebook has, or will once the calls on their way are done. */
    var base: String = row.text
    var saving: Job? = null

    val text get() = state.text.toString()
    val cursor get() = state.selection.end

    fun put(text: String, cursor: Int) {
        field = TextFieldValue(text, TextRange(cursor.coerceIn(0, text.length)))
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
    var locked by mutableStateOf(false)
        private set
    var mayLock by mutableStateOf(false)
        private set
    var gone by mutableStateOf(false)
        private set
    var cover: Cover? by mutableStateOf(null)
        private set
    var description: String? by mutableStateOf(null)
        private set
    /** Its description is about to be written. */
    var describing by mutableStateOf(false)
    var props: List<PropRow> by mutableStateOf(emptyList())
        private set
    /** The property that is open over the page; empty: all of them. */
    var asking: String? by mutableStateOf(null)
    var edited: Long? by mutableStateOf(null)
        private set
    var favorite by mutableStateOf(false)
        private set
    /** The canvas that is the whole page when it opens; `null` once it was. */
    var whole: String? by mutableStateOf(null)
    var entered = false
    var can by mutableStateOf(UndoLook(false, false))
        private set
    val lines = mutableStateListOf<Line>()
    /** The toggles that are shut, while the page is open. */
    var folded: Set<String> by mutableStateOf(emptySet())
        private set
    /** Those that are seen: not what is inside a toggle that is shut, nor what is in a column, that its columns show. */
    val seen by derivedStateOf { val h = hidden(lines); lines.filter { it.id !in h && it.row.lead == null } }

    /** Where [l] is among those that are seen: in columns, where they are. */
    fun placeOf(l: Line): Int {
        val i = lines.indexOf(l)
        return seen.indexOfLast { lines.indexOf(it) <= i }.coerceAtLeast(0)
    }

    /** The lines in the column's place that points at [lead]. */
    fun inColumn(lead: String): List<Line> { val h = hidden(lines); return lines.filter { it.row.lead == lead && it.id !in h } }

    /** A callout behind a block: it holds those under it, and its box is around them all. */
    class Box(val depth: Int, val ground: String?, val first: Boolean, val last: Boolean)

    /** The callouts behind each block that has any, the outer first; one with nothing under it paints its own. */
    val boxes by derivedStateOf {
        val h = hidden(lines)
        val out = HashMap<String, MutableList<Box>>()
        for (all in lines.filter { it.id !in h }.groupBy { it.row.lead }.values) all.forEachIndexed { i, c ->
            if (c.row.kind != "callout") return@forEachIndexed
            val inside = all.drop(i + 1).takeWhile { it.row.depth > c.row.depth }
            if (inside.isEmpty()) return@forEachIndexed
            val d = c.row.depth.toInt()
            out.getOrPut(c.id) { mutableListOf() } += Box(d, c.row.ground, true, false)
            inside.forEachIndexed { n, l -> out.getOrPut(l.id) { mutableListOf() } += Box(d, c.row.ground, false, n == inside.lastIndex) }
        }
        out
    }

    private fun endsCallout(l: Line): Boolean {
        val i = lines.indexOf(l)
        val up = lines.take(i).lastOrNull { it.row.depth < l.row.depth } ?: return false
        return up.row.kind == "callout" && up.row.depth + 1u == l.row.depth && (lines.getOrNull(i + 1)?.row?.depth ?: 0u) < l.row.depth
    }

    private fun hidden(all: List<Line>): Set<String> {
        if (folded.isEmpty()) return emptySet()
        val h = HashSet<String>()
        var under = Int.MAX_VALUE
        for (l in all) {
            val d = l.row.depth.toInt()
            if (d > under) h += l.id else under = if (l.row.kind == "toggle" && l.id in folded) d else Int.MAX_VALUE
        }
        return h
    }

    fun fold(l: Line) { folded = if (l.id in folded) folded - l.id else folded + l.id }

    /** Opens what hides the block [id]. */
    fun unfold(id: String) {
        while (true) {
            if (id !in hidden(lines)) return
            val i = lines.indexOfFirst { it.id == id }
            folded = folded - (lines.take(i).lastOrNull { it.id in folded && it.row.depth < lines[i].row.depth }?.id ?: return)
        }
    }

    /** The block with the cursor. */
    var focus by mutableStateOf<String?>(null)
    /** The blocks chosen, to do something to all of them. */
    var chosen: Set<String> by mutableStateOf(emptySet())
    /** Something is being written or chosen: the bar of the app goes. */
    val busy get() = focus != null || chosen.isNotEmpty() || panel || past != null || inside
    /** The version of it that is over it. */
    var past by mutableStateOf<Long?>(null)
    /** What is at its other side is open. */
    var panel by mutableStateOf(false)
    /** Which part of it. */
    var panelAt by mutableIntStateOf(0)
    /** Its comments were asked for: the panel opens there. */
    var talk by mutableStateOf(false)
    /** Something of its own is written in a block: a cell of a table. */
    var inside by mutableStateOf(false)
    /** The drawing just made, whose source is asked for. */
    var asked: String? by mutableStateOf(null)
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
        locked = v.locked
        mayLock = v.mayLock
        cover = v.cover
        description = v.description
        props = v.props
        edited = v.editedMs
        favorite = v.favorite
        if (!entered) { entered = true; whole = v.whole }
        if (chosen.isNotEmpty()) chosen = chosen.intersect(v.rows.map { it.id }.toSet())
        val old = lines.associateBy { it.id }
        val new = v.rows.map { r ->
            val l = old[r.id] ?: return@map Line(r)
            if (l.base != r.text) {
                val m = merge(l.base, l.text, r.text, l.state.selection.start.toUInt())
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
     * What was just typed in [l], before anybody sees it: Enter or a `# ` at the start are something else than text. The
     * text is right at once; what they do to the page comes right after. Anything else is left as the keyboard says it: a
     * change of ours would make it lose the word it is in the middle of.
     */
    fun typed(l: Line, b: TextFieldBuffer) {
        val old = l.text
        val all = b.asCharSequence().toString()
        if (l.row.kind != "code") {
            // Only what comes in now: a text may have lines of its own.
            val head = old.commonPrefixWith(all).length
            val tail = old.substring(head).commonSuffixWith(all.substring(head)).length
            val came = all.substring(head, all.length - tail)
            if (came.trimEnd().contains('\n') && isMarkdown(came)) {
                b.replace(0, b.length, old)
                return after { paste(l, came) }
            }
            if (came.indexOf('\n').let { it >= 0 && it == came.length - 1 }) {
                val enter = head + came.length - 1
                val (before, rest) = all.substring(0, enter) to all.substring(enter + 1)
                b.replace(0, b.length, rest)
                b.selection = TextRange(0)
                return split(l, before, rest)
            }
        }
        val text = all
        if (text == old) return
        // `# `, `- `, `[] `… at the start of a paragraph.
        val mark = if (l.row.kind == "paragraph") SHORTCUTS.firstOrNull { text.startsWith(it.first) && !old.startsWith(it.first) } else null
        if (mark != null) {
            b.replace(0, mark.first.length, "")
            return after { if (l.row.kind == "paragraph") kind(l, mark.second) }
        }
        after { save(l) }
    }

    /** Once what is being typed is in its place. */
    private fun after(f: () -> Unit) { scope.launch(Dispatchers.Main) { f() } }

    /**
     * The field that is written goes down with the cursor, and what was before stays above as another one. Changing the
     * field instead, the keyboard would lose the letters that come before it hears of the new one.
     */
    private fun split(l: Line, before: String, rest: String) {
        l.saving?.cancel()
        l.saving = null
        val (was, base) = l.id to l.base
        // Enter in an empty item leaves the list.
        if (before.isEmpty() && rest.isEmpty() && l.row.kind != "paragraph" && l.row.task == null) return after { kind(l, "paragraph") }
        // In an empty line at the end of a callout, it goes out of it.
        if (before.isEmpty() && rest.isEmpty() && endsCallout(l)) return after { indent(l, -1) }
        val next = UUID.randomUUID().toString()
        val above = Line(l.row.copy(text = before))
        l.id = next
        l.base = rest
        l.row = l.row.copy(id = next, text = rest, done = false, kind = if (l.row.kind in LISTS) l.row.kind else "paragraph", number = l.row.number + 1u, task = null, icon = null, ground = null, depth = l.row.depth + if (l.row.kind == "callout") 1u else 0u)
        lines.add(lines.indexOf(l), above)
        focus = next
        again = true
        act { nb.split(id, was, base, before, rest, next) }
    }

    /** Backspace where there is nothing before. `false`: there is, and it is the field's. */
    fun backspace(l: Line): Boolean {
        if (l.state.selection != TextRange(0)) return false
        back(l)
        return true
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

    /** Several blocks written as Markdown, after [l]. */
    private fun paste(l: Line, text: String) {
        write(l)
        again = true
        var last: String? = null
        act({ focus = last ?: focus }) { last = nb.pasteMarkdown(id, l.id, text) }
    }

    /** What [ids] say as Markdown, or the whole page. */
    fun markdown(ids: Set<String>, then: (String) -> Unit) {
        flush()
        var said = ""
        act({ then(said) }) { said = nb.asMarkdown(id, ids.toList()) }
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
        if (i + by !in lines.indices && l.row.lead == null) return
        // (columns and what goes past them take more than one place: it is seen once it is done)
        if (lines.getOrNull(i + by)?.row?.lead == null && listOf(l, lines.getOrNull(i + by)).none { it == null || it.row.lead != null || it.row.kind == "column_list" }) lines.add(i + by, lines.removeAt(i))
        again = true
        act { nb.shift(id, l.id, by) }
    }

    fun delete(l: Line) {
        l.saving?.cancel()
        val i = lines.indexOf(l)
        lines.remove(l)
        focus = lines.getOrNull(i - 1)?.takeIf { it.row.writable && it.row.lead == l.row.lead }?.id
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

    /** In how many columns [ids] can go. */
    suspend fun fits(ids: Set<String>): List<Int> = withContext(phone.calls) { listOf(2, 3).filter { n -> runCatching { nb.canGroup(id, ids.toList(), n.toUInt()) }.getOrDefault(false) } }

    fun group(ids: Set<String>, n: Int) {
        lines.removeAll { it.id in ids }
        all(ids) { nb.group(id, it, n.toUInt()) }
        chosen = emptySet()
    }

    fun kindAll(ids: Set<String>, kind: String) = lines.filter { it.id in ids && it.row.writable && it.row.task == null }.forEach { kind(it, kind) }

    private fun all(ids: Set<String>, f: (List<String>) -> Unit) {
        flush()
        again = true
        val l = ids.toList()
        act { f(l) }
    }

    /** The order before something was taken with the finger. */
    var was: List<String>? = null

    /** Dropped where it is now in [lines]. */
    fun placed(l: Line) {
        val i = lines.indexOf(l)
        // Below what is shut goes after what it has inside, and what is shut takes its own along.
        val own = if (l.id in folded || l.row.kind == "column_list") lines.toList().let { all -> val at = was?.indexOf(l.id) ?: -1; was.orEmpty().drop(at + 1).takeWhile { w -> all.firstOrNull { it.id == w }?.let { it.row.depth > l.row.depth } == true } } else emptyList()
        val rest = lines.filter { it.id != l.id && it.id !in own }
        val h = hidden(rest) + rest.filter { it.row.lead != null }.map { it.id }
        var j = lines.take(i).count { it.id != l.id && it.id !in own } - 1
        while (j >= 0 && j + 1 < rest.size && rest[j + 1].id in h) j++
        val after = rest.getOrNull(j)?.id
        flush()
        again = true
        act { nb.place(id, l.id, after, own) }
    }

    /** The whole text marked with a colour, or without it if it was that one. */
    fun highlight(l: Line, color: String?) {
        val t = paintAll(l.text, color)
        if (t == l.text) return
        l.put(t, 0)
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

    /** Where something is put, when what asks for it takes the cursor meanwhile. */
    var into: String? = null
    /** The columns and the one of them where it goes, if it is in a column. */
    var column: Pair<String, Int>? = null
    /** The column that asks for something to be put in it. */
    var wants by mutableStateOf<Pair<String, Int>?>(null)

    /** [f] puts a block called `next` after the one with the cursor, or at the end. */
    private fun put(then: (String) -> Unit = {}, stay: Boolean = false, f: (after: String?, next: String) -> Unit) {
        val at = lines.firstOrNull { it.id == into } ?: current
        into = null
        val col = column
        column = null
        val next = UUID.randomUUID().toString()
        val after = at?.id ?: lines.lastOrNull()?.id
        at?.let(::write)
        focus = if (stay) next else null
        again = true
        act({ then(next) }) {
            f(after, next)
            col?.let { (of, i) -> nb.intoColumn(id, of, i.toUInt(), next) }
        }
    }

    fun picture(bytes: ByteArray, name: String) = put { after, next -> nb.addPicture(id, after, bytes, name, next) }

    /** [file], a copy of ours that goes afterwards. */
    fun file(file: File) = put { after, next -> try { nb.addFile(id, after, file.path, next) } finally { file.delete() } }

    /** A web, a card or shown. What a card says of it is asked once, and comes when it comes. */
    fun web(kind: String, url: String) = put({ next ->
        if (kind == "bookmark") scope.launch { withContext(Dispatchers.IO) { runCatching { nb.keepWeb(id, next) } }; reload() }
    }) { after, next -> nb.addWeb(id, after, kind, url, next) }

    /** The picture at an address: it is kept in the notebook, like any other. */
    fun webPicture(url: String) {
        scope.launch {
            try {
                val p = withContext(Dispatchers.IO) { app.folio.core.webPicture(url) }
                picture(p.bytes, p.name)
            } catch (e: Problem) { phone.notice = e.said }
        }
    }

    /** The article at an address, as a page under this one. */
    fun webPage(url: String) {
        phone.notice = tr("editor-blocks-web-saving")
        scope.launch {
            try {
                val made = withContext(Dispatchers.IO) { nb.saveWeb(url, id) }
                phone.notice = null
                phone.look()
                phone.go(Place.Page(made))
            } catch (e: Problem) { phone.notice = e.said }
        }
    }

    fun inside(of: String) = put { after, next -> nb.addPageEmbed(id, after, of, next) }

    /** A page under this one, which is opened to name it. */
    fun child() {
        var made: String? = null
        put({ phone.look(); made?.let { phone.go(Place.Page(it)) } }) { after, next -> made = nb.addChild(id, after, next) }
    }

    // -- what is let go on it with the finger or the mouse

    /** What another app gave, after the block [after]. */
    fun dropped(c: android.content.Context, after: String?, s: Sent, done: () -> Unit) {
        scope.launch {
            val (seen, files) = withContext(Dispatchers.IO) {
                val (a, b) = s.files.partition { c.contentResolver.getType(it)?.startsWith("image/") == true }
                a.mapNotNull { readPicture(c, it) } to b.mapNotNull { Lent.take(c, it) }
            }
            done()
            if (seen.size + files.size < s.files.size) phone.notice = tr("mobile-share-lost")
            flush()
            again = true
            focus = null
            act {
                // Each one after the one before it: in the order they came.
                var last = after
                fun next() = UUID.randomUUID().toString()
                if (s.text.isNotEmpty()) last = nb.pasteMarkdown(id, last, s.text) ?: last
                for ((b, n) in seen) next().let { nb.addPicture(id, last, b, n, it); last = it }
                for (f in files) next().let { try { nb.addFile(id, last, f.path, it) } finally { f.delete() }; last = it }
            }
        }
    }

    /** A page of the tree: a link to it. */
    fun dropPage(after: String?, p: app.folio.core.PageRow) {
        val name = p.title.ifBlank { tr("mobile-untitled") }.replace("[", "").replace("]", "")
        flush()
        again = true
        act { nb.pasteMarkdown(id, after, "[@$name](folio://open/${p.id})") }
    }

    /** Blocks of this same page, in the order they have. */
    fun dropBlocks(after: String, ids: List<String>) {
        val at = lines.indexOfFirst { it.id == after }
        val to = lines.take(at + 1).lastOrNull { it.id !in ids }?.id
        chosen = emptySet()
        flush()
        again = true
        act {
            var last = to
            for (b in ids) { nb.place(id, b, last, emptyList()); last = b }
        }
    }

    /** What is being looked for after a `/` or an `@`, from [from] to the cursor. */
    class Seek(val mark: Char, val from: Int, val ask: String)

    val seek: Seek? get() {
        val l = current?.takeIf { it.row.writable && it.row.kind != "code" && it.state.selection.collapsed } ?: return null
        val t = l.text.take(l.cursor)
        val i = t.lastIndexOfAny(charArrayOf('/', '@'))
        if (i < 0 || i > 0 && !t[i - 1].isWhitespace()) return null
        return Seek(t[i], i, t.substring(i + 1)).takeIf { s -> s.ask.none { it.isWhitespace() } }
    }

    /** The `/word` goes: it was only to look for something. */
    fun drop(s: Seek) {
        val l = current ?: return
        l.put(l.text.removeRange(s.from, l.cursor), s.from)
        save(l)
    }

    /** The source of a drawing. */
    fun source(l: Line, text: String) {
        l.put(text, text.length)
        write(l)
        again = true
    }

    /** Something done inside a block that is more than words, in the order of the rest. */
    fun within(then: () -> Unit = {}, f: Notebook.() -> Unit) {
        again = true
        act(then) { nb.f() }
    }

    /** A block of [kind] after the one with the cursor, or at the end. */
    fun add(kind: String, then: (String) -> Unit = {}) = put(then, kind !in THINGS) { after, next -> nb.add(id, after, kind, "", null, next) }

    /** Below the last block: an empty paragraph to write in. */
    fun tail() {
        if (!writable) return
        val l = lines.lastOrNull()
        if (l != null && l.row.writable && l.row.task == null && l.text.isEmpty()) focus = l.id else {
            focus = null
            into = null
            add("paragraph")
        }
    }

    /** What is selected leads to [to]; with nothing selected, the address itself is written. */
    fun link(l: Line, to: String) {
        val way = to.trim().let { if (it.isEmpty() || ':' in it.substringBefore('/')) it else "https://$it" }.replace(" ", "%20").replace(")", "%29")
        val (a, b) = l.field.selection.min to l.field.selection.max
        if (way.isNotEmpty()) insert(l, "[${l.field.text.substring(a, b).ifEmpty { to.trim() }}]($way)")
    }

    /** [mark] around what is selected, or around the cursor. */
    fun wrap(l: Line, mark: String, end: String = mark) {
        val (a, b) = l.field.selection.min to l.field.selection.max
        val t = l.field.text
        l.field = TextFieldValue(t.substring(0, a) + mark + t.substring(a, b) + end + t.substring(b), TextRange(a + mark.length, b + mark.length))
        save(l)
    }

    /**
     * What is selected in a colour: its letters ([letters]) or what is behind. The one it had already, or none, takes it away.
     * With nothing selected, what is written next.
     */
    fun paint(l: Line, letters: Boolean, color: String?) {
        if (letters && color != null) lastInk = color
        val s = l.field.selection
        val p = paintPart(l.field.text, s.min.toUInt(), s.max.toUInt(), letters, color)
        l.field = TextFieldValue(p.text, TextRange(p.from.toInt(), p.to.toInt()))
        save(l)
    }

    companion object {
        /** The colour of letters used last, that of the shortcut. */
        var lastInk = "red"
        val THINGS = setOf("divider", "toc", "breadcrumb", "canvas", "column_list", "template_button", "table", "kanban", "database", "chart", "drive", "equation", "mermaid")
        val LISTS = setOf("bullet", "numbered", "todo")
        val SHORTCUTS = listOf("### " to "h3", "## " to "h2", "# " to "h1", "- " to "bullet", "* " to "bullet", "1. " to "numbered", "[] " to "todo", "[ ] " to "todo", "> " to "quote")
    }
}
