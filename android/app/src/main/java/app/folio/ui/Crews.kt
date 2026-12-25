package app.folio.ui

import android.text.format.Formatter
import android.util.Patterns
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.core.Crew
import app.folio.core.CrewBook
import app.folio.core.CrewInvited
import app.folio.core.CrewSent
import app.folio.core.Duty
import app.folio.core.Mate
import app.folio.core.tr
import app.folio.core.trWith

private val duties = listOf(Duty.ADMIN, Duty.EDITOR, Duty.READER)

private fun say(d: Duty) = tr(when (d) { Duty.ADMIN -> "cloud-team-admin"; Duty.EDITOR -> "cloud-team-editor"; Duty.READER -> "cloud-team-reader" })

/** The icons of a team; a name this Folio does not know, as in the desktop. */
private fun icon(name: String) = if (name in listOf("rocket", "star", "folder", "zap", "house", "book-open", "feather", "target", "layers")) name else "leaf"

/** What is being done in a team. */
private sealed interface Doing {
    val crew: Crew
    data class Invite(override val crew: Crew) : Doing
    data class Who(override val crew: Crew, val p: Mate, val color: Int) : Doing
    data class Sent(override val crew: Crew, val s: CrewSent) : Doing
    data class Secret(override val crew: Crew, val b: CrewBook) : Doing
    data class Leave(override val crew: Crew) : Doing
}

/** The teams: who is in each, and its notebooks. Making one is done in a computer. */
@Composable
fun CrewsScreen(phone: Phone) {
    val crews = phone.crews
    var doing by remember { mutableStateOf<Doing?>(null) }
    LaunchedEffect(Unit) { crews.load() }
    doing?.let { d -> Sheet({ doing = null }) { Act(phone, d) { doing = null } } }
    Screen(tr("cloud-team-page"), phone::goBack) {
        CrewInvitations(phone, true)
        val all = crews.all
        if (all == null) {
            val failed = crews.failed ?: return@Screen Box(Modifier.fillMaxWidth().height(180.dp), Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), colors.accent, 2.dp) }
            Failed(failed)
            Spacer(Modifier.height(14.dp))
            return@Screen Btn(tr("common-retry"), Modifier.fillMaxWidth(), "refresh-cw", primary = false) { crews.failed = null; crews.load() }
        }
        if (all.isEmpty()) {
            Spacer(Modifier.height(22.dp))
            Card { Item(tr("cloud-team-none"), tr("mobile-crew-none"), lead = { Lead("users") }) }
        }
        for (c in all) One(c) { crews.wrong = null; doing = it }
    }
}

@Composable
private fun One(c: Crew, onDo: (Doing) -> Unit) {
    val app = LocalContext.current
    Row(Modifier.padding(top = 22.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph(icon(c.icon), null, size = 22.dp, tint = colors.accent)
        Text(c.name, Modifier.padding(start = 10.dp).weight(1f), colors.strong, style = MaterialTheme.typography.titleLarge)
    }
    Card {
        Column(Modifier.padding(14.dp)) {
            Row {
                Text(tr("cloud-team-space"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
                Text(trOf("mobile-crew-room", "used" to Formatter.formatShortFileSize(app, c.used.toLong()), "room" to Formatter.formatShortFileSize(app, c.room.toLong())), color = colors.muted, style = MaterialTheme.typography.bodySmall)
            }
            if (c.room > 0u) LinearProgressIndicator({ (c.used.toFloat() / c.room.toFloat()).coerceIn(0f, 1f) }, Modifier.fillMaxWidth().padding(top = 10.dp), colors.accent, colors.chip, drawStopIndicator = {})
        }
    }
    Heading(tr("cloud-team-people"))
    Card {
        c.people.forEachIndexed { i, p ->
            if (i > 0) Divide(58.dp)
            Item(if (p.me) trWith("cloud-share-you", "name", p.name) else p.name, p.email, if (p.me) null else ({ onDo(Doing.Who(c, p, i)) }), lead = { Avatar(p.name, i); Spacer(Modifier.width(12.dp)) }) { PartOf(say(p.duty), !p.me) }
        }
        for (s in c.sent) {
            Divide(58.dp)
            Item(s.email ?: tr("cloud-share-link-sent"), tr(if (s.accepted) "cloud-share-accepted" else if (s.email == null) "cloud-share-once" else "cloud-share-sent"), if (c.leads) ({ onDo(Doing.Sent(c, s)) }) else null, lead = { Box(Modifier.width(44.dp).padding(start = 7.dp)) { Glyph(if (s.email == null) "link" else "mail", null, size = 18.dp, tint = colors.muted) } }) { PartOf(say(s.duty), c.leads) }
        }
        if (c.leads) { Divide(58.dp); Item(tr("cloud-share-invite"), onClick = { onDo(Doing.Invite(c)) }, lead = { Box(Modifier.width(44.dp).padding(start = 7.dp)) { Glyph("plus", null, size = 18.dp, tint = colors.muted) } }) }
    }
    Heading(tr("cloud-team-notebooks"))
    Card {
        if (c.books.isEmpty()) Item(tr("cloud-team-no-notebooks"), lead = { Lead("book-open") })
        c.books.forEachIndexed { i, b ->
            if (i > 0) Divide()
            Item(b.name, if (b.waiting) tr("cloud-team-nb-waiting") else null, if (b.password) ({ onDo(Doing.Secret(c, b)) }) else null, lead = { Lead("book-open") }) {
                if (b.password) Text(tr("cloud-team-choose-password"), color = colors.accentText, style = MaterialTheme.typography.labelMedium)
            }
        }
    }
    Spacer(Modifier.height(12.dp))
    Card { Item(tr("cloud-team-leave"), onClick = { onDo(Doing.Leave(c)) }, danger = true, lead = { Lead("log-out") }) }
}

@Composable
private fun Act(phone: Phone, d: Doing, onDone: () -> Unit) = Column(Modifier.fillMaxWidth().imePadding()) {
    val crews = phone.crews
    val c = d.crew
    when (d) {
        is Doing.Invite -> {
            var mail by remember { mutableStateOf("") }
            var duty by remember { mutableStateOf(Duty.EDITOR) }
            val copy = copier()
            val fine = Patterns.EMAIL_ADDRESS.matcher(mail.trim()).matches()
            fun go() { if (fine) crews.invite(c, mail.trim(), duty) { onDone() } }
            SheetTitle(c.name)
            Field(mail, tr("cloud-share-mail"), email = true, onDone = ::go) { mail = it; crews.wrong = null }
            Spacer(Modifier.height(10.dp))
            Choose(duties.map(::say), duties.indexOf(duty)) { duty = duties[it] }
            Failed(crews.wrong)
            Row(Modifier.padding(top = 14.dp), Arrangement.spacedBy(10.dp)) {
                Btn(tr("cloud-share-link"), Modifier.weight(1f), "link", primary = false, enabled = !crews.busy) { crews.invite(c, null, duty) { copy(it); phone.notice = tr("cloud-share-link-copied"); onDone() } }
                Btn(tr("cloud-share-invite"), Modifier.weight(1f), busy = crews.busy, enabled = fine, onClick = ::go)
            }
        }
        is Doing.Who -> {
            var removing by remember { mutableStateOf(false) }
            if (removing) {
                Sure(trWith("cloud-team-remove-title", "name", d.p.name), tr("cloud-team-remove-sub"), tr("common-remove"), { removing = false }) { crews.remove(c, d.p.account, onDone) }
                Failed(crews.wrong)
            } else {
                Row(Modifier.padding(bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Avatar(d.p.name, d.color, 40.dp)
                    Column(Modifier.padding(start = 12.dp)) {
                        Text(d.p.name, color = colors.strong, style = MaterialTheme.typography.titleMedium)
                        d.p.email?.let { Text(it, color = colors.faint, style = MaterialTheme.typography.bodySmall) }
                    }
                }
                if (c.leads) Choose(duties.map(::say), duties.indexOf(d.p.duty)) { if (duties[it] != d.p.duty) crews.duty(c, d.p.account, duties[it], onDone) }
                Text(tr("cloud-share-check-sub"), Modifier.padding(top = 14.dp, bottom = 8.dp), colors.second, style = MaterialTheme.typography.bodySmall)
                PersonCode(d.p.code)
                Failed(crews.wrong)
                if (c.leads) Item(tr("cloud-team-remove"), onClick = { removing = true }, danger = true, lead = { Lead("x") })
            }
        }
        is Doing.Sent -> {
            val copy = copier()
            SheetTitle(d.s.email ?: tr("cloud-share-link-sent"), say(d.s.duty))
            d.s.link?.takeIf { !d.s.accepted }?.let { l -> Item(tr("cloud-share-link-again"), onClick = { copy(l); phone.notice = tr("cloud-share-link-copied"); onDone() }, lead = { Lead("link") }) }
            Item(tr("cloud-share-withdraw"), onClick = { crews.withdraw(c, d.s.id, onDone) }, danger = true, lead = { Lead("x") })
            Failed(crews.wrong)
        }
        is Doing.Secret -> {
            var secret by remember { mutableStateOf("") }
            var again by remember { mutableStateOf("") }
            val short = secret.length < SHORTEST
            val can = !short && secret == again
            fun go() { if (can) crews.password(d.b, secret, onDone) }
            SheetTitle(trWith("cloud-team-password-title", "name", d.b.name), tr("cloud-team-password-sub"))
            Field(secret, tr("cloud-share-password"), secret = true, last = false) { secret = it; crews.wrong = null }
            Spacer(Modifier.height(12.dp))
            Field(again, tr("mobile-password-again"), secret = true, onDone = ::go) { again = it; crews.wrong = null }
            Failed(crews.wrong ?: if (secret.isNotEmpty() && short) trWith("mobile-password-short", "count", SHORTEST.toString()) else if (again.isNotEmpty() && !secret.startsWith(again)) tr("mobile-password-differ") else null)
            Btn(tr("cloud-team-choose-password"), Modifier.fillMaxWidth().padding(top = 16.dp), busy = crews.busy, enabled = can, onClick = ::go)
        }
        is Doing.Leave -> {
            Sure(trWith("cloud-team-leave-title", "name", c.name), tr("cloud-team-leave-sub"), tr("cloud-team-leave-go"), onDone) { crews.leave(c, onDone) }
            Failed(crews.wrong)
        }
    }
}

/** Invitations to teams nobody has answered, where they are seen. */
@Composable
fun CrewInvitations(phone: Phone, heading: Boolean) {
    val all = phone.crews.invitations
    if (all.isEmpty()) return
    if (heading) Heading(tr("cloud-team-invitations")) else Spacer(Modifier.height(14.dp))
    Card {
        all.forEachIndexed { i, v ->
            if (i > 0) Divide()
            Item(v.name, if (v.waiting) trWith("mobile-share-waiting", "who", v.who) else trOf("mobile-share-by", "who" to v.who), { phone.crews.answer(v) }, lead = { Lead(icon(v.icon)) }) {
                if (v.waiting) CircularProgressIndicator(Modifier.size(16.dp), colors.muted, 2.dp)
                else Text(tr("cloud-share-see"), color = colors.accentText, style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}

@Composable
fun AnswerCrew(phone: Phone, i: CrewInvited) = Column(Modifier.fillMaxWidth()) {
    val crews = phone.crews
    if (i.waiting) {
        SheetTitle(trWith("cloud-share-waiting", "who", i.who), trWith("cloud-share-waiting-sub", "name", i.name))
        return@Column Btn(tr("cloud-share-ok"), Modifier.fillMaxWidth()) { crews.answering = null }
    }
    SheetTitle(trOf("cloud-team-invited", "who" to i.who, "name" to i.name), i.email)
    Row(Modifier.padding(bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
        Chip(say(i.duty), if (i.duty == Duty.READER) "eye" else "pencil")
        Chip(trOf("cloud-share-people", "count" to i.people.toInt()), "users")
    }
    Failed(crews.wrong)
    Row(Modifier.padding(top = 18.dp), Arrangement.spacedBy(10.dp)) {
        Btn(tr("cloud-share-decline"), Modifier.weight(1f), primary = false, enabled = !crews.busy) { crews.answer(i, false) }
        Btn(tr("cloud-share-accept"), Modifier.weight(1f), busy = crews.busy) { crews.answer(i, true) }
    }
}
