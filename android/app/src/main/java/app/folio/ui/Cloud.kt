package app.folio.ui

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.folio.Carry
import app.folio.Lent
import app.folio.Phone
import app.folio.Work
import app.folio.core.CloudAsk
import app.folio.core.CloudClean
import app.folio.core.CloudDevice
import app.folio.core.CloudHelp
import app.folio.core.CloudTaken
import app.folio.core.CloudTakes
import app.folio.core.tr
import app.folio.said
import java.io.File
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What is asked for with the password in hand. */
private sealed interface Wish {
    data object Name : Wish
    data object Email : Wish
    data object Password : Wish
    data object Key : Wish
    data object Take : Wish
    data class Drop(val d: CloudDevice) : Wish
    data class Space(val n: CloudTakes) : Wish
}

/** The account: what it takes, its devices, and what opens it. */
@Composable
fun CloudScreen(phone: Phone) {
    val home = phone.cloudHome
    val takes = phone.cloudTakes
    var failed by remember { mutableStateOf<String?>(null) }
    var read by remember { mutableIntStateOf(0) }
    var wish by remember { mutableStateOf<Wish?>(null) }
    LaunchedEffect(read) {
        phone.call(failed = { failed = it.said }, f = { cloudHome() }, then = { phone.cloudHome = it; failed = null })
        phone.call(failed = {}, f = { cloudSpace() }, then = { phone.cloudTakes = it })
    }
    val more: @Composable () -> Unit = { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
    Screen(tr("mobile-cloud"), phone::goBack) {
        if (home == null) {
            if (failed == null) Text(tr("cloud-yours-looking"), Modifier.padding(6.dp, 18.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
            else { Failed(failed); TextBtn(tr("quillui-inline-retry")) { failed = null; read++ } }
            return@Screen
        }
        Card {
            Item(home.email, tr("cloud-yours-email-title"), { wish = Wish.Email }, lead = { Lead("mail") }) { more() }
            home.name?.let { Divide(); Item(it.ifEmpty { tr("mobile-cloud-name") }, if (it.isEmpty()) null else tr("mobile-cloud-name"), { wish = Wish.Name }, lead = { Lead("user") }) { more() } }
            Divide()
            Item(tr("cloud-set-pop-now"), phone.sync.text.ifEmpty { null }, { phone.call({}, { syncNow() }) }, lead = { Lead("refresh-cw") })
        }
        Heading(tr("cloud-set-space"))
        Card {
            Column(Modifier.padding(16.dp)) {
                Text(trOf("cloud-set-space-of", "used" to home.used, "total" to home.quota), color = colors.strong, style = MaterialTheme.typography.bodyMedium)
                Part(home.part, Modifier.padding(top = 10.dp))
            }
            for (n in takes) { Divide(14.dp); Item(n.name, n.total, { wish = Wish.Space(n) }, lead = { Lead("book-open") }) { more() } }
        }
        Heading(tr("cloud-set-page-devices"))
        Card {
            home.devices.forEachIndexed { i, d ->
                if (i > 0) Divide()
                val sub = if (d.thisOne) tr("mobile-cloud-this-one") else d.seenMs?.let { trOf("cloud-set-seen", "date" to day(it)) }
                Item(d.name.ifEmpty { "—" }, sub, if (d.thisOne) null else ({ wish = Wish.Drop(d) }), lead = { Lead(if (portable(d.name) || d.thisOne) "smartphone" else "laptop") })
            }
        }
        Heading(tr("cloud-set-page-security"))
        Card {
            Item(tr("cloud-set-password"), tr("cloud-set-password-sub"), { wish = Wish.Password }, lead = { Lead("lock") }) { more() }
            Divide()
            Item(tr("cloud-set-recovery-key"), home.keyMs?.let { trOf("cloud-set-created", "date" to day(it)) } ?: tr("cloud-set-key-none"), { wish = Wish.Key }, lead = { Lead("key-round") }) { more() }
        }
        var locked by remember { mutableStateOf(phone.lockedSync()) }
        Spacer(Modifier.height(10.dp))
        Card { Switch(tr("cloud-set-locked-sync"), tr("cloud-set-locked-sync-sub"), locked) { on -> locked = on; phone.call(f = { setCloudLockedSync(on) }) } }
        Heading(tr("cloud-yours-section"))
        Card { Item(tr("cloud-yours-export-title"), tr("cloud-yours-export-row-sub"), { wish = Wish.Take }, lead = { Lead("download") }) { more() } }
        Spacer(Modifier.height(30.dp))
    }
    val over = { wish = null }
    val again: () -> Unit = { wish = null; read++ }
    when (val w = wish) {
        null -> {}
        Wish.Name -> NameSheet(phone, home?.name.orEmpty(), over, again)
        Wish.Email -> EmailSheet(phone, home?.email.orEmpty(), over, again)
        Wish.Password -> PasswordSheet(phone, over)
        Wish.Key -> KeySheet(phone, home?.keyMs != null, over, again)
        Wish.Take -> TakeSheet(phone, over)
        is Wish.Drop -> DropSheet(phone, w.d, over, again)
        is Wish.Space -> SpaceSheet(phone, w.n, over, again)
    }
}

private fun day(ms: Long): String = DateFormat.getDateInstance(DateFormat.LONG).format(Date(ms))

private fun portable(name: String) = listOf("iphone", "android", "pixel", "galaxy").any { it in name.lowercase() }

@Composable
private fun Part(part: Float, modifier: Modifier = Modifier) {
    val p by animateFloatAsState(part, label = "part")
    Box(modifier.fillMaxWidth().height(6.dp).clip(CircleShape).background(colors.chip)) { Box(Modifier.fillMaxWidth(p).fillMaxHeight().clip(CircleShape).background(if (part > .95f) colors.danger else colors.accent)) }
}

@Composable
private fun Head(title: String, sub: String? = null) {
    Text(title, color = colors.strong, style = MaterialTheme.typography.titleLarge)
    if (sub != null) Text(sub, Modifier.padding(top = 6.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
    Spacer(Modifier.height(14.dp))
}

@Composable
private fun NameSheet(phone: Phone, was: String, onClose: () -> Unit, onDone: () -> Unit) {
    var name by remember { mutableStateOf(was) }
    var failed by remember { mutableStateOf<String?>(null) }
    fun go() = phone.call({ failed = it.said }, { setCloudName(name) }) { onDone() }
    Sheet(onClose) {
        Head(tr("mobile-cloud-name"), tr("mobile-cloud-name-sub"))
        Field(name, tr("mobile-cloud-name"), focus = true, onDone = ::go) { name = it }
        Failed(failed)
        Btn(tr("common-save"), Modifier.padding(top = 16.dp).fillMaxWidth(), onClick = ::go)
    }
}

@Composable
private fun EmailSheet(phone: Phone, was: String, onClose: () -> Unit, onDone: () -> Unit) {
    var email by remember { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var code by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    val wrong = { e: app.folio.core.Problem -> failed = e.said; busy = false }
    val done = tr("cloud-yours-email-done")
    fun go() {
        val c = code
        if (busy || '@' !in email || (if (c == null) secret.isEmpty() else c.isBlank())) return
        busy = true
        failed = null
        if (c == null) phone.call(wrong, { cloudNewEmail(secret, email.trim()) }) { busy = false; code = "" }
        else phone.call(wrong, { cloudNewEmailCode(email.trim(), c) }) { phone.readEmail(); phone.notice = done; onDone() }
    }
    Sheet(onClose) {
        AnimatedContent(code == null, label = "email") { first ->
            Column {
                if (first) {
                    Head(tr("cloud-yours-email-title"), trOf("cloud-yours-email-sub", "email" to was))
                    Field(email, tr("cloud-yours-email-new"), email = true, focus = true, last = false) { email = it; failed = null }
                    Spacer(Modifier.height(12.dp))
                    Field(secret, tr("cloud-set-password"), secret = true, error = failed != null, onDone = ::go) { secret = it; failed = null }
                } else {
                    Head(tr("cloud-acct-code-title"), trOf("cloud-acct-code-sub", "email" to email.trim()))
                    Field(code.orEmpty(), tr("cloud-acct-device-code"), code = true, focus = true, error = failed != null, onDone = ::go) { code = it; failed = null }
                }
                Failed(failed)
                Btn(tr("mobile-continue"), Modifier.padding(top = 16.dp).fillMaxWidth(), busy = busy, onClick = ::go)
            }
        }
    }
}

@Composable
private fun PasswordSheet(phone: Phone, onClose: () -> Unit) {
    var old by remember { mutableStateOf("") }
    var new by remember { mutableStateOf("") }
    var again by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    val can = old.isNotEmpty() && new.length >= SHORTEST && new == again && new != old
    val done = tr("cloud-acct-changed")
    fun go() {
        if (!can || busy) return
        busy = true
        failed = null
        phone.call({ failed = it.said; busy = false }, { cloudChangePassword(old, new) }) { phone.notice = done; onClose() }
    }
    Sheet(onClose) {
        Head(tr("cloud-acct-change-title"), tr("cloud-acct-change-sub"))
        Field(old, tr("cloud-acct-change-current"), secret = true, focus = true, last = false, error = failed != null) { old = it; failed = null }
        Spacer(Modifier.height(12.dp))
        Field(new, tr("cloud-acct-change-new"), secret = true, last = false) { new = it }
        Spacer(Modifier.height(12.dp))
        Field(again, tr("cloud-acct-pw-repeat"), secret = true, onDone = ::go) { again = it }
        Failed(failed ?: if (new.isNotEmpty() && new.length < SHORTEST) trOf("mobile-password-short", "count" to SHORTEST) else if (new.isNotEmpty() && new == old) tr("cloud-acct-change-same") else if (again.isNotEmpty() && !new.startsWith(again)) tr("mobile-password-differ") else null)
        Btn(tr("cloud-acct-save-pw"), Modifier.padding(top = 16.dp).fillMaxWidth(), busy = busy, enabled = can, onClick = ::go)
    }
}

/** The password, and what goes on with it. */
@Composable
private fun Proven(phone: Phone, go: String, danger: Boolean = false, f: app.folio.core.Folio.(String) -> Unit, then: () -> Unit) {
    var secret by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    fun start() {
        if (busy || secret.isEmpty()) return
        busy = true
        failed = null
        phone.call({ failed = it.said; busy = false }, { f(secret) }) { then() }
    }
    Field(secret, tr("cloud-set-password"), secret = true, focus = true, error = failed != null, onDone = ::start) { secret = it; failed = null }
    Failed(failed)
    Btn(go, Modifier.padding(top = 16.dp).fillMaxWidth(), if (danger) "trash-2" else null, busy = busy, enabled = secret.isNotEmpty(), onClick = ::start)
}

@Composable
private fun KeySheet(phone: Phone, had: Boolean, onClose: () -> Unit, onDone: () -> Unit) {
    var key by remember { mutableStateOf<String?>(null) }
    Sheet({ if (key == null) onClose() else onDone() }) {
        AnimatedContent(key, label = "key") { k ->
            Column {
                if (k != null) {
                    Head(tr("cloud-acct-key-title"), tr("cloud-acct-key-sub"))
                    Key(k)
                    Text(tr("cloud-acct-key-note"), Modifier.padding(top = 12.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
                    Btn(tr("cloud-acct-key-saved"), Modifier.padding(top = 16.dp).fillMaxWidth(), onClick = onDone)
                } else {
                    Head(tr("cloud-acct-newkey-title"), if (had) tr("cloud-acct-newkey-sub") else null)
                    var made = ""
                    Proven(phone, tr("cloud-acct-newkey-go"), f = { made = cloudNewKey(it) }) { key = made }
                }
            }
        }
    }
}

@Composable
private fun DropSheet(phone: Phone, d: CloudDevice, onClose: () -> Unit, onDone: () -> Unit) = Sheet(onClose) {
    Head(trOf("cloud-set-remove-title", "name" to d.name), tr("cloud-set-remove-device-sub"))
    Proven(phone, tr("common-remove"), true, { cloudRemoveDevice(d.id, it) }, onDone)
}

/** What one notebook takes, and what can go. */
@Composable
private fun SpaceSheet(phone: Phone, n: CloudTakes, onClose: () -> Unit, onDone: () -> Unit) {
    var sure by remember { mutableStateOf<CloudClean?>(null) }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    fun clean(w: CloudClean) {
        if (busy) return
        busy = true
        failed = null
        phone.call({ failed = it.said; busy = false }, { cloudClean(n.id, w) }) { onDone() }
    }
    Sheet(onClose) {
        AnimatedContent(sure, label = "clean") { s ->
            Column {
                if (s != null) {
                    val audio = s == CloudClean.AUDIO
                    Head(tr(if (audio) "cloud-space-audio-title" else "cloud-space-history-title"), tr(if (audio) "cloud-space-audio-sub" else "mobile-cloud-history-sub"))
                    Failed(failed)
                    Btn(tr(if (audio) "common-remove" else "cloud-space-empty-go"), Modifier.fillMaxWidth(), "trash-2", busy = busy) { clean(s) }
                    return@Column
                }
                Head(n.name, n.total)
                @Composable fun row(name: String, size: String?, go: String? = null, f: () -> Unit = {}) {
                    if (size != null) Row(Modifier.fillMaxWidth().heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(name, color = colors.text, style = MaterialTheme.typography.bodyMedium)
                            Text(size, color = colors.muted, style = MaterialTheme.typography.labelMedium)
                        }
                        if (go != null) TextBtn(go, onClick = f)
                    }
                }
                row(tr("cloud-space-pages"), n.pages)
                row(tr("cloud-space-files"), n.unused?.let { trOf("cloud-space-unused", "size" to n.files.orEmpty(), "unused" to it) } ?: n.files, n.unused?.let { trOf("cloud-space-free", "size" to it) }) { clean(CloudClean.UNUSED) }
                row(tr("cloud-space-audio"), n.audio?.let { if (n.open) it else trOf("mobile-cloud-audio-open", "size" to it) }, if (n.open) tr("cloud-space-audio-remove") else null) { sure = CloudClean.AUDIO }
                row(tr("cloud-space-history"), n.history, tr("cloud-space-empty")) { sure = CloudClean.HISTORY }
                row(tr("cloud-space-copies"), n.copies)
                Failed(failed)
            }
        }
    }
}

@Composable
private fun TakeSheet(phone: Phone, onClose: () -> Unit) {
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    val work = remember { Work(phone) }
    var done by remember { mutableStateOf<CloudTaken?>(null) }
    var failed by remember { mutableStateOf<String?>(null) }
    val kept = tr("mobile-export-kept")
    val lost = tr("mobile-export-lost")
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { to: Uri? ->
        val f = done?.file
        if (to != null && f != null) scope.launch { phone.notice = if (withContext(Dispatchers.IO) { Carry.save(c, File(f), to) }) kept else lost; onClose() }
    }
    Sheet({ work.stop(); onClose() }) {
        AnimatedContent(done, label = "take") { d ->
            Column {
                if (d != null) {
                    Head(tr("cloud-yours-export-done"), if (d.missing.isEmpty()) null else trOf("mobile-cloud-take-missing", "names" to d.missing.joinToString(", ") { "«$it»" }))
                    val f = File(d.file)
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Btn(tr("mobile-file-share"), Modifier.weight(1f), "share-2", primary = false) { Lent.show(c, f, true) }
                        Btn(tr("mobile-save"), Modifier.weight(1f), "download") { save.launch(f.name) }
                    }
                    return@Column
                }
                Head(tr("cloud-yours-export-title"), tr("mobile-cloud-take-sub"))
                Failed(failed)
                if (work.busy) Working(tr("data-impex-exporting"), work)
                else Btn(tr("cloud-yours-export-title"), Modifier.fillMaxWidth(), "download") { failed = null; work.go({ failed = it }, { job -> cloudTake(Lent.out(c, "x").parentFile!!.path, job) }) { done = it } }
            }
        }
    }
}

/** Another device asks for the keys: a code to write in it. */
@Composable
fun HelpSheet(phone: Phone) {
    val g = phone.guest ?: return
    var help by remember(g.link) { mutableStateOf<CloudHelp?>(null) }
    var failed by remember(g.link) { mutableStateOf<String?>(null) }
    var left by remember(g.link) { mutableIntStateOf(0) }
    val done = tr("cloud-acct-help-done")
    LaunchedEffect(help) {
        val h = help ?: return@LaunchedEffect
        launch { left = h.seconds().toInt(); while (left > 0) { delay(1000); left-- } }
        try {
            if (withContext(Dispatchers.IO) { h.awaitDevice() }) phone.notice = done
            phone.guest = null
        } catch (e: app.folio.core.Problem) {
            failed = e.said
            help = null
        }
    }
    fun away() {
        val h = help
        if (h != null) h.cancel() else phone.call({}, { cloudRefuse(g.link) })
        phone.guest = null
    }
    Sheet(::away) {
        AnimatedContent(help, label = "help") { h ->
            Column(Modifier.fillMaxWidth()) {
                if (h == null) {
                    Head(tr(if (failed != null) "cloud-acct-help-over" else "cloud-acct-help-toast"), g.name.ifEmpty { null })
                    Failed(failed)
                    if (failed == null) Btn(tr("cloud-acct-help-show"), Modifier.fillMaxWidth()) { phone.call({ failed = it.said }, { cloudHelp(g.link) }) { help = it } }
                    return@Column
                }
                Head(tr("cloud-acct-help-toast"), tr("cloud-acct-help-sub"))
                Text(h.code(), Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(colors.sunken).padding(vertical = 22.dp), colors.strong, textAlign = TextAlign.Center, style = MaterialTheme.typography.headlineMedium.copy(fontFamily = FontFamily.Monospace))
                Text(trOf("cloud-acct-help-left", "time" to "%d:%02d".format(left / 60, left % 60)), Modifier.padding(top = 10.dp).align(Alignment.CenterHorizontally), colors.faint, style = MaterialTheme.typography.labelMedium)
                TextBtn(tr("mobile-cancel"), Modifier.padding(top = 6.dp).align(Alignment.CenterHorizontally), ::away)
            }
        }
    }
}

/** Instead of the password: another device with the session shows a code to write here. */
@Composable
fun AskDevices(phone: Phone, onClose: () -> Unit, onIn: () -> Unit) {
    var round by remember { mutableIntStateOf(0) }
    var ask by remember { mutableStateOf<CloudAsk?>(null) }
    var shown by remember { mutableStateOf(false) }
    var code by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(round) {
        ask = null
        shown = false
        code = ""
        phone.call({ failed = it.said }, { askDevices() }) { ask = it }
    }
    LaunchedEffect(ask) {
        val a = ask ?: return@LaunchedEffect
        try {
            withContext(Dispatchers.IO) { a.awaitCode() }
            shown = true
        } catch (e: app.folio.core.Problem) {
            failed = e.said
        }
    }
    fun go() {
        val a = ask
        if (busy || a == null || code.isBlank()) return
        busy = true
        failed = null
        phone.call({ failed = it.said; busy = false }, { a.enter(code) }) { onIn() }
    }
    Sheet(onClose) {
        Head(tr("cloud-acct-device"), tr("cloud-acct-device-sub"))
        AnimatedContent(shown, label = "ask") { s ->
            Column {
                Text(tr(if (s) "cloud-acct-device-shown" else "cloud-acct-device-waiting"), Modifier.padding(bottom = 12.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
                if (s) {
                    Field(code, tr("cloud-acct-device-code"), focus = true, error = failed != null, onDone = ::go) { code = it; failed = null }
                    Btn(tr("mobile-continue"), Modifier.padding(top = 16.dp).fillMaxWidth(), busy = busy, enabled = code.isNotBlank(), onClick = ::go)
                }
            }
        }
        Failed(failed)
        if (failed != null) TextBtn(tr("cloud-acct-device-again"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { failed = null; round++ }
    }
}
