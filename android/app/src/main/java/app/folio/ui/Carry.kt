package app.folio.ui

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import app.folio.Carry
import app.folio.Lent
import app.folio.Phone
import app.folio.Place
import app.folio.Work
import app.folio.core.Carried
import app.folio.core.loosePages
import app.folio.core.tr
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** How far something long is, with a way to stop it. */
@Composable
fun Working(text: String, work: Work) {
    val part by animateFloatAsState(work.part ?: 0f, label = "part")
    var stopping by remember(work.job) { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().padding(vertical = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(if (stopping) tr("data-impex-cancelling") else text, Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
            Text(work.part?.let { "${(it * 100).toInt()} %" }.orEmpty(), color = colors.muted, style = MaterialTheme.typography.labelMedium)
        }
        Box(Modifier.fillMaxWidth().padding(top = 10.dp).height(4.dp).clip(RoundedCornerShape(2.dp)).background(colors.chip)) { Box(Modifier.fillMaxWidth(part).height(4.dp).background(colors.accent)) }
        TextBtn(tr("mobile-cancel"), Modifier.align(Alignment.End).padding(top = 4.dp)) { stopping = true; work.stop() }
    }
}

/** How it ended, line by line. */
@Composable
private fun Told(lines: List<String>) = Column(Modifier.fillMaxWidth().heightIn(max = 300.dp).verticalScroll(rememberScrollState())) {
    lines.forEachIndexed { i, l -> Text(l, Modifier.padding(top = if (i == 0) 0.dp else 5.dp), if (i == 0) colors.text else colors.second, style = if (i == 0) MaterialTheme.typography.bodyMedium else MaterialTheme.typography.bodySmall) }
}

private val FORMATS = listOf("markdown", "html", "pdf", "text")

/** [page], or the whole notebook, out of Folio: to a file of the phone or to another app. */
@Composable
fun ExportSheet(phone: Phone, page: String?, onClose: () -> Unit) {
    val c = LocalContext.current
    val nb = phone.notebook ?: return onClose()
    val work = remember { Work(phone) }
    val scope = rememberCoroutineScope()
    val below = remember { phone.tree.any { it.parent == page } }
    var scopeAt by remember { mutableIntStateOf(0) }
    var format by remember { mutableIntStateOf(0) }
    var secret by remember { mutableStateOf("") }
    var failed by remember { mutableStateOf<String?>(null) }
    var done by remember { mutableStateOf<Carried?>(null) }
    val kept = tr("mobile-export-kept")
    val lost = tr("mobile-export-lost")
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { to: Uri? ->
        val f = done?.file
        if (to != null && f != null) scope.launch { phone.notice = if (withContext(Dispatchers.IO) { Carry.save(c, File(f), to) }) kept else lost; onClose() }
    }
    fun go() {
        failed = null
        page?.let { phone.page?.flush() }
        work.go({ failed = it }, { job -> nb.exportPages(page, page == null || scopeAt == 1, FORMATS[format], Lent.out(c, "x").parentFile!!.path, secret.ifEmpty { null }, job) }) { done = it }
    }
    Sheet({ work.stop(); onClose() }) {
        AnimatedContent(done, label = "done") { d ->
            Column(Modifier.fillMaxWidth()) {
                if (d != null) {
                    Text(tr("data-impex-export-done"), Modifier.padding(bottom = 10.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                    Told(d.lines)
                    Spacer(Modifier.height(18.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        val f = File(d.file!!)
                        Btn(tr("mobile-file-share"), Modifier.weight(1f), "share-2", primary = false) { Lent.show(c, f, true) }
                        Btn(tr("mobile-save"), Modifier.weight(1f), "download") { save.launch(f.name) }
                    }
                    return@Column
                }
                Text(tr("data-impex-export-title"), Modifier.padding(bottom = 4.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                if (page != null && below) { Label(tr("data-impex-what-export")); PickOne(listOf(tr("data-impex-scope-page"), tr("data-impex-scope-tree")), scopeAt) { scopeAt = it } }
                Label(tr("data-impex-format"))
                PickOne(FORMATS.map { tr("shell-ext-export-$it-label") }, format) { format = it }
                Text(tr(if (phone.secret) "data-impex-warn-encrypted" else "data-impex-warn-plain"), Modifier.padding(top = 14.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
                if (phone.secret) { Spacer(Modifier.height(12.dp)); Field(secret, tr("data-impex-export-pw"), secret = true, error = failed != null, onDone = ::go) { secret = it; failed = null } }
                Failed(failed)
                Spacer(Modifier.height(16.dp))
                if (work.busy) Working(tr("data-impex-exporting"), work)
                else Btn(tr("data-impex-export-title"), Modifier.fillMaxWidth(), "upload", enabled = !phone.secret || secret.isNotEmpty(), onClick = ::go)
            }
        }
    }
}

/** What others wrote, into Folio. Loose pages go to the open notebook; the rest is a notebook of its own. */
@Composable
fun ImportSheet(phone: Phone, onClose: () -> Unit) {
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    val work = remember { Work(phone) }
    val writes = remember { phone.notebook?.writable() == true }
    var files by remember { mutableStateOf(emptyList<String>()) }
    var name by remember { mutableStateOf("") }
    var taking by remember { mutableStateOf(false) }
    var here by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    var lines by remember { mutableStateOf<List<String>?>(null) }
    var then by remember { mutableStateOf({}) }
    val lost = tr("mobile-file-lost")
    fun took(all: List<File>?) {
        taking = false
        if (all.isNullOrEmpty()) { failed = lost; return }
        files = all.map { it.path }
        name = all.first().let { if (it.isDirectory) it.name else it.nameWithoutExtension }
        here = phone.notebook != null && writes && loosePages(files)
    }
    val some = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { l ->
        if (l.isNotEmpty()) { taking = true; failed = null; scope.launch { took(withContext(Dispatchers.IO) { l.map { Lent.take(c, it) } }.let { r -> if (r.any { it == null }) null else r.filterNotNull() }) } }
    }
    val folder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { u ->
        if (u != null) { taking = true; failed = null; scope.launch { took(withContext(Dispatchers.IO) { Carry.folder(c, u) }?.let(::listOf)) } }
    }
    fun go() {
        failed = null
        val room = Lent.out(c, "x").parentFile!!.path
        val nb = phone.notebook
        if (here && nb != null) work.go({ failed = it }, { job -> nb.importPages(files, null, room, job) }) { r ->
            lines = r.lines
            then = { phone.look(); r.page?.let { phone.go(Place.Page(it)) } }
        } else work.go({ failed = it }, { job -> importNotebook(files, name.trim(), room, job) }) { r ->
            lines = r.lines
            then = { phone.openNew(r.notebook) }
        }
    }
    Sheet({ work.stop(); if (lines != null) phone.listAgain(); onClose() }) {
        AnimatedContent(lines, label = "done") { l ->
            Column(Modifier.fillMaxWidth()) {
                if (l != null) {
                    Text(tr("data-impex-import-done"), Modifier.padding(bottom = 10.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                    Told(l)
                    Spacer(Modifier.height(18.dp))
                    Btn(tr("mobile-open"), Modifier.fillMaxWidth()) { onClose(); then() }
                    return@Column
                }
                Text(tr("data-impex-import-title-plain"), Modifier.padding(bottom = 4.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                if (files.isEmpty()) {
                    Text(tr("mobile-import-what"), Modifier.padding(bottom = 10.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                    Item(tr("data-impex-pick-files"), onClick = { if (!taking) some.launch(arrayOf("*/*")) }, lead = { Lead("file-text") })
                    Item(tr("data-impex-pick-folder"), onClick = { if (!taking) folder.launch(null) }, lead = { Lead("folder") })
                    AnimatedVisibility(taking) { Text(tr("data-impex-preparing"), Modifier.padding(top = 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
                    Failed(failed)
                    return@Column
                }
                if (phone.notebook != null && writes && loosePages(files)) {
                    Label(tr("mobile-share-where"))
                    PickOne(listOf(phone.notebook!!.name(), tr("data-impex-create-notebook")), if (here) 0 else 1) { here = it == 0 }
                }
                AnimatedVisibility(!here) {
                    Column {
                        Spacer(Modifier.height(12.dp))
                        Field(name, tr("mobile-notebook-name")) { name = it }
                        Text(tr("data-impex-note-new"), Modifier.padding(top = 12.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
                    }
                }
                Failed(failed)
                Spacer(Modifier.height(16.dp))
                if (work.busy) Working(tr("data-impex-importing"), work)
                else Btn(tr("data-impex-import-title-plain"), Modifier.fillMaxWidth(), "download", enabled = here || name.isNotBlank(), onClick = ::go)
            }
        }
    }
}
