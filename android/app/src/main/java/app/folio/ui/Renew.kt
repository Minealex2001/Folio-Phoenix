package app.folio.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.folio.BuildConfig
import app.folio.Renew
import app.folio.core.tr
import app.folio.core.trWith

/** At the start, only when there is one. */
@Composable
fun NewFolio(renew: Renew) {
    val new = renew.offer
    AnimatedVisibility(new != null) {
        Card(Modifier.padding(top = 14.dp)) {
            Item(tr("mobile-update-new"), new?.version, { renew.open = true }, lead = { Lead("download") }) { Text(tr("mobile-update-open"), color = colors.accentText, style = MaterialTheme.typography.labelMedium) }
        }
    }
}

/** In the settings: the version there is, and whether there is another. */
@Composable
fun FolioVersion(renew: Renew) {
    val now = trWith("mobile-version", "version", BuildConfig.VERSION_NAME)
    if (!renew.ours) return Text(now, Modifier.fillMaxWidth().padding(top = 26.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    Heading(tr("mobile-update"))
    Card {
        val new = renew.offer
        Item(tr(if (new != null) "mobile-update-new" else "mobile-update-look"), new?.version ?: now, { if (new != null) renew.open = true else renew.look(true) }, lead = { Lead(if (new != null) "download" else "refresh-cw") }) {
            if (renew.looking) CircularProgressIndicator(Modifier.size(16.dp), colors.muted, 2.dp)
            else if (new != null) Text(tr("mobile-update-open"), color = colors.accentText, style = MaterialTheme.typography.labelMedium)
        }
        AnimatedVisibility(new == null && renew.said != null && !renew.looking) { Text(renew.said.orEmpty(), Modifier.padding(14.dp, 0.dp, 14.dp, 14.dp), colors.second, style = MaterialTheme.typography.bodySmall) }
    }
}

/** What a list of changes says, without the marks of its lines. */
private fun plain(notes: String) = notes.lines().filter { it.isNotBlank() && !it.startsWith("#") }.joinToString("\n") { "· " + it.removePrefix("- ").replace(Regex(" \\([0-9a-f]{7,}\\)$"), "") }

@Composable
fun RenewSheet(renew: Renew) {
    val new = renew.offer
    if (!renew.open || new == null) return
    Sheet({ renew.open = false }) {
        SheetTitle(tr("mobile-update-new"), new.version)
        val notes = remember(new) { plain(new.notes) }
        if (notes.isNotEmpty()) Column(Modifier.fillMaxWidth().heightIn(max = 280.dp).verticalScroll(rememberScrollState())) { Text(notes, color = colors.text, style = MaterialTheme.typography.bodyMedium) }
        Failed(renew.failed)
        AnimatedContent(renew.fetching, Modifier.padding(top = 18.dp), label = "get") { going ->
            if (going) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                val part by animateFloatAsState(renew.part, label = "part")
                LinearProgressIndicator({ part }, Modifier.weight(1f).padding(end = 14.dp), colors.accent, colors.chip, drawStopIndicator = {})
                TextBtn(tr("mobile-update-stop"), onClick = renew::stop)
            }
            else Btn(trWith("mobile-update-get", "size", ((new.bytes.toLong() + 999_999) / 1_000_000).toString()), Modifier.fillMaxWidth(), "download", onClick = renew::get)
        }
    }
}
