package app.folio.ui

import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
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
import app.folio.Passkeys
import app.folio.Phone
import app.folio.core.PasskeyRow
import app.folio.core.tr
import app.folio.core.trWith
import app.folio.said

/** What is asked the password for. */
private sealed interface Want {
    data object Add : Want
    data class Remove(val p: PasskeyRow) : Want
}

/** The passkeys of the account: the list, one more, and taking one away. */
@Composable
fun PasskeysSheet(phone: Phone, first: List<PasskeyRow>? = null, onClose: () -> Unit) {
    val screen = LocalActivity.current
    var all by remember { mutableStateOf(first) }
    var want by remember { mutableStateOf<Want?>(null) }
    var secret by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    fun read() { phone.call({ if (all == null) failed = it.said }, { passkeys() }) { all = it } }
    LaunchedEffect(Unit) { if (first == null) read() }
    fun go(w: Want) {
        if (busy || screen == null || secret.isEmpty()) return
        busy = true
        failed = null
        val password = secret
        phone.call({ busy = false; failed = it.said }, {
            when (w) {
                Want.Add -> passkeyAdd(password, Passkeys(screen))
                is Want.Remove -> { passkeyRemove(w.p.id, password); true }
            }
        }) { opens ->
            busy = false
            secret = ""
            want = null
            if (w == Want.Add) phone.notice = tr(if (opens) "cloud-acct-passkey-created" else "cloud-acct-passkey-no-keys")
            read()
        }
    }
    Sheet(onClose) {
        AnimatedContent(want, label = "passkeys") { w ->
            Column(Modifier.fillMaxWidth().imePadding()) {
                Text(when (w) { null -> tr("mobile-passkeys"); Want.Add -> tr("cloud-acct-passkey-title"); is Want.Remove -> trWith("mobile-passkey-remove", "name", w.p.label) }, Modifier.padding(bottom = 4.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                Text(tr(when (w) { null -> "mobile-passkeys-sub"; Want.Add -> "cloud-acct-passkey-sub"; is Want.Remove -> "cloud-set-remove-passkey-sub" }), Modifier.padding(bottom = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                if (w == null) {
                    val list = all
                    if (list == null && failed == null) Box(Modifier.fillMaxWidth().height(90.dp), Alignment.Center) { CircularProgressIndicator(Modifier.size(22.dp), colors.accent, 2.dp) }
                    if (list != null) Card {
                        if (list.isEmpty()) Text(tr("cloud-set-no-passkeys"), Modifier.padding(16.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
                        list.forEachIndexed { i, p ->
                            if (i > 0) Divide()
                            Item(p.label, ago(p.usedMs ?: p.createdMs), lead = { Lead("fingerprint") }) { IconBtn("trash-2", trWith("mobile-passkey-remove", "name", p.label)) { failed = null; want = Want.Remove(p) } }
                        }
                    }
                    Failed(failed)
                    Spacer(Modifier.height(16.dp))
                    Btn(tr("cloud-set-add-passkey"), Modifier.fillMaxWidth(), "plus", enabled = list != null) { failed = null; want = Want.Add }
                } else {
                    Field(secret, tr("mobile-password"), secret = true, focus = true, error = failed != null, onDone = { go(w) }) { secret = it; failed = null }
                    Failed(failed)
                    Spacer(Modifier.height(16.dp))
                    Btn(tr(if (w == Want.Add) "cloud-acct-passkey-create" else "common-remove"), Modifier.fillMaxWidth(), busy = busy, enabled = secret.isNotEmpty()) { go(w) }
                    TextBtn(tr("mobile-back"), Modifier.align(Alignment.CenterHorizontally).padding(top = 6.dp)) { want = null; secret = ""; failed = null }
                }
            }
        }
    }
}
