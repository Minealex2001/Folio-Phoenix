package app.folio.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import app.folio.Carry
import app.folio.Lent
import app.folio.Phone
import app.folio.Work
import app.folio.core.CopyAt
import app.folio.core.CopyLook
import app.folio.core.CopyPlans
import app.folio.core.CopyRow
import app.folio.core.NotebookRow
import app.folio.core.Problem
import app.folio.core.tr
import app.folio.core.trOf
import app.folio.said
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter

private val EVERY = listOf(60, 360, 1440, 10080)
private val KEEP = listOf(3, 5, 10, 20)

fun moment(ms: Long): String = Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).let { dayText(it.toLocalDate().toString()) + ", " + timeText((it.hour * 60 + it.minute).toUInt()) }

/** How the backups of the open notebook are made, and those there are. */
@Composable
fun CopiesScreen(phone: Phone) {
    val c = LocalContext.current
    val nb = phone.notebook
    val scope = rememberCoroutineScope()
    var plans by remember { mutableStateOf<CopyPlans?>(null) }
    var where by remember { mutableStateOf(Carry.where(c)) }
    var server by remember { mutableStateOf(false) }
    var leave by remember { mutableStateOf(false) }
    var chosen by remember { mutableStateOf<CopyRow?>(null) }
    var file by remember { mutableStateOf<String?>(null) }
    val cloud = nb != null && phone.email != null && !phone.out
    fun look() { if (nb != null) phone.call({}, { nb.copyPlans() }) { plans = it } }
    LaunchedEffect(phone.copies.seen) { look() }
    val folder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { u -> if (u != null) { Carry.kept(c, u); where = u; scope.launch { phone.copies.mirror() } } }
    val lost = tr("mobile-file-lost")
    val one = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { u -> if (u != null) scope.launch { withContext(Dispatchers.IO) { Lent.take(c, u) }?.let { file = it.path } ?: run { phone.notice = lost } } }
    Screen(tr("data-backup-section"), phone::goBack) {
        val p = plans
        if (nb != null && p != null) {
            Spacer(Modifier.height(12.dp))
            fun set(on: Boolean = p.on, every: UInt = p.everyMinutes, keep: UInt = p.keep) { phone.call(f = { nb.setCopies(on, every, keep) }) { look() } }
            Card {
                Item(tr("data-backup-auto"), p.lastMs?.let { trOf("data-backup-far-last", "date" to moment(it)) }, lead = { Lead("history") }) { Toggle(p.on, tr("data-backup-auto")) { set(on = it) } }
                AnimatedVisibility(p.on) {
                    Column(Modifier.padding(14.dp, 0.dp, 14.dp, 14.dp)) {
                        val every = (EVERY + p.everyMinutes.toInt()).distinct().sorted()
                        Label(tr("data-backup-frequency"))
                        PickOne(every.map(::often), every.indexOf(p.everyMinutes.toInt())) { set(every = every[it].toUInt()) }
                        val keep = (KEEP + p.keep.toInt()).distinct().sorted()
                        Label(tr("data-backup-keep"))
                        PickOne(keep.map { "$it" }, keep.indexOf(p.keep.toInt())) { set(keep = keep[it].toUInt()) }
                    }
                }
                Divide()
                Item(tr("mobile-copies-folder"), where?.let { Carry.name(c, it) ?: tr("data-backup-status-folder") } ?: tr("mobile-copies-folder-sub"), { folder.launch(null) }, phone.copies.lost, { Lead("folder") }) {
                    if (where != null) IconBtn("x", tr("mobile-remove")) { Carry.kept(c, null); where = null; phone.copies.changed() }
                }
            }
            Failed(p.error)
            Heading(tr("data-backup-list-section"))
            Rows(phone, CopyAt.HERE, tr("data-backup-now-row"), tr("mobile-copies-making"), tr("data-backup-none-yet"), { chosen = it })

            Heading(tr("data-backup-far-section"))
            val s = p.server
            if (s == null) Card { Item(tr("data-backup-far-set"), tr("mobile-copies-dav"), { server = true }, lead = { Lead("server") }) }
            else {
                Card {
                    Item(s, tr(if (phone.secret) "data-backup-far-sealed" else "mobile-copies-plain"), { server = true }, lead = { Lead("server") }) { IconBtn("x", tr("data-backup-far-stop")) { leave = true } }
                    Divide()
                    Item(tr("data-backup-far-on"), p.serverMs?.let { trOf("data-backup-far-last", "date" to moment(it)) }, lead = { Lead("refresh-cw") }) { Toggle(p.serverOn, tr("data-backup-far-on")) { on -> phone.call(f = { nb.setServerCopies(on) }) { scope.launch { phone.copies.look() } } } }
                }
                Failed(p.serverError)
                Spacer(Modifier.height(10.dp))
                Rows(phone, CopyAt.SERVER, tr("data-backup-far-now"), tr("mobile-copies-sending"), tr("data-backup-far-none"), { chosen = it }, s)
            }
            if (cloud) {
                Heading(tr("cloud-copy-section"))
                Card { Item(tr("cloud-copy-on"), p.cloudMs?.let { trOf("cloud-copy-last", "date" to moment(it)) } ?: tr("cloud-copy-daily"), lead = { Lead("cloud") }) { Toggle(p.cloudOn, tr("cloud-copy-on")) { on -> phone.call(f = { nb.setCloudCopies(on) }) { look(); if (on) scope.launch { phone.copies.look() } } } } }
                Failed(p.cloudError)
                Spacer(Modifier.height(10.dp))
                Rows(phone, CopyAt.CLOUD, tr("cloud-copy-now"), tr("mobile-copies-sending"), tr("cloud-copy-none"), { chosen = it })
            }
        }
        Spacer(Modifier.height(18.dp))
        Card { Item(tr("data-backup-from-file"), tr("mobile-copies-new"), { one.launch(arrayOf("*/*")) }, lead = { Lead("upload") }) }
    }
    if (server) ServerSheet(phone) { server = false; look(); phone.copies.changed() }
    if (leave) Sheet({ leave = false }) {
        Text(tr("data-backup-far-stop-ask"), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Text(tr("data-backup-far-stop-detail"), Modifier.padding(bottom = 18.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false) { leave = false }
            Btn(tr("data-backup-far-stop"), Modifier.weight(1f)) { leave = false; phone.call(f = { leaveServer() }) { look() } }
        }
    }
    chosen?.let { r -> CopySheet(phone, r) { chosen = null } }
    file?.let { RestoreSheet(phone, null, it) { file = null } }
}

private fun often(minutes: Int): String = when {
    minutes % 1440 == 0 -> trOf("data-backup-every-days", "count" to minutes / 1440)
    minutes % 60 == 0 -> trOf("data-backup-every-hours", "count" to minutes / 60)
    else -> trOf("data-backup-every-minutes", "count" to minutes)
}.replaceFirstChar(Char::uppercase)

/** Those there are at [at], and one more now. */
@Composable
private fun Rows(phone: Phone, at: CopyAt, now: String, making: String, none: String, onPick: (CopyRow) -> Unit, of: String = "") {
    val nb = phone.notebook ?: return
    val work = remember(at) { Work(phone) }
    var rows by remember(at, of) { mutableStateOf<List<CopyRow>?>(null) }
    var failed by remember(at, of) { mutableStateOf<String?>(null) }
    var all by remember(at) { mutableStateOf(false) }
    LaunchedEffect(at, of, phone.copies.seen) {
        withContext(Dispatchers.IO) { runCatching { nb.copies(at) } }.onSuccess { rows = it; failed = null }.onFailure { e -> if (e is Problem) { rows = rows ?: emptyList(); failed = e.said } else throw e }
    }
    val done = tr("mobile-copies-done")
    Card {
        if (work.busy) Column(Modifier.padding(horizontal = 14.dp)) { Working(making, work) }
        else Item(now, onClick = {
            failed = null
            phone.page?.flush()
            work.go({ failed = it; phone.copies.changed() }, { job -> nb.copyNow(at, job) }) { phone.notice = done; phone.copies.now() }
        }, lead = { Lead("plus") })
        val r = rows
        if (r == null) { Divide(); Item(tr("mobile-looking")) }
        else if (r.isEmpty()) { if (failed == null) { Divide(); Text(none, Modifier.padding(14.dp, 14.dp), colors.faint, style = MaterialTheme.typography.bodySmall) } }
        else {
            for (b in if (all) r else r.take(4)) {
                Divide()
                Item(moment(b.madeMs), listOfNotNull(b.size, b.keptUntilMs?.let { trOf("cloud-copy-locked", "date" to moment(it)) }).joinToString(" · "), { onPick(b) }, lead = { Lead("history") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
            }
            if (!all && r.size > 4) TextBtn(trOf("mobile-copies-more", "count" to r.size - 4), Modifier.align(Alignment.CenterHorizontally)) { all = true }
        }
    }
    Failed(failed)
}

/** One backup: a new notebook out of it, a file for another place, or away. */
@Composable
private fun CopySheet(phone: Phone, r: CopyRow, onClose: () -> Unit) {
    val c = LocalContext.current
    val nb = phone.notebook ?: return onClose()
    var back by remember { mutableStateOf(false) }
    if (back) return RestoreSheet(phone, r, null, onClose)
    val work = remember { Work(phone) }
    var failed by remember { mutableStateOf<String?>(null) }
    var sure by remember { mutableStateOf(false) }
    Sheet({ work.stop(); onClose() }) {
        Text(moment(r.madeMs), Modifier.padding(bottom = 4.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Text(listOfNotNull(r.notebook, r.size).joinToString(" · "), Modifier.padding(bottom = 10.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
        if (work.busy) Working(tr("mobile-copies-bringing"), work)
        else {
            if (r.notebook != null) {
                Item(tr("data-backup-restore-as-new"), tr("mobile-copies-same"), { back = true }, lead = { Lead("undo-2") })
                Item(tr("mobile-file-share"), onClick = {
                    failed = null
                    work.go({ failed = it }, { job -> bringCopy(r.at, r.id, Lent.out(c, "x").parentFile!!.path, job) }) { at ->
                        // Another app never sees the folder of the notebooks.
                        val f = File(at).let { f -> if (r.at == CopyAt.HERE) f.copyTo(Lent.out(c, f.name), true) else f }
                        onClose()
                        Lent.show(c, f, true)
                    }
                }, lead = { Lead("share-2") })
            }
            if (r.at != CopyAt.SERVER && r.keptUntilMs == null) Item(tr(if (sure) "mobile-copies-sure" else "mobile-delete"), onClick = { if (!sure) sure = true else phone.call({ failed = it.said }, { nb.deleteCopy(r.at, r.id) }) { phone.copies.now(); onClose() } }, danger = true, lead = { Lead("trash-2") })
        }
        Failed(failed)
    }
}

/** [row] or [file], checked whole and then made into a notebook of its own. */
@Composable
fun RestoreSheet(phone: Phone, row: CopyRow?, file: String?, onClose: () -> Unit) {
    val c = LocalContext.current
    val work = remember { Work(phone) }
    var at by remember { mutableStateOf(file) }
    var look by remember { mutableStateOf<CopyLook?>(null) }
    var failed by remember { mutableStateOf<String?>(null) }
    var made by remember { mutableStateOf<String?>(null) }
    var restoring by remember { mutableStateOf(false) }
    fun check(f: String) { at = f; work.go({ failed = it }, { job -> lookCopy(f, job) }) { look = it } }
    LaunchedEffect(Unit) {
        val f = at
        if (f != null) check(f)
        else if (row != null) work.go({ failed = it }, { job -> bringCopy(row.at, row.id, Lent.out(c, "x").parentFile!!.path, job) }, ::check)
    }
    Sheet({ work.stop(); if (made != null) phone.listAgain(); onClose() }) {
        AnimatedContent(made, label = "made") { m ->
            Column(Modifier.fillMaxWidth()) {
                val l = look
                Text(tr(if (m != null) "data-backup-restored-title" else if (failed != null) "data-backup-cannot-restore" else if (l != null) "data-backup-confirm-title" else "data-backup-checking-title"), Modifier.padding(bottom = 8.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                if (l != null) {
                    Text(listOf(l.notebook, moment(l.madeMs), l.size).joinToString(" · "), color = colors.text, style = MaterialTheme.typography.bodyMedium)
                    if (l.locked) Text(tr("data-backup-restored-encrypted"), Modifier.padding(top = 8.dp), colors.second, style = MaterialTheme.typography.bodySmall)
                    else if (m == null) Text(tr("cloud-copy-restore-sub"), Modifier.padding(top = 8.dp), colors.second, style = MaterialTheme.typography.bodySmall)
                }
                Failed(failed)
                Spacer(Modifier.height(16.dp))
                if (m != null) Btn(tr("data-backup-open-now"), Modifier.fillMaxWidth()) { onClose(); phone.openNew(m) }
                else if (work.busy) Working(tr(if (restoring) "data-backup-restoring" else if (at == null) "mobile-copies-bringing" else "data-impex-checking"), work)
                else if (l != null) Btn(tr("data-backup-restore-short"), Modifier.fillMaxWidth(), "undo-2") { failed = null; restoring = true; work.go({ failed = it; restoring = false }, { job -> restoreCopy(at!!, job) }) { made = it } }
            }
        }
    }
}

@Composable
private fun ServerSheet(phone: Phone, onClose: () -> Unit) {
    var address by remember { mutableStateOf("") }
    var user by remember { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var failed by remember { mutableStateOf<String?>(null) }
    val work = remember { Work(phone) }
    val can = address.isNotBlank() && secret.isNotEmpty()
    fun go() { if (can) { failed = null; work.go({ failed = it }, { useServer(address, user, secret) }) { onClose() } } }
    Sheet(onClose) {
        Text(tr("data-backup-far-set"), Modifier.padding(bottom = 14.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Field(address, tr("data-backup-far-address"), hint = tr("data-backup-far-address-hint"), url = true, focus = true, last = false) { address = it; failed = null }
        Spacer(Modifier.height(12.dp))
        Field(user, tr("data-backup-far-user"), email = true, last = false) { user = it; failed = null }
        Spacer(Modifier.height(12.dp))
        Field(secret, tr("data-backup-far-password"), secret = true, onDone = ::go) { secret = it; failed = null }
        if (!phone.secret) Text(tr("data-backup-far-plain"), Modifier.padding(top = 12.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
        Failed(failed)
        Spacer(Modifier.height(18.dp))
        Btn(tr(if (work.busy) "data-backup-far-connecting" else "data-backup-far-connect"), Modifier.fillMaxWidth(), busy = work.busy, enabled = can, onClick = ::go)
    }
}

/** The file of [n] is damaged: its last backup, or what can still be read. */
@Composable
fun DamagedSheet(phone: Phone, n: NotebookRow, onClose: () -> Unit) {
    var last by remember { mutableStateOf<CopyRow?>(null) }
    var back by remember { mutableStateOf(false) }
    var asks by remember { mutableStateOf(false) }
    var secret by remember { mutableStateOf("") }
    var failed by remember { mutableStateOf<String?>(null) }
    var lines by remember { mutableStateOf<Pair<String, String>?>(null) }
    val work = remember { Work(phone) }
    LaunchedEffect(n.id) { phone.call({}, { lastCopy(n.id) }) { last = it } }
    if (back) return RestoreSheet(phone, last, null, onClose)
    val (some, all) = tr("data-rescue-some-lost") to tr("data-rescue-all")
    fun go() {
        if (n.locked && !asks) { asks = true; return }
        failed = null
        work.go({ failed = it }, { rescue(n.id, secret.ifEmpty { null }) }) { lines = it.notebook to if (it.lost) some else all }
    }
    Sheet({ if (lines != null) phone.listAgain(); onClose() }) {
        AnimatedContent(lines, label = "saved") { l ->
            Column(Modifier.fillMaxWidth()) {
                if (l != null) {
                    Text(tr("data-rescue-done"), Modifier.padding(bottom = 8.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                    Text(l.second, color = colors.second, style = MaterialTheme.typography.bodyMedium)
                    Spacer(Modifier.height(16.dp))
                    Btn(tr("mobile-open"), Modifier.fillMaxWidth()) { onClose(); phone.openNew(l.first) }
                    return@Column
                }
                Text(trOf("data-rescue-title", "name" to n.name), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
                Text(tr("data-rescue-damaged") + " " + tr("data-rescue-hint"), Modifier.padding(bottom = 10.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                last?.let { Item(tr("data-rescue-latest"), moment(it.madeMs), { back = true }, lead = { Lead("history") }) }
                if (work.busy) Text(tr("data-rescue-running-detail"), Modifier.padding(vertical = 14.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                else Item(tr("data-rescue-go"), tr("data-rescue-go-detail"), ::go, lead = { Lead("shield-check") })
                AnimatedVisibility(asks && !work.busy) { Unlocked(secret, failed, ::go) { secret = it; failed = null } }
                if (!asks) Failed(failed)
            }
        }
    }
}

@Composable
private fun Unlocked(secret: String, failed: String?, go: () -> Unit, onChange: (String) -> Unit) = Column(Modifier.padding(top = 10.dp)) {
    Field(secret, tr("mobile-notebook-password"), secret = true, focus = true, error = failed != null, onDone = go, onChange = onChange)
    Failed(failed)
    Btn(tr("data-rescue-found-go"), Modifier.fillMaxWidth().padding(top = 14.dp), enabled = secret.isNotEmpty(), onClick = go)
}
