package app.folio.ui

import android.content.ClipData
import android.content.ClipDescription
import android.content.Intent
import android.graphics.BitmapFactory
import android.os.PersistableBundle
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.folio.BuildConfig
import app.folio.Passkeys
import app.folio.Phone
import app.folio.Place
import app.folio.Touched
import app.folio.certificate
import app.folio.core.Locked
import app.folio.core.Next
import app.folio.core.NotebookRow
import app.folio.core.PasskeyIn
import app.folio.core.Problem
import app.folio.core.Shelved
import app.folio.core.defaultServer
import app.folio.core.tr
import app.folio.core.trWith
import app.folio.said
import kotlinx.coroutines.launch

const val SHORTEST = 10
/** Digits of the code that is mailed (`new_code` in crates/cloud-server). */
private const val CODE = 8

@Composable
fun Welcome(phone: Phone) {
    var naming by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Spacer(Modifier.weight(1f))
        Box(Modifier.size(92.dp).clip(RoundedCornerShape(28.dp)).background(colors.surface).border(1.dp, colors.lineStrong, RoundedCornerShape(28.dp)), Alignment.Center) { Glyph("leaf", null, size = 46.dp, tint = colors.accent) }
        Spacer(Modifier.height(22.dp))
        Text("Folio", color = colors.strong, style = MaterialTheme.typography.headlineMedium.copy(fontFamily = serif, fontSize = MaterialTheme.typography.headlineMedium.fontSize * 1.4f))
        Spacer(Modifier.height(8.dp))
        Text(tr("mobile-welcome"), color = colors.second)
        Spacer(Modifier.weight(1.4f))
        Btn(tr("mobile-welcome-in"), Modifier.fillMaxWidth()) { phone.go(Place.SignIn) }
        Spacer(Modifier.height(10.dp))
        Btn(tr("mobile-welcome-alone"), Modifier.fillMaxWidth(), primary = false) { naming = true }
    }
    if (naming) NewNotebook(phone) { naming = false }
}

/** A bar with the way back, and what it is given below. */
@Composable
fun Screen(title: String?, onBack: (() -> Unit)?, scroll: Boolean = true, content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxHeight().middle(if (LocalShape.current == Shape.Phone) Dp.Unspecified else 760.dp).statusBarsPadding().imePadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            if (onBack != null) IconBtn("chevron-left", tr("mobile-back"), onClick = onBack) else Spacer(Modifier.width(14.dp))
            title?.let { Text(it, Modifier.padding(start = 4.dp), colors.strong, style = MaterialTheme.typography.titleLarge) }
        }
        val inside = Modifier.fillMaxSize().then(if (scroll) Modifier.verticalScroll(rememberScrollState()) else Modifier).padding(horizontal = 20.dp).navigationBarsPadding().padding(bottom = 20.dp)
        Column(inside, content = content)
    }
}

private enum class Step { EMAIL, SERVER, CODE, UNLOCK, PASSWORD, KEY }

@Composable
fun SignIn(phone: Phone) {
    val home = remember { defaultServer(!BuildConfig.DEBUG) }
    var step by remember { mutableStateOf(Step.EMAIL) }
    var own by remember { mutableStateOf(false) }
    var address by remember { mutableStateOf("") }
    var server by remember { mutableStateOf(home) }
    var email by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var again by remember { mutableStateOf("") }
    var byKey by remember { mutableStateOf(false) }
    var asking by remember { mutableStateOf(false) }
    if (asking) AskDevices(phone, { asking = false }) { asking = false; secret = ""; phone.signedIn() }
    var print by remember { mutableStateOf("") }
    var key by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }

    fun <T> run(f: app.folio.core.Folio.() -> T, then: (T) -> Unit) {
        if (busy) return
        busy = true
        failed = null
        phone.call({ failed = it.said; busy = false }, f) { busy = false; then(it) }
    }
    fun back() {
        failed = null
        when (step) {
            Step.CODE, Step.SERVER -> step = Step.EMAIL
            Step.KEY -> step = Step.PASSWORD
            else -> phone.goBack()
        }
    }
    // What was typed so far is not lost by a gesture.
    BackHandler(step == Step.CODE || step == Step.SERVER || step == Step.KEY) { back() }

    fun send(at: String) = run({ sendCode(at, email.trim()) }) { server = at; code = ""; step = Step.CODE }
    fun ask() {
        if (!own) send(home)
        else run({ findServer(address) }) {
            server = it.base
            print = it.confirm.orEmpty()
            // A server at home vouches for itself: the person does, comparing the code.
            if (it.confirm != null) step = Step.SERVER else send(it.base)
        }
    }
    fun check() = run({ checkCode(server, email.trim(), code.trim()) }) { step = if (it == Next.CREATE) Step.PASSWORD else Step.UNLOCK }
    val screen = LocalActivity.current
    val mark = remember { screen?.let(::certificate) }
    /** With the passkey, where the server lets this app use them. A server at home has none. */
    var can by remember { mutableStateOf(false) }
    LaunchedEffect(own) { can = false; if (!own && mark != null) phone.call({}, { passkeysWork(home, BuildConfig.APPLICATION_ID, mark) }) { can = it && !own } }
    var leaving by remember { mutableStateOf(false) }
    fun passkey() {
        if (busy || screen == null) return
        busy = true
        failed = null
        val keep = leaving
        phone.call({ failed = it.said; leaving = it is Problem.Deleting; busy = false }, { if (keep) passkeyKeep() else passkeySignIn(home, Passkeys(screen)) }) {
            busy = false
            leaving = false
            if (it == PasskeyIn.OPEN) phone.signedIn() else { server = home; step = Step.UNLOCK }
        }
    }
    var going by remember { mutableStateOf(false) }
    fun unlock(keep: Boolean = false) {
        if (busy) return
        busy = true
        failed = null
        phone.call({ failed = it.said; going = it is Problem.Deleting; busy = false }, { if (keep) keepAccount(); unlock(secret, byKey) }) { busy = false; secret = ""; phone.signedIn() }
    }

    Screen(null, ::back) {
        AnimatedContent(step, label = "step") { s ->
            Column(Modifier.fillMaxWidth()) {
                when (s) {
                    Step.EMAIL -> {
                        Title(tr("mobile-welcome-in"))
                        Field(email, tr("mobile-email"), email = true, focus = true, last = !own, onDone = { if ('@' in email) ask() }) { email = it }
                        Spacer(Modifier.height(16.dp))
                        Text(tr("mobile-server"), color = colors.muted, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(start = 2.dp, bottom = 5.dp))
                        Choose(listOf(tr("mobile-server-folio"), tr("mobile-server-own")), if (own) 1 else 0) { own = it == 1 }
                        if (own) {
                            Spacer(Modifier.height(14.dp))
                            Field(address, tr("mobile-server-address"), url = true, hint = "192.168.1.10", onDone = ::ask) { address = it }
                        }
                        Failed(failed)
                        Spacer(Modifier.height(22.dp))
                        Btn(tr("mobile-continue"), Modifier.fillMaxWidth(), busy = busy, enabled = '@' in email && (!own || address.isNotBlank())) { ask() }
                        AnimatedVisibility(can) { Btn(tr(if (leaving) "mobile-keep-account" else "cloud-acct-use-passkey"), Modifier.fillMaxWidth().padding(top = 10.dp), "fingerprint", primary = false, enabled = !busy) { passkey() } }
                    }
                    Step.SERVER -> {
                        Title(tr("cloud-set-server-confirm"), tr("cloud-set-server-confirm-sub"))
                        Text(print, Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.sunken).padding(18.dp), colors.strong, style = MaterialTheme.typography.titleMedium.copy(fontFamily = mono, textAlign = androidx.compose.ui.text.style.TextAlign.Center))
                        Failed(failed)
                        Spacer(Modifier.height(22.dp))
                        Btn(tr("cloud-set-server-mine"), Modifier.fillMaxWidth(), busy = busy) { send(server) }
                        TextBtn(tr("cloud-set-server-not-mine"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { back() }
                    }
                    Step.CODE -> {
                        Title(tr("mobile-code-title"), email.trim())
                        Field(code, tr("mobile-code"), code = true, focus = true, error = failed != null, onDone = ::check) {
                            code = it.filter(Char::isDigit).take(CODE)
                            failed = null
                            if (code.length == CODE) check()
                        }
                        Failed(failed)
                        Spacer(Modifier.height(22.dp))
                        Btn(tr("mobile-continue"), Modifier.fillMaxWidth(), busy = busy, enabled = code.length == CODE) { check() }
                        TextBtn(tr("mobile-code-again"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { send(server) }
                    }
                    Step.UNLOCK -> {
                        Title(tr(if (byKey) "mobile-key" else "mobile-password"))
                        Field(secret, tr(if (byKey) "mobile-key" else "mobile-password"), secret = !byKey, focus = true, error = failed != null, onDone = { unlock() }) { secret = it; failed = null; going = false }
                        Failed(failed)
                        Spacer(Modifier.height(22.dp))
                        Btn(tr(if (going) "mobile-keep-account" else "mobile-continue"), Modifier.fillMaxWidth(), busy = busy, enabled = secret.isNotBlank()) { unlock(going) }
                        TextBtn(tr(if (byKey) "mobile-use-password" else "mobile-use-key"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { byKey = !byKey; secret = ""; failed = null }
                        TextBtn(tr("cloud-acct-device"), Modifier.align(Alignment.CenterHorizontally)) { asking = true }
                    }
                    Step.PASSWORD -> {
                        Title(tr("mobile-create-title"), tr("mobile-create-sub"))
                        Field(secret, tr("mobile-password"), secret = true, focus = true, last = false) { secret = it }
                        Spacer(Modifier.height(14.dp))
                        Field(again, tr("mobile-password-again"), secret = true) { again = it }
                        val short = secret.length < SHORTEST
                        Failed(if (secret.isNotEmpty() && short) trWith("mobile-password-short", "count", SHORTEST.toString()) else if (again.isNotEmpty() && !secret.startsWith(again)) tr("mobile-password-differ") else null)
                        Spacer(Modifier.height(22.dp))
                        Btn(tr("mobile-continue"), Modifier.fillMaxWidth(), busy = busy, enabled = !short && secret == again) { run({ newRecoveryKey() }) { key = it; step = Step.KEY } }
                    }
                    Step.KEY -> {
                        Title(tr("mobile-key-title"), tr("mobile-key-sub"))
                        Key(key)
                        Failed(failed)
                        Spacer(Modifier.height(22.dp))
                        Btn(tr("mobile-key-saved"), Modifier.fillMaxWidth(), busy = busy) { run({ createAccount(secret, key) }) { secret = ""; again = ""; key = ""; phone.signedIn() } }
                    }
                }
            }
        }
    }
}

/** A recovery key, to copy it or write it down. */
@Composable
fun Key(key: String) {
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboard.current
    var copied by remember { mutableStateOf(false) }
    Text(key, Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.sunken).border(1.dp, colors.lineStrong, RoundedCornerShape(14.dp)).padding(18.dp), colors.strong, style = MaterialTheme.typography.titleMedium.copy(fontFamily = mono))
    TextBtn(tr(if (copied) "mobile-copied" else "mobile-copy"), Modifier.padding(top = 4.dp)) {
        scope.launch {
            val clip = ClipData.newPlainText("Folio", key)
            // Android 13 does not show it on the screen.
            clip.description.extras = PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
            clipboard.setClipEntry(ClipEntry(clip))
            copied = true
        }
    }
}

@Composable
private fun Title(text: String, sub: String? = null) {
    Text(text, Modifier.padding(top = 14.dp), colors.strong, style = MaterialTheme.typography.headlineMedium.copy(fontFamily = serif))
    sub?.let { Text(it, Modifier.padding(top = 6.dp), colors.second, style = MaterialTheme.typography.bodyMedium) }
    Spacer(Modifier.height(24.dp))
}

@Composable
fun Choose(options: List<String>, at: Int, modifier: Modifier = Modifier, onPick: (Int) -> Unit) {
    val shape = RoundedCornerShape(22.dp)
    Row(modifier.fillMaxWidth().clip(shape).border(1.dp, colors.lineStrong, shape)) {
        options.forEachIndexed { i, o ->
            val on = i == at
            val bg by androidx.compose.animation.animateColorAsState(if (on) colors.accentSoft else colors.accentSoft.copy(alpha = 0f), label = "on")
            Box(Modifier.weight(1f).background(bg).selectable(on) { onPick(i) }.height(44.dp), Alignment.Center) {
                Text(o, color = if (on) colors.accentText else colors.second, maxLines = 1, style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}

/** The languages of Folio (`folio_i18n::Lang`), each with its name in itself. */
val LANGUAGES = listOf("es" to "Español", "en" to "English", "ca" to "Català", "eu" to "Euskara", "gl" to "Galego", "pt" to "Português")

/** One of many: they go in as many lines as they need. */
@Composable
fun PickOne(options: List<String>, at: Int, onPick: (Int) -> Unit) = FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) {
    options.forEachIndexed { i, o -> Chip(o, on = i == at) { onPick(i) } }
}

@Composable
fun Notebooks(phone: Phone) {
    var naming by remember { mutableStateOf(false) }
    var importing by remember { mutableStateOf(false) }
    var damaged by remember { mutableStateOf<NotebookRow?>(null) }
    var asking by remember { mutableStateOf<NotebookRow?>(null) }
    var bringing by remember { mutableStateOf<String?>(null) }
    val failed = remember { mutableStateOf<String?>(null) }
    var more by remember { mutableStateOf<NotebookRow?>(null) }
    var trash by remember { mutableStateOf(false) }
    var shelved by remember { mutableStateOf(emptyList<Shelved>()) }
    LaunchedEffect(Unit) { phone.listNotebooks() }
    LaunchedEffect(phone.notebooks) { phone.call({}, { shelved() }) { shelved = it; if (it.isEmpty()) trash = false } }

    val screen = LocalActivity.current
    fun open(n: NotebookRow, password: String?, finger: Boolean = false) {
        if (bringing != null) return
        bringing = n.id
        failed.value = null
        phone.call({
            bringing = null
            if (it is Problem.NeedsPassword) asking = n
            else if (it is Problem.WrongSecret) { asking = n; failed.value = it.said }
            else if (it is Problem.Damaged) damaged = n
            else phone.notice = it.said
        }, { if (n.here) open(n.id, password) else join(n.id, password) }) {
            bringing = null
            phone.opened(it)
            if (finger && screen != null && password != null) phone.fingerOn(screen, it, password)
        }
    }

    val scope = rememberCoroutineScope()
    /** With the finger if it opens with it, if not with its password. */
    fun choose(n: NotebookRow) {
        val key = n.quick?.takeIf { n.here && phone.finger.has(it) }
        if (key == null || screen == null || bringing != null) return open(n, null)
        scope.launch {
            when (val t = phone.finger.open(screen, key, n.name)) {
                is Touched.Yes -> {
                    bringing = n.id
                    phone.call({ bringing = null; failed.value = it.said; asking = n }, { openQuick(n.id, t.secret) }) { bringing = null; phone.opened(it) }
                }
                Touched.No -> asking = n
                Touched.Gone -> { failed.value = tr("mobile-finger-gone"); asking = n }
            }
        }
    }

    Screen(tr("mobile-notebooks"), if (phone.canGoBack) phone::goBack else null) {
        Invitations(phone, true)
        val (here, cloud) = phone.notebooks.partition { it.here }
        for ((title, list) in listOf(tr("mobile-notebook-here") to here, tr("mobile-notebook-cloud") to cloud)) {
            if (list.isEmpty()) continue
            Heading(title)
            Card {
                list.forEachIndexed { i, n ->
                    if (i > 0) Divide()
                    Item(n.name, if (bringing == n.id && !n.here) tr("mobile-notebook-bringing") else null, { choose(n) }, lead = { Lead(if (n.here) "book-open" else "cloud") }) {
                        if (bringing == n.id) CircularProgressIndicator(Modifier.size(18.dp), colors.accent, 2.dp)
                        else {
                            if (n.locked) Glyph("lock", null, size = 16.dp, tint = colors.faint)
                            IconBtn("ellipsis", trWith("mobile-nb-more", "name", n.name)) { more = n }
                        }
                    }
                }
            }
        }
        Spacer(Modifier.height(20.dp))
        Btn(tr("mobile-notebook-new"), Modifier.fillMaxWidth(), "plus", primary = phone.notebooks.isEmpty()) { naming = true }
        Spacer(Modifier.height(10.dp))
        Btn(tr("data-impex-import-title-plain"), Modifier.fillMaxWidth(), "download", primary = false) { importing = true }
        AnimatedVisibility(shelved.isNotEmpty(), Modifier.align(Alignment.CenterHorizontally)) { TextBtn(trOf("mobile-nb-trash", "count" to shelved.size)) { trash = true } }
        if (phone.email == null) {
            Spacer(Modifier.height(10.dp))
            Btn(tr("mobile-welcome-in"), Modifier.fillMaxWidth(), "cloud", primary = false) { phone.go(Place.SignIn) }
        }
        if (phone.email != null || phone.notebook != null) TextBtn(tr("cloud-share-paste"), Modifier.align(Alignment.CenterHorizontally).padding(top = 8.dp)) { phone.people.wrong = null; phone.people.pasting = true }
    }
    if (naming) NewNotebook(phone) { naming = false }
    if (importing) ImportSheet(phone) { importing = false }
    damaged?.let { DamagedSheet(phone, it) { damaged = null; asking = null } }
    more?.let { NotebookMenu(phone, it) { more = null } }
    if (trash) NotebooksTrash(phone, shelved) { trash = false }
    asking?.let { n ->
        var password by remember { mutableStateOf("") }
        val offer = remember { screen != null && phone.finger.can && !(n.quick?.let(phone.finger::has) ?: false) }
        var withFinger by remember { mutableStateOf(false) }
        var byKey by remember { mutableStateOf(false) }
        // With the key, a new password: the one before was forgotten.
        var new by remember { mutableStateOf("") }
        var again by remember { mutableStateOf("") }
        fun go() {
            if (!byKey) return open(n, password, withFinger)
            if (bringing != null || new.length < SHORTEST || new != again) return
            bringing = n.id
            phone.call({ bringing = null; if (it is Problem.Damaged) damaged = n else failed.value = it.said }, { recover(n.id, password, new) }) { bringing = null; phone.opened(it) }
        }
        Sheet({ asking = null; failed.value = null }) {
            Text(n.name, Modifier.padding(bottom = 14.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
            Field(password, tr(if (byKey) "mobile-key" else "mobile-notebook-password"), secret = !byKey, focus = true, error = failed.value != null, onDone = ::go) { password = it; failed.value = null }
            if (byKey) {
                Spacer(Modifier.height(12.dp))
                Field(new, tr("data-security-dlg-new-pw"), secret = true, last = false) { new = it }
                Spacer(Modifier.height(12.dp))
                Field(again, tr("mobile-password-again"), secret = true, onDone = ::go) { again = it }
                Failed(if (new.isNotEmpty() && new.length < SHORTEST) trWith("mobile-password-short", "count", SHORTEST.toString()) else if (again.isNotEmpty() && !new.startsWith(again)) tr("mobile-password-differ") else null)
            }
            Failed(failed.value)
            if (offer && !byKey) Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(tr("mobile-finger"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
                Toggle(withFinger, tr("mobile-finger")) { withFinger = it }
            }
            Spacer(Modifier.height(18.dp))
            Btn(tr("mobile-open"), Modifier.fillMaxWidth(), busy = bringing != null, enabled = password.isNotEmpty() && (!byKey || new.length >= SHORTEST && new == again), onClick = ::go)
            if (n.quick?.let(phone.finger::has) == true) TextBtn(tr("mobile-finger-use"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { asking = null; choose(n) }
            if (n.here) TextBtn(tr(if (byKey) "mobile-use-password" else "mobile-use-key"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { byKey = !byKey; password = ""; failed.value = null }
        }
    }
}

/** What can be done with a notebook of the list, besides opening it. */
private enum class Take { PHONE, CLOUD, LEAVE }

@Composable
private fun NotebookMenu(phone: Phone, n: NotebookRow, onClose: () -> Unit) {
    var take by remember { mutableStateOf<Take?>(null) }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    fun go(t: Take) {
        if (busy || (t == Take.CLOUD && password.isEmpty())) return
        busy = true
        failed = null
        phone.takeAway(n, { failed = it; busy = false }, {
            when (t) {
                Take.PHONE -> removeNotebook(n.id)
                Take.CLOUD -> deleteNotebook(n.id, password)
                Take.LEAVE -> quitNotebook(n.id)
            }
        }, onClose)
    }
    Sheet(onClose) {
        AnimatedContent(take, label = "take") { t ->
            Column(Modifier.fillMaxWidth()) {
                if (t == null) {
                    Text(n.name, Modifier.padding(bottom = 8.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                    if (n.here) Item(tr(if (n.synced) "mobile-nb-off" else "mobile-nb-delete"), tr(if (n.synced) "mobile-nb-off-sub" else "mobile-nb-delete-sub"), { take = Take.PHONE }, !n.synced, { Lead(if (n.synced) "smartphone" else "trash-2") })
                    if (n.synced && phone.email != null) {
                        if (n.guest) Item(tr("mobile-nb-leave"), onClick = { take = Take.LEAVE }, danger = true, lead = { Lead("log-out") })
                        else Item(tr("mobile-nb-cloud"), tr("mobile-nb-cloud-sub"), { take = Take.CLOUD }, true, { Lead("trash-2") })
                    }
                    return@Column
                }
                Text(trWith(when (t) { Take.PHONE -> if (n.synced) "mobile-nb-off-ask" else "mobile-nb-delete-ask"; Take.CLOUD -> "mobile-nb-cloud-ask"; Take.LEAVE -> "mobile-nb-leave-ask" }, "name", n.name), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                Text(tr(when (t) { Take.PHONE -> if (n.synced) "mobile-nb-off-sub" else "mobile-nb-delete-sub"; Take.CLOUD -> "mobile-nb-cloud-lost"; Take.LEAVE -> "mobile-nb-leave-sub" }), Modifier.padding(bottom = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                if (t == Take.CLOUD) Field(password, tr("mobile-password"), secret = true, focus = true, error = failed != null, onDone = { go(t) }) { password = it; failed = null }
                Failed(failed)
                Spacer(Modifier.height(16.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false, enabled = !busy) { take = null; failed = null; password = "" }
                    Btn(tr(when (t) { Take.PHONE -> if (n.synced) "mobile-nb-off-go" else "mobile-nb-delete"; Take.CLOUD -> "mobile-nb-delete"; Take.LEAVE -> "mobile-nb-leave-go" }), Modifier.weight(1f), busy = busy, enabled = t != Take.CLOUD || password.isNotEmpty()) { go(t) }
                }
            }
        }
    }
}

/** The notebooks taken off this phone in the last thirty days. */
@Composable
private fun NotebooksTrash(phone: Phone, all: List<Shelved>, onClose: () -> Unit) {
    var asked by remember { mutableStateOf<Shelved?>(null) }
    val scope = rememberCoroutineScope()
    fun act(f: app.folio.core.Folio.() -> Unit) { asked = null; phone.call(f = f, then = { scope.launch { phone.listNotebooks() } }) }
    Sheet(onClose) {
        AnimatedContent(asked, label = "asked") { s ->
            Column(Modifier.fillMaxWidth()) {
                if (s == null) {
                    Text(tr("data-backup-trash"), Modifier.padding(bottom = 10.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                    Card {
                        all.forEachIndexed { i, n ->
                            if (i > 0) Divide()
                            val left = ((n.goesMs - System.currentTimeMillis()) / 86_400_000).coerceAtLeast(0) + 1
                            Item(n.name, trOf("mobile-nb-goes", "count" to left.toInt()), lead = { Lead("book-open") }) {
                                IconBtn("undo-2", tr("mobile-trash-back")) { act { restoreNotebook(n.id) } }
                                IconBtn("trash-2", tr("mobile-trash-purge")) { asked = n }
                            }
                        }
                    }
                    return@Column
                }
                Text(trWith("data-backup-purge-title", "name", s.name), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                Text(tr("mobile-trash-purge-sub"), Modifier.padding(bottom = 18.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false) { asked = null }
                    Btn(tr("mobile-nb-delete"), Modifier.weight(1f)) { act { purgeNotebook(s.id) } }
                }
            }
        }
    }
}

@Composable
fun Lead(icon: String) {
    Glyph(icon, null, tint = colors.muted)
    Spacer(Modifier.width(13.dp))
}

/** The logo of a service (`crates/ui/assets/services`), as on the desktop; `icon` where there is none. */
@Composable
fun ServiceLead(id: String, icon: String) {
    val assets = LocalContext.current.assets
    val file = if (id == "github" && colors.content.luminance() < .5f) "github-light" else id
    val pic = remember(file) { runCatching { assets.open("services/$file.png").use(BitmapFactory::decodeStream) }.getOrNull()?.asImageBitmap() }
    if (pic == null) return Lead(icon)
    Image(pic, null, Modifier.size(22.dp))
    Spacer(Modifier.width(13.dp))
}

@Composable
private fun NewNotebook(phone: Phone, onClose: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    var locks by remember { mutableStateOf(false) }
    var secret by remember { mutableStateOf("") }
    var again by remember { mutableStateOf("") }
    var made by remember { mutableStateOf<Locked?>(null) }
    val short = secret.length < SHORTEST
    val can = name.isNotBlank() && (!locks || !short && secret == again)
    fun make() {
        if (busy || !can) return
        busy = true
        val wrong = { p: Problem -> failed = p.said; busy = false }
        if (locks) phone.call(wrong, { createLocked(name.trim(), secret) }) { made = it }
        else phone.call(wrong, { createNotebook(name.trim()) }) { onClose(); phone.opened(it) }
    }
    made?.let { m ->
        fun go() { onClose(); phone.opened(m.notebook) }
        return Sheet(::go) {
            Text(tr("mobile-key-title"), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
            Text(tr("mobile-notebook-key-sub"), Modifier.padding(bottom = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
            Key(m.key)
            Spacer(Modifier.height(18.dp))
            Btn(tr("mobile-key-saved"), Modifier.fillMaxWidth(), onClick = ::go)
        }
    }
    Sheet(onClose) {
        Text(tr("mobile-notebook-new"), Modifier.padding(bottom = 14.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Field(name, tr("mobile-notebook-name"), focus = true, last = !locks, onDone = ::make) { name = it }
        Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(tr("mobile-notebook-locks"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
            Toggle(locks, tr("mobile-notebook-locks")) { locks = it }
        }
        AnimatedVisibility(locks) {
            Column {
                Spacer(Modifier.height(12.dp))
                Field(secret, tr("mobile-notebook-password"), secret = true, last = false) { secret = it }
                Spacer(Modifier.height(12.dp))
                Field(again, tr("mobile-password-again"), secret = true, onDone = ::make) { again = it }
                Failed(if (secret.isNotEmpty() && short) trWith("mobile-password-short", "count", SHORTEST.toString()) else if (again.isNotEmpty() && !secret.startsWith(again)) tr("mobile-password-differ") else null)
            }
        }
        Failed(failed)
        Spacer(Modifier.height(18.dp))
        Btn(tr("mobile-welcome-new"), Modifier.fillMaxWidth(), busy = busy, enabled = can) { make() }
    }
}
