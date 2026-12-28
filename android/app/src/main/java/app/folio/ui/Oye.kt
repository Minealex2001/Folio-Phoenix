package app.folio.ui

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import app.folio.Assistant
import app.folio.FolioPhone
import app.folio.Oye
import app.folio.core.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** «Oye Quill» among the settings of the assistant. [looked] changes each time the person comes back to them. */
@Composable
fun OyeCard(app: FolioPhone, looked: Int) {
    val c = LocalContext.current
    val oye = app.oye
    val on = app.likes.oye
    var again by remember { mutableIntStateOf(0) }
    var denied by remember { mutableStateOf(false) }
    val m = oye.model
    val lack = remember(looked, again, m) { oye.lacks() }
    LaunchedEffect(looked, again) { oye.model = withContext(Dispatchers.IO) { oye.reads() }; oye.go() }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { got ->
        denied = got[Manifest.permission.RECORD_AUDIO] == false
        oye.turn(!denied)
        again++
    }
    val name = "Oye Quill"
    Card {
        Column(Modifier.animateContentSize()) {
            if (lack == Oye.Lack.Android) return@Column Said(name, tr("assist-oye-old"))
            val mb = trOf("mobile-ear-size", "n" to ((m?.bytes ?: 0uL).toLong() + 500_000) / 1_000_000)
            Said(name, when {
                !on -> if (denied) tr("assist-oye-no-mic") else tr("assist-oye-sub") + if (m != null && !m.ready) " · $mb" else ""
                oye.at == Oye.At.Listening -> tr("assist-oye-on")
                oye.at == Oye.At.Held -> tr("assist-oye-held")
                oye.at == Oye.At.Deaf -> tr("assist-oye-deaf")
                else -> tr("assist-oye-missing")
            }) {
                Toggle(on, name) { v ->
                    if (v) ask.launch(listOfNotNull(Manifest.permission.RECORD_AUDIO, if (Build.VERSION.SDK_INT >= 33) Manifest.permission.POST_NOTIFICATIONS else null).toTypedArray()) else { oye.turn(false); again++ }
                }
            }
            AnimatedVisibility(!on && m?.ready == true) {
                Column { Divide(14.dp); Said(tr("assist-oye-model"), mb) { IconBtn("trash-2", tr("mobile-delete") + " · " + tr("assist-oye-model")) { oye.drop() } } }
            }
            AnimatedVisibility(on && lack != null) {
                Column {
                    Divide(14.dp)
                    when (lack) {
                        Oye.Lack.Model -> {
                            val part = if (m == null || m.bytes == 0uL) 0f else (m.done.toDouble() / m.bytes.toDouble()).toFloat()
                            val going = m?.going == true
                            Said(tr("assist-oye-model"), m?.trouble?.takeIf { !going } ?: if (going) trOf("mobile-ear-coming", "part" to (part * 100).toInt()) else mb) {
                                if (going) IconBtn("x", tr("mobile-cancel")) { oye.turn(false); again++ } else TextBtn(tr(if (m?.trouble != null) "mobile-retry" else "mobile-ear-download"), onClick = oye::get)
                            }
                            if (going) LinearProgressIndicator({ part }, Modifier.padding(14.dp, 0.dp, 14.dp, 14.dp).fillMaxWidth(), colors.accent, colors.chip, drawStopIndicator = {})
                        }
                        Oye.Lack.Role -> Said(tr("assist-oye-role"), tr("assist-oye-role-sub")) { TextBtn(tr("mobile-assist-pick")) { Assistant.choose(c) } }
                        Oye.Lack.Window -> Said(tr("assist-oye-window"), tr("assist-oye-window-sub")) { TextBtn(tr("assist-allow")) { oye.letWindow(c) } }
                        Oye.Lack.Mic -> Said(tr("assist-oye-no-mic"), null) { TextBtn(tr("assist-allow")) { ask.launch(arrayOf(Manifest.permission.RECORD_AUDIO)) } }
                        else -> {}
                    }
                }
            }
        }
    }
    if (lack != Oye.Lack.Android) Text(tr("assist-oye-cost"), Modifier.padding(6.dp, 8.dp, 6.dp, 0.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
}

/** As `Item`, but what it says is read whole. */
@Composable
private fun Said(title: String, sub: String?, end: @Composable () -> Unit = {}) = Row(Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(horizontal = 14.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
    Column(Modifier.weight(1f).padding(end = 10.dp)) {
        Text(title, color = colors.text, style = MaterialTheme.typography.bodyMedium)
        sub?.let { Text(it, color = colors.faint, style = MaterialTheme.typography.bodySmall) }
    }
    end()
}
