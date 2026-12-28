package app.folio.ui

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import app.folio.Assistant
import app.folio.Door
import app.folio.FolioPhone
import app.folio.Heard
import app.folio.Phone
import app.folio.Sent
import app.folio.Voice
import app.folio.core.tr
import app.folio.smaller

/** What begins outside of the app: with the camera or with the voice. */
@Composable
fun Doors(phone: Phone) {
    // The camera is another app: whom the photograph was for is remembered while it is there.
    var forQuill by rememberSaveable { mutableStateOf(false) }
    val take = camera(phone) { b, name ->
        if (forQuill) { phone.quill.photo = smaller(b); phone.quill.show(); phone.quill.typing = true }
        else phone.sent = Sent("", pictures = listOf(b to name))
    }
    val door = phone.door
    LaunchedEffect(door) {
        if (door != Door.Shot && door != Door.AskPhoto) return@LaunchedEffect
        forQuill = door == Door.AskPhoto
        phone.door = null
        take()
    }
    if (door == Door.Dictate) DictateSheet({ phone.door = null }) { phone.door = null; phone.sent = Sent(it) }
    if (door == Door.AskVoice) DictateSheet({ phone.door = null }) { phone.door = null; phone.quill.show(it, phone.likes.sendAtEnd) }
}

/** Says what is heard while it is heard; the words can be mended before they go. */
@Composable
fun DictateSheet(onClose: () -> Unit, onDone: (String) -> Unit) {
    val app = LocalContext.current.applicationContext as FolioPhone
    var words by remember { mutableStateOf("") }
    var level by remember { mutableFloatStateOf(0f) }
    var hearing by remember { mutableStateOf(true) }
    var why by remember { mutableStateOf<String?>(null) }
    val voice = remember {
        // What was said before goes on: the phone stops listening at each silence.
        var before = ""
        fun all(t: String) = if (before.isEmpty()) t else "$before $t"
        Voice(app, Assistant.tongueOf(app), object : Heard {
            override fun part(text: String) { words = all(text) }
            override fun loud(now: Float) { level = now }
            override fun said(text: String) { words = all(text); before = words; hearing = false }
            override fun nothing() { hearing = false }
            override fun failed() { hearing = false; why = tr("mobile-assist-no-voice") }
        }) to { t: String -> before = t }
    }
    fun listen() { voice.second(words.trim()); why = null; hearing = true; voice.first.start() }
    val may = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { if (it) listen() else { hearing = false; why = tr("mobile-assist-no-mic") } }
    LaunchedEffect(Unit) { may.launch(Manifest.permission.RECORD_AUDIO) }
    DisposableEffect(Unit) { app.oye.hold("dictate", true); onDispose { voice.first.stop(); app.oye.hold("dictate", false) } }
    Sheet(onClose) {
        Column(Modifier.imePadding()) {
            Row(Modifier.padding(bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                Mascot(42.dp, thinks = hearing)
                Text(tr(if (hearing) "mobile-assist-listening" else "mobile-widget-dictated"), Modifier.weight(1f).padding(horizontal = 11.dp), colors.muted, style = MaterialTheme.typography.labelMedium)
            }
            AnimatedContent(hearing, label = "hearing") { on ->
                Column {
                    if (on) {
                        Text(words, Modifier.fillMaxWidth().heightIn(min = 34.dp, max = 260.dp).verticalScroll(rememberScrollState(), reverseScrolling = true), colors.strong, style = MaterialTheme.typography.titleLarge)
                        Row(Modifier.padding(top = 14.dp).fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            IconBtn("type", tr("mobile-assist-write")) { voice.first.stop(); hearing = false }
                            Loud(level, Modifier.weight(1f))
                            Round("arrow-up", tr("mobile-done"), words.isNotBlank()) { voice.first.stop(); onDone(words.trim()) }
                        }
                    } else {
                        why?.let { Text(it, Modifier.padding(bottom = 10.dp), colors.second, style = MaterialTheme.typography.bodyMedium) }
                        Field(words, tr("mobile-widget-dictated"), lines = 3) { words = it }
                        Spacer(Modifier.height(14.dp))
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            IconBtn("mic", tr("mobile-assist-speak"), size = 48.dp) { may.launch(Manifest.permission.RECORD_AUDIO) }
                            Spacer(Modifier.weight(1f))
                            Round("arrow-up", tr("mobile-done"), words.isNotBlank()) { onDone(words.trim()) }
                        }
                    }
                }
            }
        }
    }
}
