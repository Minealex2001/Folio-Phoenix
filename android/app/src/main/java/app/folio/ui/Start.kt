package app.folio.ui

import android.content.ClipData
import android.content.ClipDescription
import android.content.Intent
import android.os.PersistableBundle
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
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
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import app.folio.BuildConfig
import app.folio.Phone
import app.folio.Place
import app.folio.core.Locked
import app.folio.core.Next
import app.folio.core.NotebookRow
import app.folio.core.Problem
import app.folio.core.defaultServer
import app.folio.core.tr
import app.folio.core.trWith
import app.folio.Touched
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
    Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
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
private fun Key(key: String) {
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

@Composable
fun Notebooks(phone: Phone) {
    var naming by remember { mutableStateOf(false) }
    var asking by remember { mutableStateOf<NotebookRow?>(null) }
    var bringing by remember { mutableStateOf<String?>(null) }
    val failed = remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { phone.listNotebooks() }

    val screen = LocalActivity.current
    fun open(n: NotebookRow, password: String?, finger: Boolean = false) {
        if (bringing != null) return
        bringing = n.id
        failed.value = null
        phone.call({
            bringing = null
            if (it is Problem.NeedsPassword) asking = n
            else if (it is Problem.WrongSecret) { asking = n; failed.value = it.said }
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
                        else if (n.locked) Glyph("lock", null, size = 16.dp, tint = colors.faint)
                    }
                }
            }
        }
        Spacer(Modifier.height(20.dp))
        Btn(tr("mobile-notebook-new"), Modifier.fillMaxWidth(), "plus", primary = phone.notebooks.isEmpty()) { naming = true }
        if (phone.email == null) {
            Spacer(Modifier.height(10.dp))
            Btn(tr("mobile-welcome-in"), Modifier.fillMaxWidth(), "cloud", primary = false) { phone.go(Place.SignIn) }
        } else TextBtn(tr("cloud-share-paste"), Modifier.align(Alignment.CenterHorizontally).padding(top = 8.dp)) { phone.people.wrong = null; phone.people.pasting = true }
    }
    if (naming) NewNotebook(phone) { naming = false }
    asking?.let { n ->
        var password by remember { mutableStateOf("") }
        val offer = remember { screen != null && phone.finger.can && !(n.quick?.let(phone.finger::has) ?: false) }
        var withFinger by remember { mutableStateOf(false) }
        var byKey by remember { mutableStateOf(false) }
        fun go() {
            if (!byKey) return open(n, password, withFinger)
            if (bringing != null) return
            bringing = n.id
            phone.call({ bringing = null; failed.value = it.said }, { openByKey(n.id, password) }) { bringing = null; phone.opened(it) }
        }
        Sheet({ asking = null; failed.value = null }) {
            Text(n.name, Modifier.padding(bottom = 14.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
            Field(password, tr(if (byKey) "mobile-key" else "mobile-notebook-password"), secret = !byKey, focus = true, error = failed.value != null, onDone = ::go) { password = it; failed.value = null }
            Failed(failed.value)
            if (offer && !byKey) Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(tr("mobile-finger"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
                Toggle(withFinger, tr("mobile-finger")) { withFinger = it }
            }
            Spacer(Modifier.height(18.dp))
            Btn(tr("mobile-open"), Modifier.fillMaxWidth(), busy = bringing != null, enabled = password.isNotEmpty(), onClick = ::go)
            if (n.quick?.let(phone.finger::has) == true) TextBtn(tr("mobile-finger-use"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { asking = null; choose(n) }
            if (n.here) TextBtn(tr(if (byKey) "mobile-use-password" else "mobile-use-key"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { byKey = !byKey; password = ""; failed.value = null }
        }
    }
}

@Composable
fun Lead(icon: String) {
    Glyph(icon, null, tint = colors.muted)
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
