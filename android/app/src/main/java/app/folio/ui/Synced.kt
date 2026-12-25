package app.folio.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.core.SettingClash
import app.folio.core.Whose
import app.folio.core.tr
import app.folio.core.trOf

/** «Ajustes sincronizados»: which ones, and what the person has to say about them. */
@Composable
fun SyncedScreen(phone: Phone) {
    val synced = phone.synced
    LaunchedEffect(Unit) { synced.load() }
    Screen(tr("mobile-synced"), phone::goBack) {
        val n = synced.now ?: return@Screen
        n.ask?.let { whose ->
            var mine by remember { mutableStateOf(false) }
            Heading(tr("cloud-prefs-first-title"))
            Sides(tr("cloud-prefs-first-account"), if (whose.isEmpty()) tr("cloud-prefs-first-account-any") else trOf("cloud-prefs-first-account-sub", "device" to whose), tr("mobile-synced-phone"), tr("cloud-prefs-first-mine-sub"), mine) { mine = it }
            Row(Modifier.fillMaxWidth().padding(top = 12.dp), Arrangement.spacedBy(10.dp)) {
                Btn(tr("cloud-prefs-first-no"), Modifier.weight(1f), primary = false) { synced.share(false) }
                Btn(tr("cloud-prefs-first-go"), Modifier.weight(1f)) { synced.first(if (mine) Whose.PHONE else Whose.ACCOUNT) }
            }
        }
        if (n.clashes.isNotEmpty()) {
            Heading(tr("cloud-prefs-clash-title"))
            Column(verticalArrangement = Arrangement.spacedBy(14.dp)) { for (c in n.clashes) key(c.key) { Clash(c) { synced.choose(c, it) } } }
        }
        Heading(tr("cloud-prefs-title"))
        Card {
            Item(tr("cloud-prefs-all"), if (n.on) n.text else tr("mobile-synced-off"), { synced.share(!n.on) }) { Toggle(n.on, tr("cloud-prefs-all")) { synced.share(it) } }
            if (n.on) {
                @Composable fun group(id: String, sub: String, on: Boolean, can: Boolean = true) {
                    Divide()
                    val name = tr("cloud-prefs-$id")
                    Item(name, tr(sub), if (can) ({ synced.share(id, !on) }) else null) { if (can) Toggle(on, name) { synced.share(id, it) } }
                }
                group("look", "mobile-synced-look-sub", n.look)
                group("quill", "cloud-prefs-quill-sub", n.quill)
                group("keys", "cloud-prefs-keys-sub", n.keys, n.quill)
            }
        }
    }
}

@Composable
private fun Clash(c: SettingClash, choose: (Boolean) -> Unit) {
    var other by remember { mutableStateOf(false) }
    Column {
        Row(Modifier.fillMaxWidth().padding(bottom = 6.dp), Arrangement.SpaceBetween, androidx.compose.ui.Alignment.CenterVertically) {
            Text(c.name, Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
            TextBtn(tr("cloud-prefs-ready")) { choose(other) }
        }
        @Composable fun from(s: app.folio.core.SettingSaid) = "${s.device} · ${ago(s.atMs)}"
        Sides(c.now.value, from(c.now), c.other.value, from(c.other), other) { other = it }
    }
}

/** Two to choose from, each with where it comes from. */
@Composable
private fun Sides(a: String, aSub: String, b: String, bSub: String, second: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min), Arrangement.spacedBy(10.dp)) {
        for ((is2, name, sub) in listOf(Triple(false, a, aSub), Triple(true, b, bSub))) {
            val on = is2 == second
            val shape = RoundedCornerShape(14.dp)
            Column(
                Modifier.weight(1f).fillMaxHeight().clip(shape).background(if (on) colors.accentSoft else colors.surface).border(1.dp, if (on) colors.accent else colors.line, shape)
                    .semantics { selected = on }.clickable(role = Role.RadioButton) { onChange(is2) }.padding(14.dp, 12.dp),
            ) {
                Text(name, color = colors.strong, style = MaterialTheme.typography.bodyMedium)
                Text(sub, Modifier.padding(top = 2.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}
