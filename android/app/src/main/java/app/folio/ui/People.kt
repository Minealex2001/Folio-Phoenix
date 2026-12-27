package app.folio.ui

import android.content.ClipData
import android.util.Patterns
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.Face
import app.folio.core.Invited
import app.folio.core.Part
import app.folio.core.Person
import app.folio.core.Sent
import app.folio.core.tr
import app.folio.core.trWith
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The colour of a person of the notebook, by its order in it: those of the desktop. */
@Composable
internal fun personColor(i: Int): Color {
    val all = Colors.accents(colors.content.red < .5f)
    return listOf(all.getValue("violet"), colors.info, colors.warning, colors.accent, colors.danger)[i % 5]
}

@Composable
fun Avatar(name: String, color: Int, size: Dp = 32.dp) {
    val c = personColor(color)
    Box(Modifier.size(size).clip(CircleShape).background(c), Alignment.Center) {
        Text(name.take(1).uppercase(), color = if (c.red * .3f + c.green * .59f + c.blue * .11f > .6f) Color(0xFF1B1D1A) else Color.White, style = MaterialTheme.typography.labelMedium)
    }
}

/** Who else has the notebook open now. */
@Composable
fun Faces(phone: Phone, all: List<Face> = phone.people.faces) {
    AnimatedVisibility(all.isNotEmpty()) {
        var last by remember { mutableStateOf(all) }
        if (all.isNotEmpty()) last = all
        val say = trWith("mobile-share-here", "names", last.joinToString { it.name })
        Row(Modifier.clip(CircleShape).clickable(role = Role.Button) { phone.people.show() }.heightIn(min = 44.dp).padding(horizontal = 4.dp).semantics { contentDescription = say }, Arrangement.spacedBy((-8).dp), Alignment.CenterVertically) {
            for (f in last.take(3)) Box(Modifier.clip(CircleShape).background(colors.content).padding(2.dp)) { Avatar(f.name, f.color.toInt(), 26.dp) }
            if (last.size > 3) Text("+${last.size - 3}", Modifier.padding(start = 12.dp), colors.muted, style = MaterialTheme.typography.labelSmall)
        }
    }
}

/** An invitation nobody has answered, where it is seen. */
@Composable
fun Invitations(phone: Phone, heading: Boolean) {
    CrewInvitations(phone, heading)
    val all = phone.people.invitations
    if (all.isEmpty()) return
    if (heading) Heading(tr("mobile-share-invitations")) else Spacer(Modifier.height(14.dp))
    Card(Modifier.animateContentSize()) {
        all.forEachIndexed { i, v ->
            if (i > 0) Divide()
            Item(v.name, if (v.waiting) trWith("mobile-share-waiting", "who", v.who) else trOf("mobile-share-by", "who" to v.who), { phone.people.answer(v) }, lead = { Lead("mail") }) {
                if (v.waiting) CircularProgressIndicator(Modifier.size(16.dp), colors.muted, 2.dp)
                else Text(tr("cloud-share-see"), color = colors.accentText, style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}

private fun say(p: Part) = tr(when (p) { Part.OWNER -> "cloud-share-owner"; Part.EDITOR -> "cloud-share-edit"; Part.READER -> "cloud-share-read" })

/** What is being done with one of the list. */
private sealed interface One {
    data class Who(val p: Person, val color: Int) : One
    data class Check(val p: Person) : One
    data class Remove(val p: Person) : One
    data class Give(val p: Person) : One
    data class Invite(val s: Sent) : One
    data object Leave : One
}

@Composable
fun PeopleSheets(phone: Phone) {
    val people = phone.people
    if (people.open) Sheet(people::close) { ShareBody(phone) }
    if (people.pasting) Sheet({ people.pasting = false }) { Paste(phone) }
    phone.crews.answering?.let { i -> Sheet({ phone.crews.answering = null }) { AnswerCrew(phone, i) } }
    people.answering?.let { i -> Sheet({ people.answering = null }) { Answer(phone, i) } }
}

@Composable
internal fun SheetTitle(text: String, sub: String? = null) {
    Text(text, Modifier.padding(bottom = if (sub == null) 12.dp else 4.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
    sub?.let { Text(it, Modifier.padding(bottom = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium) }
}

@Composable
private fun ShareBody(phone: Phone) {
    val people = phone.people
    var one by remember { mutableStateOf<One?>(null) }
    val name = remember { phone.notebook?.name().orEmpty() }
    AnimatedContent(one, label = "share") { at ->
        Column(Modifier.fillMaxWidth()) {
            when (at) {
                null -> Everybody(phone, name) { one = it }
                is One.Who -> {
                    Row(Modifier.padding(bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                        Avatar(at.p.name, at.color, 40.dp)
                        Column(Modifier.padding(start = 12.dp)) {
                            Text(at.p.name, color = colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
                            at.p.email?.let { Text(it, color = colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall) }
                        }
                    }
                    val owned = people.now?.owned == true
                    if (owned && at.p.account !in people.now?.mates.orEmpty()) {
                        val parts = listOf(Part.EDITOR, Part.READER)
                        Choose(parts.map(::say), parts.indexOf(at.p.part)) { if (parts[it] != at.p.part) people.part(at.p.account, parts[it]); one = null }
                        Spacer(Modifier.height(10.dp))
                    }
                    Item(trWith("cloud-share-check", "name", at.p.name), onClick = { one = One.Check(at.p) }, lead = { Lead("shield-check") })
                    if (owned && at.p.account !in people.now?.mates.orEmpty()) {
                        if (people.now?.team == null) Item(tr("cloud-share-give"), onClick = { one = One.Give(at.p) }, lead = { Lead("user") })
                        Item(tr("cloud-share-remove"), onClick = { one = One.Remove(at.p) }, danger = true, lead = { Lead("x") })
                    }
                    TextBtn(tr("mobile-back"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { one = null }
                }
                is One.Check -> {
                    SheetTitle(trWith("cloud-share-check-title", "name", at.p.name), tr("cloud-share-check-sub"))
                    PersonCode(at.p.code)
                    TextBtn(tr("mobile-back"), Modifier.align(Alignment.CenterHorizontally).padding(top = 10.dp)) { one = null }
                }
                is One.Remove -> Sure(trWith("cloud-share-remove-title", "name", at.p.name), tr("cloud-share-remove-sub"), tr("common-remove"), { one = null }) { people.remove(at.p.account); one = null }
                is One.Give -> Sure(trOf("cloud-share-give-title", "name" to name, "who" to at.p.name), tr("cloud-share-give-sub"), tr("cloud-share-give-go"), { one = null }) { people.give(at.p.account); one = null }
                One.Leave -> Sure(trWith("cloud-share-leave-title", "name", name), tr("mobile-share-leave-sub"), tr("cloud-share-leave-go"), { one = null }) { people.leaveShared(); one = null }
                is One.Invite -> {
                    SheetTitle(at.s.email ?: tr("cloud-share-link-sent"), say(at.s.part))
                    val copy = copier()
                    at.s.link?.takeIf { !at.s.accepted }?.let { l -> Item(tr("cloud-share-link-again"), onClick = { copy(l); one = null; phone.notice = tr("cloud-share-link-copied") }, lead = { Lead("link") }) }
                    Item(tr("cloud-share-withdraw"), onClick = { people.withdraw(at.s.id); one = null }, danger = true, lead = { Lead("x") })
                    TextBtn(tr("mobile-back"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { one = null }
                }
            }
        }
    }
}

@Composable
internal fun copier(): (String) -> Unit {
    val scope = rememberCoroutineScope()
    val board = LocalClipboard.current
    return { scope.launch { board.setClipEntry(ClipEntry(ClipData.newPlainText("Folio", it))) } }
}

@Composable
internal fun Sure(title: String, sub: String, go: String, onBack: () -> Unit, onGo: () -> Unit) = Column(Modifier.fillMaxWidth()) {
    SheetTitle(title, sub)
    Btn(go, Modifier.fillMaxWidth(), onClick = onGo)
    TextBtn(tr("mobile-back"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp), onBack)
}

/** `a1b2 c3d4 …`: easier to follow with a finger, or to say. */
@Composable
internal fun PersonCode(code: String) = Text(
    code.chunked(4).joinToString(" "),
    Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.sunken).border(1.dp, colors.lineStrong, RoundedCornerShape(14.dp)).padding(18.dp),
    colors.strong, textAlign = TextAlign.Center, style = MaterialTheme.typography.titleMedium.copy(fontFamily = mono),
)

@Composable
private fun Everybody(phone: Phone, name: String, onOne: (One) -> Unit) = Column(Modifier.fillMaxWidth()) {
    val people = phone.people
    val now = people.now
    SheetTitle(now?.team?.let { trOf("cloud-team-shares", "name" to name, "team" to it) } ?: trWith("cloud-share-title", "name", name), tr("cloud-share-sub"))
    if (now == null) {
        val failed = people.failed
        if (failed == null) return@Column Box(Modifier.fillMaxWidth().height(140.dp), Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), colors.accent, 2.dp) }
        Failed(failed)
        Spacer(Modifier.height(14.dp))
        return@Column Btn(tr("common-retry"), Modifier.fillMaxWidth(), "refresh-cw", primary = false) { people.failed = null; people.load() }
    }
    if (now.owned) {
        var mail by remember { mutableStateOf("") }
        var part by remember { mutableStateOf(Part.EDITOR) }
        var copied by remember { mutableStateOf(false) }
        LaunchedEffect(copied) { if (copied) { delay(2600); copied = false } }
        val copy = copier()
        val fine = Patterns.EMAIL_ADDRESS.matcher(mail.trim()).matches()
        fun go() { if (fine) people.invite(mail.trim(), part) { mail = "" } }
        Field(mail, tr("cloud-share-mail"), onDone = ::go) { mail = it; people.failed = null }
        Spacer(Modifier.height(10.dp))
        val parts = listOf(Part.EDITOR, Part.READER)
        Choose(parts.map(::say), parts.indexOf(part)) { part = parts[it] }
        Failed(people.failed)
        Row(Modifier.padding(top = 12.dp, bottom = 16.dp), Arrangement.spacedBy(10.dp)) {
            // A new link each time: one is for one person.
            Btn(tr(if (copied) "mobile-copied" else "cloud-share-link"), Modifier.weight(1f), if (copied) "check" else "link", primary = false, enabled = !people.busy) { people.invite(null, part) { copy(it); copied = true; phone.notice = tr("cloud-share-link-copied") } }
            Btn(tr("cloud-share-invite"), Modifier.weight(1f), busy = people.busy, enabled = fine, onClick = ::go)
        }
    }
    Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
        Card(Modifier.animateContentSize()) {
            now.people.forEachIndexed { i, p ->
                if (i > 0) Divide(58.dp)
                val more = !p.me && (now.owned || p.part == Part.OWNER)
                Item(if (p.me) trWith("cloud-share-you", "name", p.name) else p.name, p.email, if (more) ({ onOne(One.Who(p, i)) }) else null, lead = { Avatar(p.name, i); Spacer(Modifier.width(12.dp)) }) { PartOf(say(p.part), more) }
            }
            for (s in now.sent) {
                Divide(58.dp)
                Item(s.email ?: tr("cloud-share-link-sent"), tr(if (s.accepted) "cloud-share-accepted" else if (s.email == null) "cloud-share-once" else "cloud-share-sent"), { onOne(One.Invite(s)) }, lead = { Box(Modifier.width(44.dp).padding(start = 7.dp)) { Glyph(if (s.email == null) "link" else "mail", null, size = 18.dp, tint = colors.muted) } }) { PartOf(say(s.part), true) }
            }
        }
        if (now.owned) {
            Spacer(Modifier.height(12.dp))
            Card { Item(tr("cal-joint-title"), tr("cal-joint-about"), lead = { Lead("calendar") }) { Toggle(now.calendars, tr("cal-joint-title"), people::calendars) } }
        }
        if (!now.owned && now.team == null) {
            Failed(people.failed)
            Spacer(Modifier.height(14.dp))
            Btn(tr("cloud-share-leave"), Modifier.fillMaxWidth(), "log-out", primary = false, busy = people.busy) { onOne(One.Leave) }
        }
    }
}

@Composable
internal fun PartOf(text: String, more: Boolean) {
    Text(text, Modifier.padding(start = 8.dp), colors.muted, style = MaterialTheme.typography.labelSmall)
    if (more) { Spacer(Modifier.width(4.dp)); Glyph("chevron-right", null, size = 14.dp, tint = colors.faint) }
}

@Composable
private fun Paste(phone: Phone) = Column(Modifier.fillMaxWidth().imePadding()) {
    var link by remember { mutableStateOf("") }
    fun go() { if (link.isNotBlank()) phone.people.paste(link.trim()) }
    SheetTitle(tr("cloud-share-paste-title"))
    Field(link, tr("cloud-share-paste-hint"), focus = true, error = phone.people.wrong != null, onDone = ::go) { link = it; phone.people.wrong = null }
    Failed(phone.people.wrong)
    Spacer(Modifier.height(18.dp))
    Btn(tr("mobile-open"), Modifier.fillMaxWidth(), busy = phone.people.busy, enabled = link.isNotBlank(), onClick = ::go)
}

@Composable
private fun Answer(phone: Phone, i: Invited) = Column(Modifier.fillMaxWidth().imePadding().verticalScroll(rememberScrollState())) {
    val people = phone.people
    if (i.waiting) {
        SheetTitle(trWith("cloud-share-waiting", "who", i.who), trWith("cloud-share-waiting-sub", "name", i.name))
        return@Column Btn(tr("cloud-share-ok"), Modifier.fillMaxWidth()) { people.answering = null; if (phone.notebook == null) phone.go(Place.Notebooks) }
    }
    var secret by remember { mutableStateOf("") }
    var again by remember { mutableStateOf("") }
    var checking by remember { mutableStateOf(false) }
    val short = secret.length < SHORTEST
    val can = !i.password || !short && secret == again
    fun go() { if (can) people.accept(i, secret.takeIf { i.password }) }
    SheetTitle(trOf("cloud-share-invited", "who" to i.who, "name" to i.name), i.email)
    Row(Modifier.padding(bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
        Chip(tr(if (i.part == Part.READER) "cloud-share-you-read" else "cloud-share-you-edit"), if (i.part == Part.READER) "eye" else "pencil")
        Chip(trOf("cloud-share-people", "count" to i.people.toInt()), "users")
    }
    Item(trWith("cloud-share-check", "name", i.who), onClick = { checking = !checking }, lead = { Lead("shield-check") })
    AnimatedVisibility(checking) { Column { Text(tr("cloud-share-check-sub"), Modifier.padding(bottom = 10.dp), colors.second, style = MaterialTheme.typography.bodySmall); PersonCode(i.code) } }
    if (i.password) {
        Spacer(Modifier.height(10.dp))
        Field(secret, tr("cloud-share-password"), secret = true, last = false) { secret = it; people.wrong = null }
        Spacer(Modifier.height(12.dp))
        Field(again, tr("mobile-password-again"), secret = true, onDone = ::go) { again = it; people.wrong = null }
        Text(trWith("cloud-share-password-sub", "who", i.who), Modifier.padding(top = 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        Failed(if (secret.isNotEmpty() && short) trWith("mobile-password-short", "count", SHORTEST.toString()) else if (again.isNotEmpty() && !secret.startsWith(again)) tr("mobile-password-differ") else null)
    }
    Failed(people.wrong)
    Row(Modifier.padding(top = 18.dp), Arrangement.spacedBy(10.dp)) {
        Btn(tr("cloud-share-decline"), Modifier.weight(1f), primary = false, enabled = !people.busy) { people.decline(i) }
        Btn(tr("cloud-share-accept"), Modifier.weight(1f), busy = people.busy, enabled = can, onClick = ::go)
    }
}

/** «Tu código», for another person to check that it is this one. */
@Composable
fun MyCode(code: String, onClose: () -> Unit) = Sheet(onClose) {
    SheetTitle(tr("cloud-share-code"), tr("cloud-share-code-sub"))
    PersonCode(code)
}
