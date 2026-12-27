package app.folio.ui

import android.text.format.DateFormat
import android.text.format.Formatter
import android.util.Patterns
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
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
import app.folio.Crews
import app.folio.Phone
import app.folio.core.Crew
import app.folio.core.CrewBook
import app.folio.core.CrewCould
import app.folio.core.CrewInvited
import app.folio.core.CrewOwn
import app.folio.core.CrewSent
import app.folio.core.Duty
import app.folio.core.Enter
import app.folio.core.Mate
import app.folio.core.tr
import app.folio.core.trWith
import java.util.Date

private val duties = listOf(Duty.ADMIN, Duty.EDITOR, Duty.READER)

private fun say(d: Duty) = tr(when (d) { Duty.ADMIN -> "cloud-team-admin"; Duty.EDITOR -> "cloud-team-editor"; Duty.READER -> "cloud-team-reader" })

/** The icons of a team; a name this Folio does not know, as in the desktop. */
private val ICONS = listOf("rocket", "leaf", "star", "folder", "zap", "house", "book-open", "feather", "target", "layers")

@Composable
private fun iconName(i: String) = when (i) {
    "rocket" -> tr("cloud-team-icon-rocket")
    "leaf" -> tr("cloud-team-icon-leaf")
    "star" -> tr("cloud-team-icon-star")
    "folder" -> tr("cloud-team-icon-folder")
    "zap" -> tr("cloud-team-icon-zap")
    "house" -> tr("cloud-team-icon-house")
    "book-open" -> tr("cloud-team-icon-book")
    "feather" -> tr("cloud-team-icon-feather")
    "target" -> tr("cloud-team-icon-target")
    else -> tr("cloud-team-icon-layers")
}

private fun icon(name: String) = if (name in ICONS) name else "leaf"

/** What is being done in a team. */
private sealed interface Doing {
    val crew: Crew?
    /** `null`: a new one. */
    data class Name(override val crew: Crew?) : Doing
    data class Dissolve(override val crew: Crew) : Doing
    data class Bring(override val crew: Crew) : Doing
    data class Book(override val crew: Crew, val id: String) : Doing
    data class Invite(override val crew: Crew) : Doing
    data class Who(override val crew: Crew, val p: Mate, val color: Int) : Doing
    data class Sent(override val crew: Crew, val s: CrewSent) : Doing
    data class Secret(override val crew: Crew, val b: CrewBook) : Doing
    data class Leave(override val crew: Crew) : Doing
}

/** The teams: who is in each, its notebooks and what happened. */
@Composable
fun CrewsScreen(phone: Phone) {
    val crews = phone.crews
    var doing by remember { mutableStateOf<Doing?>(null) }
    LaunchedEffect(Unit) { crews.load() }
    doing?.let { d -> Sheet({ doing = null; crews.proof = null }) { if (crews.proof != null) Prove(crews) else Act(phone, d) { doing = null } } }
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
            Card { Item(tr("cloud-team-none"), tr("cloud-team-none-sub"), lead = { Lead("users") }) }
        }
        for (c in all) One(phone, c) { crews.wrong = null; doing = it }
        Spacer(Modifier.height(22.dp))
        Btn(tr("cloud-team-create"), Modifier.fillMaxWidth(), "plus", primary = all.isEmpty()) { crews.wrong = null; doing = Doing.Name(null) }
    }
}

@Composable
private fun One(phone: Phone, c: Crew, onDo: (Doing) -> Unit) {
    val app = LocalContext.current
    var every by remember { mutableStateOf(false) }
    Row(Modifier.padding(top = 22.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph(icon(c.icon), null, size = 22.dp, tint = colors.accent)
        Text(c.name, Modifier.padding(start = 10.dp).weight(1f), colors.strong, style = MaterialTheme.typography.titleLarge)
        if (c.leads) IconBtn("pencil", tr("cloud-team-rename")) { onDo(Doing.Name(c)) }
    }
    Card {
        Column(Modifier.padding(14.dp)) {
            Row {
                Text(tr("cloud-team-space"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
                Text(trOf("mobile-crew-room", "used" to Formatter.formatShortFileSize(app, c.used.toLong()), "room" to Formatter.formatShortFileSize(app, c.room.toLong())), color = colors.muted, style = MaterialTheme.typography.bodySmall)
            }
            if (c.room > 0u) LinearProgressIndicator({ (c.used.toFloat() / c.room.toFloat()).coerceIn(0f, 1f) }, Modifier.fillMaxWidth().padding(top = 10.dp), colors.accent, colors.chip, drawStopIndicator = {})
            if (c.each > 0u) Text(trOf("cloud-team-each", "size" to Formatter.formatShortFileSize(app, c.each.toLong())), Modifier.padding(top = 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        }
    }
    Heading(tr("cloud-team-people"), (c.seats?.let { trOf("cloud-team-seats", "count" to c.editors.toInt(), "of" to it.toInt()) } ?: trOf("cloud-team-editors", "count" to c.editors.toInt())))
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
            Item(b.name, if (b.waiting) tr("cloud-team-nb-waiting") else say(b.enter), if (b.password) ({ onDo(Doing.Secret(c, b)) }) else if (c.leads) ({ onDo(Doing.Book(c, b.id)) }) else null, lead = { Lead(if (b.locked) "lock" else "book-open") }) {
                if (b.password) Text(tr("cloud-team-choose-password"), color = colors.accentText, style = MaterialTheme.typography.labelMedium)
                else if (c.leads) Glyph("chevron-right", null, size = 16.dp, tint = colors.faint)
            }
        }
        if (c.gives && phone.crews.could.isNotEmpty()) { Divide(); Item(tr("cloud-team-bring"), onClick = { onDo(Doing.Bring(c)) }, lead = { Lead("plus") }) }
    }
    val events = phone.crews.events[c.id].orEmpty()
    if (events.isNotEmpty()) {
        Heading(tr("cloud-team-activity"))
        Card(Modifier.animateContentSize()) {
            events.take(if (every) Int.MAX_VALUE else 5).forEachIndexed { i, e ->
                if (i > 0) Divide(58.dp)
                Item(e.text, DateFormat.getMediumDateFormat(app).format(Date(e.atMs)), lead = { Avatar(e.who, c.people.indexOfFirst { it.name == e.who }.coerceAtLeast(0)); Spacer(Modifier.width(12.dp)) })
            }
            if (events.size > 5 && !every) { Divide(); Item(tr("cloud-team-all-events"), onClick = { every = true }) }
        }
    }
    Spacer(Modifier.height(12.dp))
    Card {
        Item(tr("cloud-team-leave"), onClick = { onDo(Doing.Leave(c)) }, danger = true, lead = { Lead("log-out") })
        if (c.leads) { Divide(); Item(tr("cloud-team-dissolve"), onClick = { onDo(Doing.Dissolve(c)) }, danger = true, lead = { Lead("trash-2") }) }
    }
}

@Composable
private fun Act(phone: Phone, d: Doing, onDone: () -> Unit) = Column(Modifier.fillMaxWidth().imePadding()) {
    val crews = phone.crews
    if (d is Doing.Name) return@Column Named(crews, d.crew, onDone)
    val c = d.crew!!
    when (d) {
        is Doing.Name -> {}
        is Doing.Dissolve -> {
            Sure(trWith("cloud-team-dissolve-title", "name", c.name), tr("cloud-team-dissolve-sub"), tr("cloud-team-dissolve-go"), onDone) { crews.dissolve(c, onDone) }
            Failed(crews.wrong)
        }
        is Doing.Bring -> {
            var one by remember { mutableStateOf<CrewCould?>(null) }
            val b = one
            if (b == null) {
                SheetTitle(tr("cloud-team-bring"), c.name)
                for (n in crews.could) Item(n.name, onClick = { one = n }, lead = { Lead(if (n.locked) "lock" else "book-open") })
            } else {
                Sure(trOf("cloud-team-bring-title", "name" to b.name, "team" to c.name), tr("cloud-team-bring-sub"), tr("cloud-team-bring-go"), { one = null }) { crews.bring(c, b, null, onDone) }
                Failed(crews.wrong)
            }
        }
        is Doing.Book -> InCrew(crews, c, d.id, onDone)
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

private fun say(e: Enter) = tr(when (e) { Enter.EVERYBODY -> "cloud-team-access-team"; Enter.READERS -> "cloud-team-access-read"; Enter.CHOSEN -> "cloud-team-access-listed" })

/** A new one, or another name for `c`. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Named(crews: Crews, c: Crew?, onDone: () -> Unit) {
    var name by remember { mutableStateOf(c?.name.orEmpty()) }
    var icon by remember { mutableStateOf(icon(c?.icon ?: "rocket")) }
    fun go() { if (name.isNotBlank()) if (c == null) crews.make(name, icon, onDone) else crews.rename(c, name, icon, onDone) }
    SheetTitle(tr(if (c == null) "cloud-team-create" else "cloud-team-rename"), if (c == null) tr("cloud-team-none-sub") else null)
    Field(name, tr("cloud-team-name-hint"), focus = c == null, onDone = ::go) { name = it; crews.wrong = null }
    Label(tr("cloud-team-icon"))
    FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) {
        for (i in ICONS) IconBtn(i, iconName(i), on = icon == i) { icon = i }
    }
    Failed(crews.wrong)
    Btn(tr(if (c == null) "cloud-team-create-go" else "common-save"), Modifier.fillMaxWidth().padding(top = 16.dp), busy = crews.busy, enabled = name.isNotBlank(), onClick = ::go)
}

/** Who enters a notebook of the team, and giving it to somebody. */
@Composable
private fun InCrew(crews: Crews, c: Crew, id: String, onDone: () -> Unit) {
    // As it is now: each change reads them again.
    val now = crews.all?.find { it.id == c.id } ?: c
    val b = now.books.find { it.id == id } ?: return onDone()
    var to by remember { mutableStateOf<Mate?>(null) }
    fun set(e: Enter, own: List<CrewOwn>) { if (e != b.enter || own != b.own) crews.enter(now, b, e, own) {} }
    val who = to
    if (who != null) {
        Sure(trOf("cloud-team-give-title", "name" to b.name, "who" to who.name), tr("cloud-team-give-sub"), tr("cloud-team-give-go"), { to = null }) { crews.give(now, b, who.account, null, onDone) }
        return Failed(crews.wrong)
    }
    val inside = now.people.filter { p -> b.enter != Enter.CHOSEN || b.own.any { it.account == p.account } }
    val app = LocalContext.current
    SheetTitle(b.name, Formatter.formatShortFileSize(app, b.bytes.toLong()))
    Label(tr("cloud-team-who"))
    for (e in Enter.entries) Item(say(e), onClick = { set(e, b.own) }, lead = { Lead(when (e) { Enter.EVERYBODY -> "users"; Enter.READERS -> "eye"; Enter.CHOSEN -> "lock" }) }) { if (b.enter == e) Glyph("check", null, size = 18.dp, tint = colors.accent) }
    Label(tr("cloud-team-pick-people"))
    now.people.forEachIndexed { i, p ->
        val own = b.own.find { it.account == p.account }
        // What each may be here: nothing of its own, to edit (never more than in the team), and to read.
        val may = listOfNotNull(if (b.enter == Enter.CHOSEN) "cloud-team-in-none" else "cloud-team-in-role", "cloud-team-editor".takeIf { p.duty != Duty.READER }, "cloud-team-reader")
        val at = may.indexOf(if (own == null) may[0] else if (own.writes) "cloud-team-editor" else "cloud-team-reader").coerceAtLeast(0)
        Row(Modifier.padding(top = 10.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Avatar(p.name, i)
            Text(p.name, Modifier.padding(start = 12.dp).weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
        }
        Choose(may.map { tr(it) }, at) { k -> set(b.enter, b.own.filter { it.account != p.account } + listOfNotNull(if (k == 0) null else CrewOwn(p.account, may[k] == "cloud-team-editor"))) }
    }
    Failed(crews.wrong)
    Spacer(Modifier.height(12.dp))
    for (p in inside.take(8)) Item(trWith("cloud-team-give", "who", p.name), onClick = { to = p }, lead = { Lead("book-open") })
}

/** The password of the account, for what asks for it. */
@Composable
private fun Prove(crews: Crews) = Column(Modifier.fillMaxWidth().imePadding()) {
    var secret by remember { mutableStateOf("") }
    fun go() { if (secret.isNotEmpty()) crews.proof?.invoke(secret) }
    SheetTitle(tr("cloud-acct-confirm-title"), tr("cloud-acct-confirm-sub"))
    Field(secret, tr("cloud-acct-pw"), secret = true, focus = true, onDone = ::go) { secret = it; crews.wrong = null }
    Failed(crews.wrong)
    Btn(tr("cloud-acct-confirm-go"), Modifier.fillMaxWidth().padding(top = 16.dp), busy = crews.busy, enabled = secret.isNotEmpty(), onClick = ::go)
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
