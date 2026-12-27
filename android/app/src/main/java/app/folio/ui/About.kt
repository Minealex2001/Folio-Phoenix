package app.folio.ui

import android.net.Uri
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.dp
import app.folio.BuildConfig
import app.folio.Carry
import app.folio.Lent
import app.folio.Phone
import app.folio.Place
import app.folio.core.Borrowed
import app.folio.core.Fall
import app.folio.core.Falls
import app.folio.core.borrowed
import app.folio.core.borrowedText
import app.folio.core.tr
import app.folio.core.trOf
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val SOURCE = "https://github.com/Minealex2001/Folio-Phoenix"

/** The size of everything: letters, rows and buttons (`Density` of the desktop). */
val SIZES = listOf("compact", "normal", "large")

@Composable
fun AboutScreen(phone: Phone) {
    val web = LocalUriHandler.current
    var falls by remember { mutableStateOf<Falls?>(null) }
    var read by remember { mutableIntStateOf(0) }
    var open by remember { mutableStateOf(false) }
    LaunchedEffect(read) { phone.call({}, { falls() }) { falls = it } }
    Screen(tr("shell-about-title"), phone::goBack) {
        Text(tr("shell-about-tagline"), Modifier.padding(top = 4.dp, bottom = 14.dp), colors.second, style = MaterialTheme.typography.bodyLarge)
        Card {
            Item(tr("shell-about-version"), BuildConfig.VERSION_NAME + if (BuildConfig.DEBUG) " · " + tr("shell-about-build-debug") else "", lead = { Lead("info") })
            Divide()
            Item(tr("shell-about-source"), "GitHub", { runCatching { web.openUri(SOURCE) } }, lead = { Lead("code") }) { Glyph("external-link", null, size = 16.dp, tint = colors.faint) }
            Divide()
            Item(tr("shell-about-licenses"), onClick = { phone.go(Place.Licenses) }, lead = { Lead("file-text") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
        }
        Heading(tr("data-crash-section"))
        Card {
            Switch(tr("onb-crash-title"), null, phone.likes.tellFalls) { phone.likes.tellFalls(it) }
            Divide(14.dp)
            val last = falls?.last
            Item(tr("data-crash-latest"), if (last == null) tr("data-crash-none-saved") else moment(last.atMs), if (last == null) null else ({ open = true }), lead = { Lead("triangle-alert") })
            Divide()
            Item(tr("data-crash-clear"), null, { phone.call(f = { fallsClear() }, then = { read++; phone.notice = tr("data-crash-cleared") }) }, true, { Lead("trash-2") })
        }
        Text(tr("data-crash-intro"), Modifier.padding(top = 10.dp, start = 2.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    }
    val last = falls?.last
    if (open && last != null) FallSheet(phone, last, false) { open = false }
}

/** The one of the last time, once, for whoever asked to see them. */
@Composable
fun FallOffer(phone: Phone) {
    var last by remember { mutableStateOf<Fall?>(null) }
    LaunchedEffect(Unit) {
        phone.call({}, { falls().last?.takeIf { it.new }?.also { fallsSeen() } }) { if (phone.likes.tellFalls) last = it }
    }
    last?.let { FallSheet(phone, it, true) { last = null } }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun FallSheet(phone: Phone, f: Fall, fresh: Boolean, onClose: () -> Unit) {
    val c = LocalContext.current
    val web = LocalUriHandler.current
    val clip = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    val kept = tr("mobile-export-kept")
    val lost = tr("mobile-export-lost")
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { to: Uri? ->
        if (to != null) scope.launch {
            phone.notice = if (withContext(Dispatchers.IO) { Carry.save(c, Lent.out(c, "folio.txt").apply { writeText(f.text) }, to) }) kept else lost
        }
    }
    Sheet(onClose) {
        SheetTitle(tr(if (fresh) "data-crash-title-closed" else "data-crash-latest"), tr("data-crash-subtitle"))
        Report(f.text)
        FlowRow(Modifier.padding(top = 14.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            Btn(tr("mobile-copy"), icon = "copy") { clip.setText(AnnotatedString(f.text)); phone.notice = tr("data-crash-copied") }
            Btn(tr("data-crash-save-as"), icon = "download", primary = false) { save.launch("folio-${f.id}.txt") }
            TextBtn(tr("data-crash-open-issue")) { runCatching { web.openUri("$SOURCE/issues/new") } }
        }
    }
}

@Composable
private fun Report(text: String) = SelectionContainer {
    Text(
        text, Modifier.fillMaxWidth().heightIn(max = 340.dp).clip(RoundedCornerShape(12.dp)).background(colors.sunken).verticalScroll(rememberScrollState()).padding(12.dp),
        colors.second, style = MaterialTheme.typography.bodySmall.copy(fontFamily = mono),
    )
}

// ------------------------------------------------------------------ what others wrote

@Composable
fun LicensesScreen(phone: Phone) {
    var all by remember { mutableStateOf<List<Borrowed>?>(null) }
    var want by remember { mutableStateOf("") }
    var one by remember { mutableStateOf<Borrowed?>(null) }
    LaunchedEffect(Unit) { all = withContext(Dispatchers.IO) { borrowed() } }
    val found = remember(all, want) { fold(want.trim()).let { w -> all.orEmpty().filter { w.isEmpty() || w in fold(it.name) || w in fold(it.license) } } }
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("chevron-left", tr("mobile-back")) { phone.goBack() }
            Text(tr("shell-about-licenses"), Modifier.weight(1f).padding(start = 4.dp), colors.second, style = MaterialTheme.typography.titleSmall)
        }
        Field(want, tr("shell-about-search"), Modifier.padding(horizontal = 16.dp)) { want = it }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(6.dp, 10.dp, 6.dp, 40.dp)) {
            if (all != null) item { Text(if (want.isBlank()) trOf("shell-about-licenses-detail", "count" to found.size) else if (found.isEmpty()) tr("shell-about-no-match") else trOf("shell-about-results", "count" to found.size), Modifier.padding(14.dp, 4.dp, 14.dp, 10.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
            items(found, { "${it.name} ${it.version}" }) { b -> Item(b.name, b.version + " · " + b.license, { one = b }) }
        }
    }
    one?.let { b ->
        val web = LocalUriHandler.current
        var text by remember(b) { mutableStateOf("") }
        LaunchedEffect(b) { text = withContext(Dispatchers.IO) { b.texts.joinToString("\n\n\n") { borrowedText(it) } } }
        Sheet({ one = null }) {
            SheetTitle(b.name, b.version + " · " + b.license)
            AnimatedVisibility(text.isNotEmpty()) { Report(text) }
            if (b.url.startsWith("https://")) TextBtn(tr("shell-about-open-browser"), Modifier.padding(top = 6.dp)) { runCatching { web.openUri(b.url) } }
        }
    }
}

/** What Folio is and where it runs, for a report. */
fun system() = "Folio ${BuildConfig.VERSION_NAME}\nAndroid ${Build.VERSION.RELEASE} (${Build.VERSION.SDK_INT})\n${Build.MANUFACTURER} ${Build.MODEL} · ${Build.SUPPORTED_ABIS.firstOrNull().orEmpty()}"
