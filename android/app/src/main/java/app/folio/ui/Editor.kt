package app.folio.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import app.folio.Lent
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.PageRow
import app.folio.core.tr
import app.folio.readPicture
import java.io.File
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What can be written here, with the names the desktop gives them. */
val KINDS = listOf(
    Triple("paragraph", "type", "shell-ext-block-paragraph-label"),
    Triple("h1", "heading-1", "shell-ext-block-h1-label"),
    Triple("h2", "heading-2", "shell-ext-block-h2-label"),
    Triple("h3", "heading-3", "shell-ext-block-h3-label"),
    Triple("bullet", "list", "shell-ext-block-bullet-label"),
    Triple("numbered", "list-ordered", "shell-ext-block-numbered-label"),
    Triple("todo", "square-check", "shell-ext-block-todo-label"),
    Triple("quote", "quote", "shell-ext-block-quote-label"),
    Triple("callout", "info", "shell-ext-block-callout-label"),
    Triple("toggle", "chevron-right", "shell-ext-block-toggle-label"),
    Triple("code", "code", "shell-ext-block-code-label"),
)

/** And what is put but not turned into. */
private val MORE = listOf(
    Triple("task", "circle-check", "mobile-new-task"),
    Triple("canvas", "pencil", "mobile-kind-canvas"),
    Triple("image", "image", "mobile-kind-image"),
    Triple("file", "paperclip", "mobile-kind-file"),
    Triple("table", "table", "mobile-kind-table"),
    Triple("kanban", "square-kanban", "mobile-kind-kanban"),
    Triple("database", "layout-grid", "mobile-kind-database"),
    Triple("column_list", "columns-2", "shell-ext-block-column-list-label"),
    Triple("template_button", "layers", "shell-ext-block-template-button-label"),
    Triple("equation", "sigma", "mobile-kind-equation"),
    Triple("mermaid", "git-branch", "mobile-kind-mermaid"),
    Triple("camera", "camera", "mobile-take-photo"),
    Triple("record", "mic", "mobile-record"),
    Triple("divider", "minus", "shell-ext-block-divider-label"),
)

@Composable
fun Kinds(now: String?, onClose: () -> Unit, onPick: (String) -> Unit) = Sheet(onClose) {
    Text(tr("mobile-turn-into"), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
    LazyColumn {
        items(KINDS) { (kind, icon, name) -> Item(tr(name), onClick = { onClose(); onPick(kind) }, lead = { Lead(icon) }) { if (kind == now) Glyph("check", null, size = 18.dp, tint = colors.accent) } }
    }
}

/** Chooses a photograph of the phone (Android shows its own list: Folio sees only the one chosen). */
@Composable
fun photo(onPick: (ByteArray, String) -> Unit): () -> Unit {
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) scope.launch { withContext(Dispatchers.IO) { readPicture(c, uri) }?.let { onPick(it.first, it.second) } }
    }
    return { pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }
}

/** Takes one with the camera of the phone, which leaves it in a file of ours that goes afterwards. */
@Composable
fun camera(phone: Phone, onPick: (ByteArray, String) -> Unit): () -> Unit {
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    val file = File(c.cacheDir, "camera/photo.jpg")
    val uri by remember { lazy { FileProvider.getUriForFile(c, "${c.packageName}.camera", file) } }
    val take = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        scope.launch {
            val r = withContext(Dispatchers.IO) { (if (ok && file.length() > 0) readPicture(c, uri) else null).also { file.delete() } }
            if (r != null) onPick(r.first, LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH.mm.ss")) + ".jpg")
        }
    }
    val none = tr("mobile-no-camera")
    return {
        file.parentFile!!.mkdirs()
        try { take.launch(uri) } catch (_: android.content.ActivityNotFoundException) { phone.notice = none }
    }
}

/** Chooses any file, which is copied to a place of ours. */
@Composable
fun file(phone: Phone, onPick: (File) -> Unit): () -> Unit {
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    val lost = tr("mobile-file-lost")
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) scope.launch { withContext(Dispatchers.IO) { Lent.take(c, uri) }?.let(onPick) ?: run { phone.notice = lost } }
    }
    return { pick.launch(arrayOf("*/*")) }
}

private val LISTS = setOf("bullet", "numbered", "todo", "toggle")

/** The bar over the keyboard: what it has first is what the block being written asks for. */
@Composable
fun Tools(phone: Phone, page: PageState, l: Line, onInsert: () -> Unit, onKind: () -> Unit, onComment: (String, String) -> Unit, onLink: () -> Unit, onMention: () -> Unit) {
    val picture = photo(page::picture)
    var words by remember { mutableStateOf(false) }
    val code = l.row.kind == "code"
    val picked = !l.field.selection.collapsed && !code
    val list = l.row.kind in LISTS
    Column {
        val says = if (picked) "mobile-on-words" else if (list) "mobile-on-list" else if (code) "mobile-on-code" else if (l.row.kind == "task") "mobile-on-task" else null
        AnimatedVisibility(says != null) {
            var last by remember { mutableStateOf(says) }
            if (says != null) last = says
            last?.let { Text(tr(it), Modifier.padding(12.dp, 6.dp).clip(RoundedCornerShape(11.dp)).background(colors.raised).border(1.dp, colors.line, RoundedCornerShape(11.dp)).padding(horizontal = 9.dp, vertical = 4.dp), colors.second, style = MaterialTheme.typography.labelSmall) }
        }
        HorizontalDivider(color = colors.lineStrong)
        AnimatedContent(picked || (words && !code), Modifier.background(colors.raised).navigationBarsPadding(), label = "tools") { marks ->
            Row(Modifier.fillMaxWidth().height(48.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                if (marks) {
                    if (!picked) { IconBtn("chevron-left", tr("mobile-back")) { words = false }; Between() }
                    else if (phone.talks.can) IconBtn("message-square", tr("cloud-talk-comment")) { onComment(l.id, l.field.selection.let { s -> l.field.text.substring(s.min, s.max) }) }
                    IconBtn("bold", tr("mobile-block-bold")) { page.wrap(l, "**") }
                    IconBtn("italic", tr("mobile-block-italic")) { page.wrap(l, "*") }
                    IconBtn("underline", tr("mobile-block-underline")) { page.wrap(l, "<u>", "</u>") }
                    IconBtn("strikethrough", tr("mobile-block-strike")) { page.wrap(l, "~~") }
                    IconBtn("highlighter", tr("mobile-highlight")) { page.wrap(l, "==") }
                    IconBtn("code", tr("mobile-block-code")) { page.wrap(l, "`") }
                    IconBtn("link", tr("editor-blocks-link"), onClick = onLink)
                } else {
                    IconBtn("plus", tr("mobile-insert"), onClick = onInsert)
                    if (!code) IconBtn("type", tr("mobile-format")) { words = true }
                    if (l.row.task == null) IconBtn("refresh-cw", tr("mobile-turn-into"), onClick = onKind)
                    Between()
                    IconBtn("indent-decrease", tr("mobile-block-out"), on = list, enabled = l.row.depth > 0u) { page.indent(l, -1) }
                    IconBtn("indent-increase", tr("mobile-block-in"), on = list) { page.indent(l, 1) }
                    Between()
                    if (!code) IconBtn("at-sign", tr("mobile-mention"), onClick = onMention)
                    IconBtn("image", tr("mobile-kind-image"), onClick = picture)
                    IconBtn("undo-2", tr("mobile-undo"), enabled = page.can.undo || l.text != l.base) { page.undo(false) }
                    IconBtn("redo-2", tr("mobile-redo"), enabled = page.can.redo) { page.undo(true) }
                    IconBtn("trash-2", tr("mobile-block-delete")) { page.delete(l) }
                }
            }
        }
    }
}

@Composable
private fun Between() = Box(Modifier.padding(horizontal = 4.dp).size(1.dp, 22.dp).background(colors.lineStrong))

@Composable
fun InsertSheet(phone: Phone, page: PageState, onClose: () -> Unit) {
    var ask by remember { mutableStateOf("") }
    val picture = photo { b, n -> page.picture(b, n); onClose() }
    val take = camera(phone) { b, n -> page.picture(b, n); onClose() }
    val file = file(phone) { page.file(it); onClose() }
    fun put(kind: String) {
        phone.likes.used(kind)
        if (kind == "record") { onClose(); return phone.newMeeting(page.id) }
        if (kind == "image") return picture()
        if (kind == "camera") return take()
        if (kind == "file") return file()
        onClose()
        page.add(kind) {
            when (kind) {
                "canvas" -> phone.go(Place.Canvas(page.id, it, true))
                "kanban" -> phone.go(Place.Kanban(page.id, it, true))
                "database" -> phone.go(Place.Data(page.id, it, true))
                "equation", "mermaid" -> page.asked = it
            }
        }
    }
    Sheet(onClose) {
        Field(ask, tr("mobile-insert"), hint = tr("mobile-insert-hint")) { ask = it }
        val all = KINDS + MORE
        val seen = all.filter { tr(it.third).contains(ask.trim(), true) }
        val last = phone.likes.kinds.mapNotNull { k -> all.firstOrNull { it.first == k } }
        if (ask.isBlank() && last.isNotEmpty()) {
            Label(tr("mobile-insert-recent"))
            Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(6.dp)) { for ((kind, icon, name) in last) Chip(tr(name), icon) { put(kind) } }
        }
        Label(tr("mobile-choose-all"))
        LazyVerticalGrid(GridCells.Adaptive(76.dp), Modifier.heightIn(max = 420.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(seen, { it.first }) { (kind, icon, name) ->
                Column(Modifier.animateItem().height(76.dp).clip(RoundedCornerShape(12.dp)).background(colors.surface).clickable(role = Role.Button) { put(kind) }.padding(4.dp), Arrangement.Center, Alignment.CenterHorizontally) {
                    Glyph(icon, null, size = 20.dp, tint = colors.text)
                    Text(tr(name), Modifier.padding(top = 7.dp), colors.second, textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall)
                }
            }
        }
    }
}

/** What can say the same in two places, besides the text (`sync_block` in `crates/mobile/src/more.rs`). */
private val TWINS = setOf("image", "table", "divider", "equation", "mermaid", "bookmark", "file", "audio", "video", "embed")

/** Where the words chosen lead. */
@Composable
fun LinkSheet(onClose: () -> Unit, onDone: (String) -> Unit) = Sheet(onClose) {
    var to by remember { mutableStateOf("") }
    val go = { if (to.isNotBlank()) { onDone(to); onClose() } }
    Field(to, tr("editor-blocks-address"), hint = "https://", url = true, focus = true, onDone = go) { to = it }
    Btn(tr("mobile-canvas-add"), Modifier.fillMaxWidth().padding(top = 14.dp), enabled = to.isNotBlank(), onClick = go)
}

/** The colour of the words of a block, what is behind them and how big they are. It stays open: the block shows it. */
@Composable
private fun LookOf(page: PageState, l: Line, onClose: () -> Unit) = Sheet(onClose) {
    val r = l.row
    fun put(tint: String? = r.tint, ground: String? = r.ground, scale: Float = r.scale) = page.within { blockLook(page.id, l.id, tint, ground, scale) }
    @Composable fun dot(on: Boolean, name: String, fill: Color, words: Color, onClick: () -> Unit) {
        val say = tr("editor-blocks-$name")
        Box(Modifier.size(44.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onClick).semantics { contentDescription = say }, Alignment.Center) {
            Box(Modifier.size(34.dp).clip(CircleShape).background(fill).border(2.dp, if (on) colors.accent else colors.lineStrong, CircleShape), Alignment.Center) { Text("A", color = words, style = MaterialTheme.typography.labelMedium) }
        }
    }
    Label(tr("editor-blocks-text-color"))
    Row { dot(r.tint == null, "default", colors.surface, colors.text) { put(tint = null) }; for (k in listOf("subtle", "primary", "secondary", "tertiary", "error")) dot(r.tint == k, "role-$k", colors.surface, tintOf(k) ?: colors.text) { put(tint = k) } }
    Label(tr("editor-blocks-background"))
    Row { dot(r.ground == null, "no-background", colors.content, colors.text) { put(ground = null) }; for (k in listOf("surface", "primary", "secondary", "tertiary", "error")) dot(r.ground == k, if (k == "surface") "role-neutral" else "role-$k", groundOf(k) ?: colors.chip, colors.text) { put(ground = k) } }
    Label(tr("editor-blocks-size"))
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { for ((n, f) in listOf("S" to .85f, "M" to 1f, "L" to 1.15f, "XL" to 1.3f)) Chip(n, on = kotlin.math.abs(r.scale - f) < .005f) { put(scale = f) } }
    if (r.tint != null || r.ground != null || r.scale != 1f) TextBtn(tr("editor-blocks-reset")) { put(null, null, 1f) }
}

/** What a block held down can be asked for. */
@Composable
fun BlockMenu(phone: Phone, page: PageState, l: Line, onClose: () -> Unit) {
    var into by remember { mutableStateOf(false) }
    var away by remember { mutableStateOf(false) }
    var twin by remember { mutableStateOf(false) }
    var look by remember { mutableStateOf(false) }
    val c = LocalContext.current
    val words = l.row.writable && l.row.task == null
    if (twin) return PagePick(phone, tr("editor-synced-make"), page.id, onClose) { to -> page.flush(); page.within { syncBlock(page.id, l.id, to.id, java.util.UUID.randomUUID().toString()) } }
    if (look) return LookOf(page, l, onClose)
    if (into) return Kinds(l.row.kind, onClose) { page.kind(l, it) }
    if (away) return PagePick(phone, tr("mobile-move-to"), page.id, onClose) { page.moveTo(setOf(l.id), it.id) }
    DropdownMenu(true, onClose, offset = DpOffset(20.dp, 4.dp), shape = RoundedCornerShape(16.dp), containerColor = colors.raised, border = androidx.compose.foundation.BorderStroke(1.dp, colors.lineStrong)) {
        Column(Modifier.width(236.dp)) {
            if (words) Ask(tr("mobile-turn-into"), "refresh-cw") { into = true }
            if (words && page.writable && l.row.kind != "code") Ask(tr("editor-blocks-menu-appearance"), "palette") { look = true }
            Ask(tr("mobile-move-to"), "move") { away = true }
            Ask(tr("mobile-duplicate"), "copy") { onClose(); page.duplicate(setOf(l.id)) }
            if (l.row.twins == 0u && page.writable && (words || l.row.kind in TWINS)) Ask(tr("editor-synced-make"), "refresh-cw") { twin = true }
            if (l.row.twins > 0u && page.writable) {
                Ask(tr("editor-synced-copy"), "copy") { twin = true }
                Ask(tr("editor-synced-unlink"), "unlink") { onClose(); page.within { unsyncBlock(page.id, l.id) } }
            }
            Ask(tr("mobile-copy-link"), "link") {
                onClose()
                c.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Folio", phone.notebook?.outside(page.id, l.id)))
            }
            if (l.text.isNotBlank()) Ask(tr("mobile-quill-block"), "quill") { onClose(); phone.quill.show("«${l.text.trim()}»\n") }
            Ask(tr("mobile-choose"), "square-check") { onClose(); page.choose(l.id) }
            if (words && l.row.kind != "code") Row(Modifier.padding(12.dp, 8.dp), Arrangement.spacedBy(6.dp)) {
                for ((id, tint) in MARKER) {
                    val say = tr("mobile-highlight") + ": " + tr("mobile-marker-$id")
                    Box(Modifier.size(34.dp).clip(CircleShape).clickable(role = Role.Button) { onClose(); page.highlight(l, id) }.semantics { contentDescription = say }, Alignment.Center) { Box(Modifier.size(22.dp).clip(CircleShape).background(tint)) }
                }
            }
            HorizontalDivider(color = colors.line)
            Ask(tr("mobile-block-delete"), "trash-2", true) { onClose(); page.delete(l); page.focus = null }
        }
    }
}

@Composable
private fun Ask(text: String, icon: String, danger: Boolean = false, onClick: () -> Unit) {
    val c = if (danger) colors.danger else colors.text
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).height(46.dp).padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text, Modifier.weight(1f), c, style = MaterialTheme.typography.bodyMedium)
        Glyph(icon, null, size = 18.dp, tint = if (danger) c else colors.muted)
    }
}

/** What can be done to those chosen. */
@Composable
fun Chosen(page: PageState, onMove: () -> Unit, onKind: () -> Unit) {
    val shape = RoundedCornerShape(26.dp)
    Row(Modifier.navigationBarsPadding().padding(12.dp, 8.dp).fillMaxWidth().shadow(10.dp, shape).clip(shape).background(colors.raised).border(1.dp, colors.lineStrong, shape).padding(horizontal = 6.dp), Arrangement.SpaceEvenly) {
        @Composable fun act(icon: String, name: String, danger: Boolean = false, f: () -> Unit) {
            val c = if (danger) colors.danger else colors.second
            Column(Modifier.weight(1f).clip(RoundedCornerShape(16.dp)).clickable(role = Role.Button, onClick = f).padding(vertical = 10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Glyph(icon, null, size = 20.dp, tint = c)
                Text(tr(name), Modifier.padding(top = 4.dp), c, maxLines = 1, style = MaterialTheme.typography.labelSmall)
            }
        }
        act("move", "mobile-move", f = onMove)
        act("refresh-cw", "mobile-turn", f = onKind)
        act("copy", "mobile-duplicate") { page.duplicate(page.chosen); page.chosen = emptySet() }
        act("trash-2", "mobile-delete", true) { page.deleteAll(page.chosen) }
    }
}

/** A page of the notebook, to go or to name. */
@Composable
fun PagePick(phone: Phone, title: String, but: String?, onClose: () -> Unit, holds: Boolean = false, onPick: (PageRow) -> Unit) {
    // What holds pages, for another page: not itself nor what hangs from it. For a block or a mention, only pages.
    val out = HashSet<String>()
    if (holds) for (p in phone.tree) if (p.id == but || p.parent in out) out += p.id
    var ask by remember { mutableStateOf("") }
    Sheet(onClose) {
        Field(ask, title, hint = tr("mobile-search"), focus = true) { ask = it }
        Spacer(Modifier.height(8.dp))
        val seen = phone.tree.filter { it.id != but && (if (holds) it.id !in out else !it.section && !it.folder) && it.title.contains(ask.trim(), true) }
        LazyColumn(Modifier.heightIn(max = 420.dp)) {
            if (seen.isEmpty()) item { Text(tr("mobile-search-none"), Modifier.padding(8.dp, 16.dp), colors.faint) }
            items(seen, { it.id }) { p -> Item(p.title.ifBlank { tr("mobile-untitled") }, phone.tree.firstOrNull { it.id == p.parent }?.title, { onClose(); onPick(p) }, lead = { PageIcon(p.icon, folder = p.folder); Spacer(Modifier.width(10.dp)) }) }
        }
    }
}
