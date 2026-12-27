package app.folio.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.CalAccount
import app.folio.core.CalClash
import app.folio.core.CalEvery
import app.folio.core.CalFound
import app.folio.core.CalHealth
import app.folio.core.CalKind
import app.folio.core.CalLook
import app.folio.core.CalOffer
import app.folio.core.CalPart
import app.folio.core.CalSign
import app.folio.core.CalSigned
import app.folio.core.CalSub
import app.folio.core.calendarColors
import app.folio.core.tr
import kotlinx.coroutines.launch

// Calendars of accounts (iCloud, CalDAV, Microsoft, Google) and at a web address: the same as «Integraciones» of a computer.

private const val APPLE = "https://account.apple.com/account/manage"

private fun iconOf(kind: String) = when (kind) { "icloud" -> "cloud"; "caldav" -> "server"; else -> "calendar" }

@Composable
private fun Dot(color: String) = Box(Modifier.width(26.dp)) { Box(Modifier.size(12.dp).clip(CircleShape).background(colorOf(color))) }

@Composable
private fun Say(health: CalHealth, line: String, error: String?) = Text(
    listOfNotNull(line, error).joinToString(" · "), color = when (health) { CalHealth.FAILED -> colors.danger; CalHealth.SIGN_IN -> colors.warning; else -> colors.muted },
    style = MaterialTheme.typography.bodySmall,
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun Colors(now: String, onPick: (String) -> Unit) = FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
    for ((i, k) in calendarColors().withIndex()) {
        val say = tr("mobile-canvas-color") + " " + (i + 1)
        Box(Modifier.size(42.dp).clip(CircleShape).border(2.dp, if (k == now) colorOf(k) else Color.Transparent, CircleShape).clickable { onPick(k) }.semantics { contentDescription = say; selected = k == now }, Alignment.Center) { Box(Modifier.size(28.dp).clip(CircleShape).background(colorOf(k))) }
    }
}

@Composable
private fun Every(all: List<CalEvery>, now: UInt, onPick: (UInt) -> Unit) = PickOne(all.map { it.name }, all.indexOfFirst { it.minutes == now }) { onPick(all[it].minutes) }

/** Those there are, and what can be connected. */
@Composable
fun CalLinksScreen(phone: Phone) {
    val far = phone.linked
    val n = phone.notebook ?: return
    var adding by remember { mutableStateOf<CalKind?>(null) }
    var subscribing by remember { mutableStateOf(false) }
    var sub by remember { mutableStateOf<CalSub?>(null) }
    var may by remember { mutableStateOf(true) }
    LaunchedEffect(n, phone.synced.now) { far.look(); phone.call({}, { n.calMayLink() }) { may = it } }
    Screen(tr("cal-connect-connect-title"), phone::goBack) {
        val l = far.links ?: return@Screen
        Text(tr("cal-integ-per-notebook"), Modifier.padding(6.dp, 0.dp, 6.dp, 10.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
        if (l.accounts.isNotEmpty()) {
            Heading(tr("cal-connect-accounts-header"))
            Card {
                l.accounts.forEachIndexed { i, a ->
                    if (i > 0) Divide()
                    Item(a.name, a.kindName + " · " + a.line, { phone.go(Place.CalAccount(a.id)) }, lead = { ServiceLead(a.kind, iconOf(a.kind)) }) {
                        if (a.health == CalHealth.SIGN_IN || a.health == CalHealth.FAILED) Glyph("triangle-alert", null, size = 16.dp, tint = if (a.health == CalHealth.FAILED) colors.danger else colors.warning)
                        Glyph("chevron-right", null, size = 16.dp, tint = colors.faint)
                    }
                }
            }
        }
        if (l.subs.isNotEmpty()) {
            Heading(tr("cal-connect-ics-title"))
            Card {
                l.subs.forEachIndexed { i, s ->
                    if (i > 0) Divide()
                    Item(s.name, s.line, { sub = s }, lead = { Dot(s.color) }) { Toggle(s.shown, s.name) { on -> phone.call(f = { n.showCalendar(s.id, on) }) { phone.look(); far.look() } } }
                }
            }
        }
        if (l.accounts.isNotEmpty() || l.subs.isNotEmpty()) Btn(tr("cal-acct-sync-now"), Modifier.padding(top = 12.dp), "refresh-cw", primary = false, busy = far.busy > 0) { far.ask() }
        if (may) {
            Heading(tr("cal-acct-connect"))
            Card {
                for (k in l.kinds) { Item(k.name, k.note, { adding = k }, lead = { ServiceLead(k.id, iconOf(k.id)) }) { Glyph("plus", null, size = 16.dp, tint = colors.faint) }; Divide() }
                Item(tr("cal-integ-ics"), tr("cal-integ-ics-desc"), { subscribing = true }, lead = { Lead("link") }) { Glyph("plus", null, size = 16.dp, tint = colors.faint) }
            }
        }
        Spacer(Modifier.size(30.dp))
    }
    adding?.let { k -> SignSheet(phone, k, null, { adding = null }) { id -> adding = null; far.look(); phone.go(Place.CalAccount(id)); far.ask { calReadAccount(id) } } }
    if (subscribing) SubscribeSheet(phone) { subscribing = false }
    sub?.let { s -> SubSheet(phone, s) { sub = null } }
}

/** One account: how it is, its calendars and where new events go. */
@Composable
fun CalAccountScreen(phone: Phone, id: String) {
    val far = phone.linked
    val n = phone.notebook ?: return
    var part by remember { mutableStateOf<CalPart?>(null) }
    var into by remember { mutableStateOf(false) }
    var again by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    LaunchedEffect(n, phone.synced.now) { far.look() }
    val l = far.links
    val a = l?.accounts?.firstOrNull { it.id == id }
    Screen(a?.name.orEmpty(), phone::goBack) {
        if (a == null || l == null) return@Screen
        fun set(f: () -> Unit) = phone.call(f = { f() }) { phone.look(); far.look() }
        Card {
            Column(Modifier.padding(14.dp).animateContentSize()) {
                Text(listOfNotNull(a.kindName, a.user.takeIf { it != a.name }).joinToString(" · "), color = colors.strong, style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.size(3.dp))
                if (far.busy > 0) Say(CalHealth.GOOD, tr("cal-acct-syncing"), null) else Say(a.health, a.line, a.error)
                Row(Modifier.padding(top = 12.dp)) {
                    if (a.health == CalHealth.SIGN_IN) Btn(tr("cal-acct-sign-in-again")) { again = true }
                    else Btn(tr("cal-acct-sync-now"), icon = "refresh-cw", primary = false, busy = far.busy > 0) { far.ask { calReadAccount(id) } }
                }
            }
        }
        Heading(tr("cal-integ-calendars"))
        Card {
            a.calendars.forEachIndexed { i, c ->
                if (i > 0) Divide()
                Item(c.name, if (c.writable) null else tr("cal-acct-readonly"), { part = c }, lead = { Dot(c.color) }) { Toggle(c.shown, c.name) { on -> set { n.showCalendar(c.id, on) } } }
            }
        }
        val can = a.calendars.filter { it.writable }
        Heading(tr("mobile-settings"))
        Card {
            if (can.isNotEmpty()) {
                Item(tr("cal-acct-new-events"), can.firstOrNull { it.id == a.into }?.name ?: tr("cal-acct-none"), { into = true }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
                Divide(14.dp)
            }
            a.meets?.let { on ->
                val google = a.kind == "google"
                Switch(tr(if (google) "cal-acct-google-meet" else "cal-acct-teams"), tr(if (google) "cal-acct-google-meet-desc" else "cal-acct-teams-desc"), on) { set { n.calMeets(id, it) } }
                Divide(14.dp)
            }
            Column(Modifier.padding(14.dp, 0.dp, 14.dp, 14.dp)) { Label(tr("cal-acct-sync-every")); Every(l.accountEvery, a.minutes) { set { n.calAccountEvery(id, it) } } }
        }
        Spacer(Modifier.size(18.dp))
        Card { Item(tr("cal-acct-disconnect"), trOf("cal-acct-disconnect-desc", "where" to a.kindName), { leaving = true }, danger = true, lead = { Lead("trash-2") }) }
        Spacer(Modifier.size(30.dp))
    }
    if (a == null || l == null) return
    part?.let { c -> LookSheet(phone, c.id, c.name, c.color, a.minutes, null, trOf("cal-acct-local-only", "where" to a.kindName)) { part = null } }
    if (into) Sheet({ into = false }) {
        SheetTitle(tr("cal-acct-new-events"), tr("cal-acct-new-events-desc"))
        for (c in a.calendars.filter { it.writable }) Item(c.name, onClick = { into = false; phone.call(f = { n.calInto(id, c.id) }) { far.look() } }, lead = { Dot(c.color) }) { if (c.id == a.into) Glyph("check", null, size = 18.dp, tint = colors.accent) }
    }
    if (again) SignSheet(phone, l.kinds.firstOrNull { it.id == a.kind } ?: CalKind(a.kind, a.kindName, "", false), a, { again = false }) { again = false; far.look(); far.ask { calReadAccount(id) } }
    if (leaving) Sheet({ leaving = false }) {
        Sure(tr("cal-acct-disconnect") + " · " + a.name, trOf("cal-acct-disconnect-desc", "where" to a.kindName), tr("cal-acct-disconnect"), { leaving = false }) {
            leaving = false
            phone.call(f = { n.calForget(id) }) { phone.look(); far.look(); phone.goBack() }
        }
    }
}

/** The name and the colour one has here. */
@Composable
private fun LookSheet(phone: Phone, id: String, was: String, color: String, minutes: UInt, every: List<CalEvery>?, note: String?, more: @Composable () -> Unit = {}, onClose: () -> Unit) {
    var name by remember { mutableStateOf(was) }
    var now by remember { mutableStateOf(color) }
    var often by remember { mutableStateOf(minutes) }
    Sheet(onClose) {
        Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
            Field(name, tr("mobile-calendar-name")) { name = it }
            Label(tr("mobile-canvas-color"))
            Colors(now) { now = it }
            if (every != null) { Label(tr("cal-connect-refresh-every")); Every(every, often) { often = it } }
            if (note != null) Text(note, Modifier.padding(top = 14.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
            more()
        }
        Row(Modifier.padding(top = 18.dp), Arrangement.spacedBy(10.dp)) {
            Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false, onClick = onClose)
            Btn(tr("mobile-done"), Modifier.weight(1f), enabled = name.isNotBlank()) {
                onClose()
                phone.notebook?.let { n -> phone.call(f = { n.calChange(id, name, now, often) }) { phone.look(); phone.linked.look() } }
            }
        }
    }
}

@Composable
private fun SubSheet(phone: Phone, s: CalSub, onClose: () -> Unit) {
    val n = phone.notebook ?: return
    var leaving by remember { mutableStateOf(false) }
    LookSheet(phone, s.id, s.name, s.color, s.minutes, phone.linked.links?.subEvery, null, {
        Column(Modifier.padding(top = 14.dp, bottom = 6.dp)) {
            Text(s.address, color = colors.faint, style = MaterialTheme.typography.bodySmall)
            Say(s.health, s.line, s.error)
        }
        Item(tr("cal-connect-refresh-now"), onClick = { onClose(); phone.linked.ask { calReadOne(s.id) } }, lead = { Lead("refresh-cw") })
        Item(tr("cal-connect-remove"), onClick = { leaving = true }, danger = true, lead = { Lead("trash-2") })
    }, onClose)
    if (leaving) Sheet({ leaving = false }) {
        Sure(trOf("cal-connect-confirm-remove", "name" to s.name), "", tr("cal-connect-remove"), { leaving = false }) {
            leaving = false
            onClose()
            phone.call(f = { n.calUnsubscribe(s.id) }) { phone.look(); phone.linked.look() }
        }
    }
}

/** A calendar at an address: it is read first, and then kept. */
@Composable
private fun SubscribeSheet(phone: Phone, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    var url by remember { mutableStateOf("") }
    var look by remember { mutableStateOf<CalLook?>(null) }
    var often by remember { mutableStateOf(60u) }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    fun check() {
        if (busy) return
        busy = true
        failed = null
        scope.launch { look = phone.linked.far({ failed = it }) { calLook(url) }; busy = false }
    }
    Sheet(onClose) {
        SheetTitle(tr("cal-connect-add-by-url"), tr("cal-connect-url-help"))
        Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState()).animateContentSize()) {
            Field(url, tr("cal-connect-ics-name"), hint = tr("cal-connect-url-placeholder"), url = true, focus = true, error = failed != null, onDone = ::check) { url = it; look = null; failed = null }
            Failed(failed)
            look?.let { l ->
                Text(l.events, Modifier.padding(top = 10.dp, bottom = 12.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
                Field(l.name, tr("mobile-calendar-name")) { look = l.copy(name = it) }
                Label(tr("mobile-canvas-color"))
                Colors(l.color) { look = l.copy(color = it) }
                Label(tr("cal-connect-refresh-every"))
                Every(phone.linked.links?.subEvery.orEmpty(), often) { often = it }
            }
        }
        val l = look
        Btn(tr(if (l == null) "cal-connect-check" else "cal-connect-add"), Modifier.padding(top = 16.dp).fillMaxWidth(), busy = busy, enabled = url.isNotBlank()) {
            if (l == null) return@Btn check()
            busy = true
            scope.launch {
                val id = phone.linked.far({ failed = it }) { calSubscribe(l, often) }
                busy = false
                if (id != null) { phone.look(); phone.linked.look(); phone.notice = app.folio.core.trOf("cal-connect-connected", mapOf("name" to l.name)); onClose() }
            }
        }
    }
}

/** Letting Folio into an account, or in again ([was]); then, which of its calendars. */
@Composable
private fun SignSheet(phone: Phone, k: CalKind, was: CalAccount?, onClose: () -> Unit, onDone: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    val c = LocalContext.current
    val copied = tr("cal-acct-admin-copied")
    val far = phone.linked
    val apple = k.id == "icloud"
    val google = k.id == "google"
    var server by remember { mutableStateOf("") }
    var user by remember { mutableStateOf(was?.user.orEmpty()) }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    var sign by remember { mutableStateOf<CalSign?>(null) }
    var admin by remember { mutableStateOf<String?>(null) }
    var found by remember { mutableStateOf<CalFound?>(null) }
    val offers = remember { mutableStateListOf<CalOffer>() }
    var into by remember { mutableStateOf<String?>(null) }
    fun take(f: CalFound) { found = f; offers.clear(); offers += f.offers(); into = f.newEvents() }
    fun go() {
        if (busy) return
        busy = true
        failed = null
        admin = null
        scope.launch {
            if (k.browser) {
                val s = far.far({ failed = it }) { calBrowser(k.id, was?.id) }
                if (s != null) {
                    sign = s
                    open(phone, s.address())
                    when (val r = far.far({ failed = it }) { s.finish() }) {
                        null, CalSigned.Stopped -> {}
                        CalSigned.Again -> onDone(was!!.id)
                        is CalSigned.Admin -> admin = r.address
                        is CalSigned.Found -> take(r.found)
                    }
                    sign = null
                }
            } else if (was != null) far.far({ failed = it }) { calSignInAgain(was.id, password) }?.let { onDone(was.id) }
            else far.far({ failed = it }) { calSignIn(k.id, server, user, password) }?.let(::take)
            busy = false
        }
    }
    DisposableEffect(Unit) { onDispose { sign?.stop() } }
    Sheet(onClose) {
        SheetTitle(if (was != null) trOf("cal-acct-title-reauth", "name" to k.name) else if (found != null) tr("cal-acct-title-pick") else trOf("cal-acct-title-connect", "name" to k.name), if (found != null) found!!.name() else k.note.ifEmpty { null })
        val at = found
        Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState()).animateContentSize()) {
            if (at != null) {
                offers.forEachIndexed { i, o ->
                    Item(o.name, if (o.writable) null else tr("cal-acct-readonly"), lead = { Box(Modifier.clip(RoundedCornerShape(8.dp)).clickable(onClickLabel = tr("mobile-canvas-color")) { val all = calendarColors(); offers[i] = o.copy(color = all[(all.indexOf(o.color) + 1) % all.size]) }) { Dot(o.color) } }) { Toggle(o.shown, o.name) { offers[i] = o.copy(shown = it) } }
                }
                val can = offers.filter { it.writable && it.shown }
                if (can.isNotEmpty()) {
                    Label(tr("cal-acct-new-events"))
                    PickOne(can.map { it.name }, can.indexOfFirst { it.id == into }) { into = can[it].id }
                }
                Failed(failed)
                return@Column
            }
            when {
                k.browser -> {
                    val waits = sign != null
                    Text(
                        if (waits) tr(if (google) "cal-acct-google-browser" else "cal-acct-browser-text")
                        else if (was != null) tr(if (google) "cal-acct-google-reauth" else "cal-acct-ms-reauth") else tr(if (google) "cal-acct-google-intro" else "cal-acct-ms-intro"),
                        color = colors.second, style = MaterialTheme.typography.bodyMedium,
                    )
                    AnimatedVisibility(admin != null) {
                        Column(Modifier.padding(top = 14.dp)) {
                            Text(tr("cal-acct-admin-title"), color = colors.strong, style = MaterialTheme.typography.titleSmall)
                            Text(tr("cal-acct-admin-text"), Modifier.padding(top = 4.dp), colors.second, style = MaterialTheme.typography.bodySmall)
                            TextBtn(tr("cal-acct-admin-copy")) { c.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Folio", admin)); phone.notice = copied }
                        }
                    }
                }
                else -> {
                    if (was != null) Text(tr(if (apple) "cal-acct-reauth-icloud" else "cal-acct-reauth-server"), Modifier.padding(bottom = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                    else {
                        if (!apple) {
                            Field(server, tr("cal-acct-server-address"), hint = tr("cal-acct-server-placeholder"), url = true, focus = true, last = false) { server = it; failed = null }
                            Spacer(Modifier.size(12.dp))
                        }
                        Field(user, tr(if (apple) "cal-acct-apple-id" else "cal-acct-username"), email = apple, focus = apple, last = false) { user = it; failed = null }
                        Spacer(Modifier.size(12.dp))
                    }
                    Field(password, tr(if (apple) "cal-acct-app-password" else "cal-acct-password"), secret = true, focus = was != null, onDone = ::go) { password = it; failed = null }
                    Text(tr(if (apple) "cal-acct-apple-specific" else "cal-acct-two-step"), Modifier.padding(top = 10.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                    if (apple) TextBtn(tr("cal-acct-create-app-password")) { open(phone, APPLE) }
                }
            }
            Failed(failed)
        }
        if (at != null) Btn(tr("cal-acct-ok"), Modifier.padding(top = 16.dp).fillMaxWidth(), busy = busy, enabled = offers.any { it.shown }) {
            busy = true
            val to = into?.takeIf { x -> offers.any { it.id == x && it.shown } } ?: offers.firstOrNull { it.shown && it.writable }?.id
            scope.launch { far.far({ failed = it }) { at.keep(offers.toList(), to) }?.let(onDone); busy = false }
        }
        else if (sign != null) Btn(tr("mobile-cancel"), Modifier.padding(top = 16.dp).fillMaxWidth(), primary = false) { sign?.stop() }
        else Btn(
            tr(if (!k.browser) (if (was != null) "cal-acct-sign-in" else "cal-acct-connect") else if (google) (if (was != null) "cal-acct-google-go-reauth" else "cal-acct-google-go") else if (was != null) "cal-acct-ms-go-reauth" else "cal-acct-ms-go"),
            Modifier.padding(top = 16.dp).fillMaxWidth(), busy = busy, enabled = k.browser || password.isNotEmpty(), onClick = ::go,
        )
    }
}

/** A change that a server did not take, over the calendar. */
@Composable
fun CalClashCard(phone: Phone, c: CalClash, more: Int) {
    var mine by remember(c.id) { mutableStateOf(false) }
    Column(Modifier.padding(10.dp, 8.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.chip).padding(14.dp).animateContentSize()) {
        Row {
            Glyph("triangle-alert", null, Modifier.padding(top = 2.dp), 16.dp, colors.warning)
            Column(Modifier.padding(start = 10.dp)) {
                Text(c.text, color = colors.strong, style = MaterialTheme.typography.bodyMedium)
                if (more > 0) Text(trOf("cal-conflict-more", "n" to more), color = colors.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
        if (mine) Column(Modifier.padding(start = 26.dp, top = 10.dp)) {
            for ((name, text) in listOf(tr("cal-conflict-yours") to c.mine, c.there to c.theirs)) {
                Text(name, color = colors.faint, style = MaterialTheme.typography.labelSmall)
                Text(text, Modifier.padding(bottom = 8.dp), colors.text, style = MaterialTheme.typography.bodyMedium)
            }
            Text(c.note, color = colors.muted, style = MaterialTheme.typography.bodySmall)
        }
        Row(Modifier.padding(top = 10.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Btn(c.again) { phone.linked.settle(c, true) }
            TextBtn(tr(if (mine) "cal-conflict-hide" else "cal-conflict-view-mine")) { mine = !mine }
            Spacer(Modifier.weight(1f))
            IconBtn("x", tr("mobile-close")) { phone.linked.settle(c, false) }
        }
    }
}
