package app.folio.ui

import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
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
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Work
import app.folio.core.tr
import app.folio.core.trOf

/** Minutes out of sight; 0: never. */
private val AFTER = listOf(1, 5, 15, 30, 60, 0)

private enum class Ask { PUT, CHANGE, KEY, DROP }

/** The password of the open notebook and what goes with it. */
@Composable
fun LockupScreen(phone: Phone) {
    val nb = phone.notebook ?: return
    var ask by remember { mutableStateOf<Ask?>(null) }
    var proving by remember { mutableStateOf(false) }
    var after by remember { mutableStateOf<Int?>(null) }
    var waits by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(nb, ask, phone.sync) { phone.call({}, { (nb.shutsAfter()?.toInt() ?: 0) to nb.passwordWaits() }) { after = it.first; waits = it.second } }
    val more: @Composable () -> Unit = { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
    Screen(tr("mobile-notebook-password"), phone::goBack) {
        Spacer(Modifier.height(12.dp))
        if (!phone.secret) Card { Item(tr("shell-settings-encrypt"), tr("mobile-lock-none"), { ask = Ask.PUT }, lead = { Lead("lock") }) { more() } }
        else {
            Card {
                Item(tr("shell-settings-change-password"), onClick = { ask = Ask.CHANGE }, lead = { Lead("key-round") }) { more() }
                Divide()
                Item(tr("mobile-lock-new-key"), tr("mobile-lock-new-key-sub"), { ask = Ask.KEY }, lead = { Lead("shield-check") }) { more() }
                if (phone.finger.can) { Divide(); Item(tr("mobile-finger"), lead = { Lead("fingerprint") }) { Toggle(phone.quick != null, tr("mobile-finger")) { if (it) proving = true else phone.fingerOff() } } }
            }
            Heading(tr("mobile-lock-after"))
            val a = after
            if (a != null) {
                val all = (AFTER + a).distinct().sortedBy { if (it == 0) 1000 else it }
                PickOne(all.map { if (it == 0) tr("mobile-lock-never") else trOf("shell-settings-minutes", "count" to it) }, all.indexOf(a)) { i -> after = all[i]; phone.call(f = { nb.setShutsAfter(all[i].takeIf { it > 0 }?.toUInt()) }) }
            }
            Spacer(Modifier.height(22.dp))
            Card { Item(tr("shell-settings-remove-password"), tr("mobile-lock-drop-sub"), { ask = Ask.DROP }, true, { Lead("lock-open") }) }
        }
        waits?.let { Text(it, Modifier.padding(top = 14.dp), colors.second, style = MaterialTheme.typography.bodySmall) }
    }
    if (proving) Prove(phone) { proving = false }
    ask?.let { AskSheet(phone, it) { ask = null } }
}

@Composable
private fun AskSheet(phone: Phone, what: Ask, onClose: () -> Unit) {
    val nb = phone.notebook ?: return onClose()
    val work = remember { Work(phone) }
    var now by remember { mutableStateOf("") }
    var new by remember { mutableStateOf("") }
    var again by remember { mutableStateOf("") }
    var reseal by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    var key by remember { mutableStateOf<String?>(null) }
    var then by remember { mutableStateOf({}) }
    val two = what == Ask.PUT || what == Ask.CHANGE
    val can = (what == Ask.PUT || now.isNotEmpty()) && (!two || new.length >= SHORTEST && new == again && new != now)
    val changed = tr("data-security-dlg-changed-title")
    fun go() {
        if (!can) return
        failed = null
        phone.page?.flush()
        val wrong = { s: String -> failed = s; phone.lookAgain(); Unit }
        when (what) {
            // The notebook is closed and comes back another way: nothing may be asking it meanwhile.
            Ask.PUT -> phone.turn(work, wrong, { putPassword(new, reseal) }) { m -> then = { phone.opened(m.notebook) }; key = m.key }
            Ask.DROP -> phone.turn(work, wrong, { dropPassword(now) }) { onClose(); phone.opened(it) }
            Ask.CHANGE -> work.go(wrong, { changePassword(now, new) }) { phone.fingerGone(); phone.notice = changed; onClose() }
            Ask.KEY -> work.go(wrong, { renewKey(now) }) { key = it }
        }
    }
    val shut = { if (!work.busy) { onClose(); then() } }
    Sheet(shut) {
        AnimatedContent(key, label = "key") { k ->
            Column(Modifier.fillMaxWidth()) {
                if (k != null) {
                    Text(tr("mobile-key-title"), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                    Text(tr("mobile-notebook-key-sub"), Modifier.padding(bottom = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                    Key(k)
                    Spacer(Modifier.height(18.dp))
                    Btn(tr("mobile-key-saved"), Modifier.fillMaxWidth(), onClick = shut)
                    return@Column
                }
                Text(tr(when (what) { Ask.PUT -> "data-security-dlg-encrypt-title"; Ask.CHANGE -> "data-security-dlg-change-title"; Ask.KEY -> "mobile-lock-new-key"; Ask.DROP -> "data-security-dlg-remove-title" }), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                Text(tr(when (what) { Ask.PUT -> "data-security-dlg-encrypt-sub"; Ask.CHANGE -> "data-security-dlg-change-sub"; Ask.KEY -> "mobile-lock-new-key-sub"; Ask.DROP -> "mobile-lock-drop-ask" }), Modifier.padding(bottom = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                if (what != Ask.PUT) Field(now, tr(if (two) "data-security-dlg-cur-pw" else "mobile-notebook-password"), secret = true, focus = true, last = !two, error = failed != null, onDone = ::go) { now = it; failed = null }
                if (two) {
                    if (what == Ask.CHANGE) Spacer(Modifier.height(12.dp))
                    Field(new, tr(if (what == Ask.PUT) "mobile-notebook-password" else "data-security-dlg-new-pw"), secret = true, focus = what == Ask.PUT, last = false) { new = it }
                    Spacer(Modifier.height(12.dp))
                    Field(again, tr("mobile-password-again"), secret = true, onDone = ::go) { again = it }
                    Failed(if (new.isNotEmpty() && new.length < SHORTEST) trOf("mobile-password-short", "count" to SHORTEST) else if (new.isNotEmpty() && new == now) tr("data-security-dlg-must-differ") else if (again.isNotEmpty() && !new.startsWith(again)) tr("mobile-password-differ") else null)
                }
                if (what == Ask.PUT && phone.email != null && !phone.out) Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(tr("data-security-dlg-reseal"), Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
                    Toggle(reseal, tr("data-security-dlg-reseal")) { reseal = it }
                }
                Failed(failed)
                Spacer(Modifier.height(18.dp))
                Btn(tr(if (work.busy) (if (what == Ask.PUT) "data-security-dlg-encrypting-title" else if (what == Ask.DROP) "data-security-dlg-removing-title" else "data-impex-checking") else when (what) { Ask.PUT -> "data-security-dlg-encrypt-title"; Ask.CHANGE -> "data-security-dlg-change-title"; Ask.KEY -> "mobile-lock-new-key"; Ask.DROP -> "data-security-dlg-go-remove" }), Modifier.fillMaxWidth(), busy = work.busy, enabled = can, onClick = ::go)
            }
        }
    }
}
