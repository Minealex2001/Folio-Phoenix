package app.folio.ui

import android.Manifest
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.withInfiniteAnimationFrameNanos
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.folio.Assistant
import app.folio.FolioPhone
import app.folio.Learning
import app.folio.Oye
import app.folio.OyeService
import app.folio.core.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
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
    /** It was turned on now: once it can, it learns the voice. */
    var wants by remember { mutableStateOf(false) }
    var learning by remember { mutableStateOf(false) }
    LaunchedEffect(looked, again) { withContext(Dispatchers.IO) { oye.look() }; oye.go() }
    LaunchedEffect(wants, m?.ready, oye.voice) { val v = oye.voice; if (wants && m?.ready == true && v != null) { wants = false; learning = !v.learnt } }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { got ->
        denied = got[Manifest.permission.RECORD_AUDIO] == false
        oye.turn(!denied)
        wants = !denied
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
                    if (v) ask.launch(listOfNotNull(Manifest.permission.RECORD_AUDIO, if (Build.VERSION.SDK_INT >= 33 && oye.late) Manifest.permission.POST_NOTIFICATIONS else null).toTypedArray()) else { wants = false; oye.turn(false); again++ }
                }
            }
            AnimatedVisibility(on && lack == null) {
                Column {
                    val learnt = oye.voice?.learnt == true
                    Divide(14.dp)
                    Said(tr("assist-mine"), tr(if (learnt) "assist-mine-on" else "assist-mine-off")) { if (!learnt) TextBtn(tr("assist-mine-learn")) { learning = true } }
                    AnimatedVisibility(learnt) {
                        Row(Modifier.padding(start = 2.dp, end = 2.dp, bottom = 6.dp)) { TextBtn(tr("assist-mine-again")) { learning = true }; TextBtn(tr("assist-mine-forget"), onClick = oye::forgetVoice) }
                    }
                }
            }
            AnimatedVisibility(on && lack == null) {
                Column {
                    Divide(14.dp)
                    Said(tr("assist-oye-ask"), tr(if (app.likes.oyeSends) "assist-oye-ask-off" else "assist-oye-ask-on")) { Toggle(!app.likes.oyeSends, tr("assist-oye-ask")) { app.likes.oyeSends(!it) } }
                }
            }
            // Where Android does not keep Folio up, it asks for a notice while the microphone is used from behind.
            AnimatedVisibility(on && lack == null && !oye.up) {
                Column {
                    Divide(14.dp)
                    Said(tr("assist-oye-notice"), tr(if (oye.late) "assist-oye-notice-late" else "assist-oye-notice-sub")) {
                        TextBtn(tr("assist-oye-notice-hide")) { runCatching { c.startActivity(Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, c.packageName).putExtra(Settings.EXTRA_CHANNEL_ID, OyeService.CHANNEL)) } }
                    }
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
    if (learning) Sheet({ learning = false }) { Lesson(app) { learning = false } }
}

/** «Di “Oye Quill”», a few times: from then on it answers to that voice. */
@Composable
fun Lesson(app: FolioPhone, l: Learning = remember { Learning(app) }, rig: Rig = remember { Rig() }, onClose: () -> Unit) {
    val still = still()
    val hues = Hues.of(app.likes.accent, colors.accent)
    LaunchedEffect(l) { l.start() }
    // Away from here nobody hears.
    DisposableEffect(l) { onDispose { l.end() } }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { onClose() }
    val pose = if (l.done) Pose.Done else if (l.failed) Pose.Fail else Pose.Listen
    LaunchedEffect(pose, l.heard) {
        if (l.heard > 0 && !l.done && !l.failed) { rig.to(Pose.Done, true); if (still) rig.settle(); delay(900) }
        rig.to(pose, pose != Pose.Listen)
        if (still) rig.settle()
    }
    if (!still) LaunchedEffect(Unit) { var last = withInfiniteAnimationFrameNanos { it }; while (true) withInfiniteAnimationFrameNanos { rig.step(((it - last) / 1e9f).coerceIn(0f, .05f), l.level); last = it } }
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp), Arrangement.spacedBy(14.dp), Alignment.CenterHorizontally) {
        Quill(rig, hues, Modifier.size(96.dp))
        Text(tr(if (l.done) "assist-mine-done" else if (l.failed && l.unkept) "assist-mine-not-kept" else if (l.failed) "assist-mine-failed" else "assist-mine-say"), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, colors.strong, textAlign = TextAlign.Center, style = MaterialTheme.typography.headlineSmall)
        if (!l.failed) Row(Modifier.semantics(true) { contentDescription = "${l.heard} / ${l.of}" }, Arrangement.spacedBy(9.dp)) {
            for (i in 0 until l.of) {
                val on by animateFloatAsState(if (i < l.heard) 1f else 0f, if (still) snap() else tween(320), label = "one")
                Box(Modifier.size(12.dp).clip(CircleShape).background(lerp(colors.lineStrong, colors.accent, on)))
            }
        }
        if (!l.done && !l.failed) Loud(l.level.coerceIn(0f, 1f), Modifier.fillMaxWidth())
        Text(l.again?.takeIf { !l.done && !l.failed }.orEmpty(), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, colors.second, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyMedium)
        if (l.done) Btn(tr("mobile-done"), Modifier.fillMaxWidth(), onClick = onClose)
        else {
            if (l.failed) Btn(tr("mobile-retry"), Modifier.fillMaxWidth(), onClick = l::start)
            Btn(tr("assist-mine-any"), Modifier.fillMaxWidth(), primary = false, onClick = onClose)
        }
    }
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
