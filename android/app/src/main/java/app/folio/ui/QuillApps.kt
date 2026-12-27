package app.folio.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.AppDoor
import app.folio.core.Problem
import app.folio.core.QuillApp
import app.folio.core.QuillAppAs
import app.folio.core.QuillAppSign
import app.folio.core.QuillLevels
import app.folio.core.QuillMay
import app.folio.core.QuillTool
import app.folio.core.tr
import app.folio.said
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// Tools of other apps for Quill (MCP servers at an address), and how much context a connection uses.

/** How it is, in a word. */
@Composable
private fun state(a: QuillApp) = when {
    a.signsIn -> tr("quillset-extset-needs-signin")
    a.failed -> tr("quillset-extset-error")
    a.said != null -> a.said!!
    a.tools.isEmpty() -> tr("quillset-extset-untested")
    else -> null
}

@Composable
fun QuillAppsScreen(phone: Phone) {
    val n = phone.notebook ?: return
    var all by remember { mutableStateOf<List<QuillApp>?>(null) }
    var adding by remember { mutableStateOf(false) }
    var pasting by remember { mutableStateOf(false) }
    LaunchedEffect(phone.synced.now) { phone.call(f = { n.quillApps() }, then = { all = it }) }
    Screen(tr("quillui-misc-page-external"), phone::goBack) {
        val list = all ?: return@Screen
        Text(tr("mobile-quill-apps-sub"), Modifier.padding(6.dp, 0.dp, 6.dp, 14.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
        if (list.isNotEmpty()) Card {
            list.forEachIndexed { i, a ->
                if (i > 0) Divide()
                Item(a.name, listOfNotNull(a.place, state(a)).joinToString(" · "), { phone.go(Place.QuillApp(a.id)) }, lead = { Lead("puzzle") }) {
                    Toggle(a.on, a.name) { on -> phone.call(f = { n.quillAppUse(a.id, on); n.quillApps() }, then = { all = it }) }
                }
            }
        }
        if (list.isNotEmpty()) Text(tr("mobile-quill-apps-here"), Modifier.padding(6.dp, 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        Row(Modifier.padding(top = 10.dp, bottom = 30.dp), Arrangement.spacedBy(8.dp)) {
            Btn(tr("quillset-extset-add-server"), icon = "plus") { adding = true }
            TextBtn(tr("quillset-extset-paste-config")) { pasting = true }
        }
    }
    if (adding) AppSheet(phone, null, { adding = false }) { id -> adding = false; phone.call(f = { n.quillAppUse(id, true) }, then = { phone.go(Place.QuillApp(id)) }) }
    if (pasting) Sheet({ pasting = false }) {
        var text by remember { mutableStateOf("") }
        var failed by remember { mutableStateOf<String?>(null) }
        SheetTitle(tr("quillset-extset-paste-config"), "«mcpServers» · «servers»")
        Field(text, tr("quillset-extset-paste-config"), lines = 8, error = failed != null) { text = it; failed = null }
        Failed(failed)
        Btn(tr("mobile-quill-apps-add"), Modifier.padding(top = 14.dp).fillMaxWidth(), enabled = text.isNotBlank()) {
            phone.call(failed = { failed = it.said }, f = { val p = quillAppsPaste(text); for (i in p.ids) n.quillAppUse(i, true); p to n.quillApps() }, then = { (p, l) ->
                all = l
                if (p.leftOut > 0u) failed = app.folio.core.trOf("mobile-quill-apps-left-out", mapOf("count" to p.leftOut.toString())) else pasting = false
            })
        }
    }
}

/** One of them: whether it answers, and what may be used of it. */
@Composable
fun QuillAppScreen(phone: Phone, id: String) {
    val n = phone.notebook ?: return
    val scope = rememberCoroutineScope()
    var app by remember { mutableStateOf<QuillApp?>(null) }
    var busy by remember { mutableStateOf(false) }
    var sign by remember { mutableStateOf<QuillAppSign?>(null) }
    var failed by remember { mutableStateOf<String?>(null) }
    var editing by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    var tool by remember { mutableStateOf<QuillTool?>(null) }
    fun read() = phone.call(f = { n.quillApps().firstOrNull { it.id == id } }, then = { app = it })
    // It waits for another machine: not in the row where the rest of the phone waits.
    fun ask() {
        busy = true
        failed = null
        scope.launch { withContext(Dispatchers.IO) { runCatching { phone.core.quillAppTry(id) } }; busy = false; read() }
    }
    fun signIn() {
        busy = true
        failed = null
        scope.launch {
            try {
                val s = withContext(Dispatchers.IO) { phone.core.quillAppSignIn(id) }
                sign = s
                open(phone, s.url())
                val done = withContext(Dispatchers.IO) { s.finish() }
                sign = null
                busy = false
                if (done) ask()
            } catch (e: Problem) {
                sign = null
                busy = false
                failed = e.said
            }
        }
    }
    LaunchedEffect(id) { phone.call(f = { n.quillApps().firstOrNull { it.id == id } }, then = { app = it; if (it != null && it.tools.isEmpty() && !it.signsIn) ask() }) }
    DisposableEffect(id) { onDispose { sign?.stop() } }
    Screen(app?.name.orEmpty(), phone::goBack) {
        val a = app ?: return@Screen
        Card {
            Switch(tr("mobile-quill-apps-use"), null, a.on) { on -> phone.call(f = { n.quillAppUse(id, on) }, then = { read() }) }
            Divide(14.dp)
            Column(Modifier.padding(14.dp).animateContentSize()) {
                Text(a.place, color = colors.strong, style = MaterialTheme.typography.bodyMedium)
                val said = if (sign != null) tr("quillset-extset-finish-signin") else if (busy) tr("quillset-extset-connecting") else if (a.signsIn) tr("quillset-extset-press-signin") else a.said
                if (said != null) Text(said, Modifier.padding(top = 4.dp), if (a.failed && !busy) colors.danger else colors.muted, style = MaterialTheme.typography.labelMedium)
                Failed(failed)
                Row(Modifier.padding(top = 12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    if (sign != null) Btn(tr("quillset-extset-cancel-signin"), primary = false) { sign?.stop() }
                    else if (a.signsIn) Btn(tr("quillset-extset-signin"), busy = busy, onClick = ::signIn)
                    else Btn(tr("quillset-extset-test"), busy = busy, primary = false, onClick = ::ask)
                    TextBtn(tr("quillset-extset-edit")) { editing = true }
                }
            }
        }
        if (a.tools.isNotEmpty()) {
            Heading(tr("quillset-extset-tools"))
            Card {
                a.tools.forEachIndexed { i, t ->
                    if (i > 0) Divide(14.dp)
                    Item(t.label, listOfNotNull(ruleName(t.may), if (t.harms) tr("quillset-extset-can-delete") else if (t.reads) tr("quillset-extset-says-readonly") else null).joinToString(" · "), { tool = t }) {
                        Toggle(t.on, t.label) { on -> phone.call(f = { quillAppTool(id, t.name, on, t.may) }, then = { read() }) }
                    }
                }
            }
        }
        Spacer(Modifier.size(18.dp))
        Card { Item(tr("quillset-extset-remove"), null, { leaving = true }, danger = true, lead = { Glyph("trash-2", null, tint = colors.danger); Spacer(Modifier.size(13.dp)) }) }
        Spacer(Modifier.size(30.dp))
    }
    val a = app ?: return
    if (editing) AppSheet(phone, a, { editing = false }) { editing = false; ask() }
    if (leaving) Sheet({ leaving = false }) { Sure(a.name, tr("mobile-quill-apps-remove"), tr("quillset-extset-remove"), { leaving = false }) { leaving = false; phone.call(f = { quillAppRemove(id) }, then = { phone.goBack() }) } }
    tool?.let { t ->
        Sheet({ tool = null }) {
            SheetTitle(t.label, t.about.ifEmpty { null })
            for (m in listOf(QuillMay.ASK, QuillMay.ALWAYS, QuillMay.NEVER)) Item(ruleName(m), onClick = { tool = null; phone.call(f = { quillAppTool(id, t.name, t.on, m) }, then = { read() }) }) { if (t.may == m) Glyph("check", null, size = 18.dp, tint = colors.accent) }
        }
    }
}

@Composable
private fun ruleName(m: QuillMay) = tr(when (m) { QuillMay.ASK -> "quillset-extset-rule-ask"; QuillMay.ALWAYS -> "quillset-extset-rule-always"; QuillMay.NEVER -> "quillset-extset-rule-never" })

/** Where one is, and how it knows who asks. */
@Composable
private fun AppSheet(phone: Phone, a: QuillApp?, onClose: () -> Unit, onKept: (String) -> Unit) = Sheet(onClose) {
    var name by remember { mutableStateOf(a?.name.orEmpty()) }
    var url by remember { mutableStateOf(a?.url.orEmpty()) }
    var door by remember { mutableStateOf(a?.door ?: AppDoor.OPEN) }
    var header by remember { mutableStateOf(a?.header?.ifEmpty { null } ?: "Authorization") }
    var value by remember { mutableStateOf("") }
    var client by remember { mutableStateOf(a?.client.orEmpty()) }
    var failed by remember { mutableStateOf<String?>(null) }
    val doors = listOf(AppDoor.OPEN, AppDoor.HEADER, AppDoor.SIGN_IN)
    SheetTitle(tr(if (a == null) "quillset-extset-add-server" else "quillset-extset-edit-server"), null)
    Field(url, tr("quillset-extset-address"), hint = tr("quillset-extset-url-ph"), url = true, last = false) { url = it; failed = null }
    Spacer(Modifier.size(12.dp))
    Field(name, tr("quillset-extset-name"), hint = tr("quillset-extset-name-ph")) { name = it }
    Label(tr("quillset-extset-auth"))
    Choose(listOf(tr("quillset-extset-auth-none"), tr("quillset-extset-auth-header"), tr("quillset-extset-auth-browser")), doors.indexOf(door)) { door = doors[it]; failed = null }
    AnimatedVisibility(door == AppDoor.HEADER) {
        Column(Modifier.padding(top = 12.dp)) {
            Field(header, tr("quillset-extset-header-name"), last = false) { header = it }
            Spacer(Modifier.size(12.dp))
            Field(value, tr("quillset-extset-value"), hint = if (a?.kept == true && a.door == AppDoor.HEADER) tr("mobile-quill-key-kept") else "", secret = true) { value = it }
        }
    }
    AnimatedVisibility(door == AppDoor.SIGN_IN) { Column(Modifier.padding(top = 12.dp)) { Field(client, tr("quillset-extset-client-id"), hint = tr("quillset-extset-client-ph")) { client = it } } }
    Failed(failed)
    Btn(tr(if (a == null) "quillset-extset-add-test" else "quillset-extset-save-test"), Modifier.padding(top = 16.dp).fillMaxWidth(), enabled = url.isNotBlank()) {
        phone.call(failed = { failed = it.said }, f = { quillAppSave(a?.id, QuillAppAs(name, url, door, header, value, client)) }, then = onKept)
    }
}

// -- context

/** How much of its context a connection uses; nothing while it is not known. */
@Composable
internal fun Context(phone: Phone, conn: String) {
    var l by remember { mutableStateOf<QuillLevels?>(null) }
    var open by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    // (it asks the provider)
    suspend fun read() { l = withContext(Dispatchers.IO) { runCatching { phone.core.quillLevels(conn) }.getOrNull() } }
    LaunchedEffect(conn) { read() }
    val now = l ?: return
    Column(Modifier.animateContentSize()) {
        Item(tr("quillui-ctx-card-title"), now.levels[now.at.toInt()].let { it.name + " · " + it.size }, { open = !open }) { Glyph(if (open) "chevron-up" else "chevron-down", null, size = 16.dp, tint = colors.faint) }
        if (open) {
            now.levels.forEachIndexed { i, v ->
                Item(v.name + " · " + v.size, v.fits, { l = now.copy(at = i.toUInt()); scope.launch { withContext(Dispatchers.IO) { runCatching { phone.core.setQuillLevel(conn, i.toUInt()) } }; read() } }) { if (i == now.at.toInt()) Glyph("check", null, size = 18.dp, tint = colors.accent) }
            }
            Text(now.cost + " " + now.about, Modifier.padding(14.dp, 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        }
    }
}
