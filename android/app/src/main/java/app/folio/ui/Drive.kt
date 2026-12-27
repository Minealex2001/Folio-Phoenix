package app.folio.ui

import android.text.format.Formatter
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.folio.Lent
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.Drive
import app.folio.core.DriveAct
import app.folio.core.DriveFile
import app.folio.core.DriveFolder
import app.folio.core.DriveFound
import app.folio.core.DrivePlace
import app.folio.core.Problem
import app.folio.core.tr
import app.folio.core.trOf
import app.folio.said
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private val SORTS = listOf("name" to "views-drive-sort-name", "added" to "views-drive-sort-added", "size" to "views-drive-sort-size", "kind" to "views-drive-sort-kind")
private val KIND = mapOf("image" to "image", "video" to "video", "audio" to "music")

private fun tint(c: String?): Color? = c?.let { runCatching { Color(android.graphics.Color.parseColor(it)) }.getOrNull() }

@Composable
private fun FileFace(phone: Phone, f: DriveFile, size: Dp) {
    val seen = if (f.kind == "image") pictureOf(phone, f.hash, 360) else null
    Box(Modifier.size(size).clip(RoundedCornerShape(10.dp)).background(colors.accentSoft), Alignment.Center) {
        if (seen != null) Image(seen, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) else Glyph(KIND[f.kind] ?: "file-text", null, size = 18.dp, tint = colors.accentText)
    }
}

/** What a folder has, in words. */
private fun DriveFolder.says(): String = when {
    files > 0u && folders > 0u -> trOf("views-drive-sub-both", "files" to files, "folders" to folders)
    folders > 0u -> trOf("views-drive-sub-folders", "count" to folders)
    files > 0u -> trOf("views-drive-sub-files", "count" to files)
    else -> tr("views-drive-sub-empty")
}

/** The files of a page: its first ones. Touched, all of them. */
@Composable
fun DriveCard(phone: Phone, page: PageState, l: Line) {
    val c = LocalContext.current
    val seen by produceState<Result<Drive>?>(null, l.id, page.edited) { value = withContext(phone.calls) { runCatching { phone.notebook!!.drive(page.id, l.id, null, "") } } }
    val shape = RoundedCornerShape(14.dp)
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp).clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable(role = Role.Button) { phone.go(Place.Drive(page.id, l.id, page.writable)) }) {
        Row(Modifier.padding(14.dp, 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph("folder", null, size = 17.dp, tint = colors.accentText)
            Text(tr("views-drive-title"), Modifier.weight(1f).padding(start = 10.dp), colors.strong, style = MaterialTheme.typography.titleSmall)
            seen?.getOrNull()?.let { Text("${it.total}", color = colors.faint, style = MaterialTheme.typography.bodySmall) }
        }
        val d = seen?.getOrNull()
        if (seen?.isFailure == true) Text(tr("views-drive-raw-title"), Modifier.padding(14.dp, 0.dp, 14.dp, 12.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
        if (d == null) return@Column
        if (d.folders.isEmpty() && d.files.isEmpty()) Text(tr("views-drive-empty-none"), Modifier.padding(14.dp, 0.dp, 14.dp, 12.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        for (f in d.folders.take(4)) { Divide(14.dp); Item(f.name, f.says(), lead = { Box(Modifier.padding(end = 12.dp).size(34.dp), Alignment.Center) { Glyph("folder", null, size = 20.dp, tint = tint(f.color) ?: colors.accent) } }) }
        for (f in d.files.take(4 - d.folders.size.coerceAtMost(4))) { Divide(14.dp); Item(f.name, f.bytes?.let { Formatter.formatShortFileSize(c, it.toLong()) }, lead = { Box(Modifier.padding(end = 12.dp)) { FileFace(phone, f, 34.dp) } }) }
    }
}

@Composable
fun DriveScreen(phone: Phone, at: Place.Drive) {
    val nb = phone.notebook ?: return
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    var read by remember { mutableIntStateOf(0) }
    var folder by rememberSaveable { mutableStateOf<String?>(null) }
    var find by rememberSaveable { mutableStateOf("") }
    var finding by rememberSaveable { mutableStateOf(false) }
    var sort by rememberSaveable { mutableStateOf("name") }
    var back by rememberSaveable { mutableStateOf(false) }
    var drive by remember { mutableStateOf<Drive?>(null) }
    var asked by remember { mutableStateOf<Any?>(null) }
    var sorting by remember { mutableStateOf(false) }
    var plus by remember { mutableStateOf(false) }
    var naming by remember { mutableStateOf(false) }
    var bringing by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var done by remember { mutableIntStateOf(0) }
    LaunchedEffect(at, folder, find, read, phone.edits) {
        try {
            drive = withContext(phone.calls) { nb.drive(at.page, at.block, folder, find) }
        } catch (e: Problem) {
            phone.notice = e.said
            phone.goBack()
        }
    }
    fun act(what: DriveAct) = phone.call(f = { nb.driveAct(at.page, at.block, what) }, then = { done++; read++; phone.look() })
    fun up() { val p = drive?.path.orEmpty(); if (find.isNotEmpty() || finding) { find = ""; finding = false } else if (p.isEmpty()) phone.goBack() else folder = p.getOrNull(p.size - 2)?.id }
    androidx.activity.compose.BackHandler(finding || folder != null) { up() }
    val lost = tr("mobile-file-lost")
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { l ->
        if (l.isNotEmpty()) scope.launch {
            busy = true
            for (u in l) {
                val f = withContext(Dispatchers.IO) { Lent.take(c, u) }
                if (f == null) { phone.notice = lost; continue }
                try { withContext(phone.calls) { nb.driveAdd(at.page, at.block, folder, f.path) }; done++ } catch (e: Problem) { phone.notice = e.said } finally { withContext(Dispatchers.IO) { f.delete() } }
                read++
            }
            busy = false
            phone.look()
        }
    }
    val none = tr("mobile-file-no-app")
    fun lend(f: DriveFile, share: Boolean) {
        val h = f.hash ?: return f.way?.let { open(phone, it) } ?: Unit
        phone.call(f = {
            val here = nb.file(h)?.here == true
            if (here) Lent.out(c, f.name).also { nb.fileOut(h, it.path) } else null
        }, then = { to -> if (to == null) phone.notice = trOf("views-drive-awaited", "name" to f.name) else if (!Lent.show(c, to, share)) phone.notice = none })
    }
    val d = drive
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
            Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                IconBtn("chevron-left", tr("mobile-back"), onClick = ::up)
                Text(d?.path?.lastOrNull()?.name ?: tr("views-drive-title"), Modifier.weight(1f).padding(start = 4.dp), colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                if (done > 0) IconBtn("undo-2", tr("mobile-undo")) { phone.call(f = { nb.undo(at.page) }, then = { done--; read++; phone.look() }) }
                IconBtn("search", tr("mobile-search"), on = finding) { finding = !finding; if (!finding) find = "" }
                IconBtn("sliders-horizontal", tr("views-drive-sort-by")) { sorting = true }
            }
            if (d == null) return@Column
            if (d.path.isNotEmpty() && find.isEmpty()) Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                Chip(tr("views-drive-title"), "folder") { folder = null }
                for (p in d.path) Chip(p.name, null, p == d.path.last()) { folder = p.id }
            }
            androidx.compose.animation.AnimatedVisibility(finding) { Box(Modifier.padding(16.dp, 10.dp, 16.dp, 0.dp)) { Seek(find, tr("views-drive-search-ph"), focus = true) { find = it } } }
            val files = remember(d, sort, back) {
                val by: Comparator<DriveFile> = when (sort) { "added" -> compareByDescending { it.addedMs ?: 0 }; "size" -> compareByDescending { it.bytes ?: 0uL }; "kind" -> compareBy({ it.kind }, { it.name.substringAfterLast('.', "").lowercase() }, { it.name.lowercase() }); else -> compareBy { it.name.lowercase() } }
                d.files.sortedWith(if (back) by.reversed() else by)
            }
            AnimatedContent(folder to d.list, Modifier.weight(1f), label = "folder") { (_, list) ->
                if (d.folders.isEmpty() && files.isEmpty()) Box(Modifier.fillMaxSize().padding(40.dp), Alignment.Center) { Text(tr(if (find.isNotEmpty()) "views-drive-empty-search" else if (folder != null) "views-drive-empty-folder" else "views-drive-empty-none"), color = colors.faint) }
                else if (list || find.isNotEmpty()) LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp, 8.dp, 16.dp, 110.dp)) {
                    items(d.folders, { it.id }) { f -> Column(Modifier.animateItem()) { Item(f.name, f.says(), { find = ""; finding = false; folder = f.id }, lead = { Box(Modifier.padding(end = 12.dp).size(38.dp), Alignment.Center) { Glyph("folder", null, size = 24.dp, tint = tint(f.color) ?: colors.accent) } }) { if (at.writable) IconBtn("ellipsis", tr("mobile-more"), size = 40.dp) { asked = f } }; Divide(14.dp) } }
                    items(files, { it.id }) { f -> Column(Modifier.animateItem()) { Item(f.name, listOfNotNull(f.bytes?.let { Formatter.formatShortFileSize(c, it.toLong()) }, f.inside.takeIf { find.isNotEmpty() && it.isNotEmpty() } ?: f.addedMs?.let(::moment)).joinToString(" · ").ifEmpty { null }, { lend(f, false) }, lead = { Box(Modifier.padding(end = 12.dp)) { FileFace(phone, f, 38.dp) } }) { IconBtn("ellipsis", tr("mobile-more"), size = 40.dp) { asked = f } }; Divide(14.dp) } }
                } else LazyVerticalGrid(GridCells.Adaptive(150.dp), Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp, 10.dp, 16.dp, 110.dp), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    items(d.folders, { it.id }) { f -> Tile(f.name, f.says(), Modifier.animateItem(), { folder = f.id }, { if (at.writable) asked = f }) { Glyph("folder", null, size = 40.dp, tint = tint(f.color) ?: colors.accent) } }
                    items(files, { it.id }) { f ->
                        Tile(f.name, f.bytes?.let { Formatter.formatShortFileSize(c, it.toLong()) }, Modifier.animateItem(), { lend(f, false) }, { asked = f }) {
                            val seen = if (f.kind == "image") pictureOf(phone, f.hash, 480) else null
                            if (seen != null) Image(seen, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) else Glyph(KIND[f.kind] ?: "file-text", null, size = 32.dp, tint = colors.accentText)
                        }
                    }
                }
            }
        }
        if (at.writable) Btn(tr("mobile-add"), Modifier.align(Alignment.BottomEnd).navigationBarsPadding().padding(16.dp), "plus", busy = busy) { plus = true }
    }
    if (d == null) return
    if (plus) Sheet({ plus = false }) {
        Item(tr("views-drive-add-files"), onClick = { plus = false; pick.launch(arrayOf("*/*")) }, lead = { Lead("upload") })
        Item(tr("views-drive-from-notebook"), onClick = { plus = false; bringing = true }, lead = { Lead("book-open") })
        Item(tr("views-drive-new-folder"), onClick = { plus = false; naming = true }, lead = { Lead("folder") })
    }
    if (naming) Naming(tr("views-drive-new-folder"), "", { naming = false }) { act(DriveAct.Folder(folder, it)) }
    if (bringing) Bring(phone, at, { bringing = false }) { act(DriveAct.Bring(it, folder)) }
    if (sorting) Sheet({ sorting = false }) {
        Choose(listOf(tr("mobile-drive-cards"), tr("views-tasks-mode-list")), if (d.list) 1 else 0) { if ((it == 1) != d.list) { if (at.writable) act(DriveAct.Rows(it == 1)) else drive = d.copy(list = it == 1) } }
        Label(tr("views-drive-sort-by"))
        for ((key, name) in SORTS) Item(tr(name), onClick = { if (sort == key) back = !back else { sort = key; back = false } }) { if (sort == key) Glyph(if (back) "arrow-up" else "arrow-down", null, size = 18.dp, tint = colors.accent) }
    }
    when (val a = asked) {
        is DriveFile -> Asked(phone, at, a.id, a.name, { asked = null }, ::act) {
            Item(tr("mobile-open"), onClick = { asked = null; lend(a, false) }, lead = { Lead("external-link") })
            if (a.hash != null) Item(tr("mobile-file-share"), onClick = { asked = null; lend(a, true) }, lead = { Lead("share-2") })
        }
        is DriveFolder -> Asked(phone, at, a.id, a.name, { asked = null }, ::act) {
            Label(tr("views-drive-folder-color"))
            Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), Arrangement.SpaceBetween) {
                for ((color, name) in PAINTS) {
                    val on = a.color.equals(color, true)
                    val ring by animateColorAsState(if (on) colors.strong else Color.Transparent, label = "ring")
                    val say = tr(name)
                    Box(Modifier.size(34.dp).clip(CircleShape).border(2.dp, ring, CircleShape).padding(4.dp).clip(CircleShape).background(tint(color) ?: colors.accent).clickable(role = Role.Button) { asked = null; act(DriveAct.Paint(a.id, color)) }.semantics { contentDescription = say })
                }
            }
        }
    }
}

/** The colours of a folder, as on the desktop. */
private val PAINTS = listOf(
    null to "views-drive-default", "#E57373" to "views-drive-color-red", "#FFB74D" to "views-drive-color-orange", "#FFD54F" to "views-drive-color-yellow", "#81C784" to "views-drive-color-green",
    "#4DB6AC" to "views-drive-color-teal", "#64B5F6" to "views-drive-color-blue", "#9575CD" to "views-drive-color-violet", "#F06292" to "views-drive-color-pink",
)

@Composable
private fun Tile(name: String, sub: String?, modifier: Modifier, onClick: () -> Unit, onHold: () -> Unit, face: @Composable () -> Unit) {
    val shape = RoundedCornerShape(14.dp)
    Column(modifier.clip(shape).background(colors.surface).border(1.dp, colors.line, shape).rightClick(f = onHold).combinedClickable(role = Role.Button, onLongClick = onHold, onClick = onClick)) {
        Box(Modifier.fillMaxWidth().height(96.dp).background(colors.sunken), Alignment.Center) { face() }
        Column(Modifier.padding(12.dp, 9.dp)) {
            Text(name, color = colors.strong, maxLines = 1, overflow = TextOverflow.MiddleEllipsis, style = MaterialTheme.typography.labelLarge)
            Text(sub.orEmpty(), color = colors.faint, maxLines = 1, style = MaterialTheme.typography.bodySmall)
        }
    }
}

/** What is done to a file or a folder. */
@Composable
private fun Asked(phone: Phone, at: Place.Drive, id: String, name: String, onClose: () -> Unit, act: (DriveAct) -> Unit, first: @Composable () -> Unit) {
    var renaming by remember { mutableStateOf(false) }
    var places by remember { mutableStateOf<List<DrivePlace>?>(null) }
    if (renaming) return Naming(tr("mobile-drive-rename"), name, onClose) { act(DriveAct.Rename(id, it)) }
    Sheet(onClose) {
        Text(name, Modifier.padding(bottom = 8.dp), colors.strong, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleLarge)
        AnimatedContent(places, label = "places") { l ->
            Column {
                if (l == null) {
                    first()
                    if (at.writable) {
                        Item(tr("mobile-drive-rename"), onClick = { renaming = true }, lead = { Lead("pencil") })
                        Item(tr("views-drive-move-to"), onClick = { phone.notebook?.let { nb -> phone.call(f = { nb.drivePlaces(at.page, at.block, id) }) { places = it } } }, lead = { Lead("move") })
                        Item(tr("mobile-delete"), onClick = { onClose(); act(DriveAct.Drop(id)) }, danger = true, lead = { Lead("trash-2") })
                    }
                } else LazyColumn(Modifier.heightIn(max = 420.dp)) {
                    item { Item(tr("views-drive-title"), onClick = { onClose(); act(DriveAct.Move(id, null)) }, lead = { Lead("folder") }) }
                    items(l, { it.id }) { p -> Row { Spacer(Modifier.width(18.dp * (p.depth.toInt() + 1))); Item(p.name, onClick = { onClose(); act(DriveAct.Move(id, p.id)) }, lead = { Lead("folder") }) } }
                }
            }
        }
    }
}

@Composable
private fun Naming(title: String, was: String, onClose: () -> Unit, onDone: (String) -> Unit) {
    var name by remember { mutableStateOf(was) }
    fun go() { if (name.isBlank()) return; onClose(); if (name.trim() != was) onDone(name.trim()) }
    Sheet(onClose) {
        Field(name, title, focus = true, onDone = ::go) { name = it }
        Btn(tr("mobile-save"), Modifier.fillMaxWidth().padding(top = 16.dp), enabled = name.isNotBlank(), onClick = ::go)
    }
}

/** Those of the pages, to be seen here too. */
@Composable
private fun Bring(phone: Phone, at: Place.Drive, onClose: () -> Unit, onDone: (List<DriveFound>) -> Unit) {
    var all by remember { mutableStateOf<List<DriveFound>?>(null) }
    var picked by remember { mutableStateOf(emptySet<DriveFound>()) }
    LaunchedEffect(Unit) { phone.notebook?.let { nb -> phone.call(f = { nb.driveFound(at.page, at.block) }) { all = it } } }
    Sheet(onClose) {
        Text(tr("views-drive-imp-title"), Modifier.padding(bottom = 10.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        val l = all
        if (l.isNullOrEmpty()) Text(tr(if (l == null) "views-drive-imp-searching" else "views-drive-imp-none"), Modifier.padding(vertical = 20.dp), colors.faint)
        else {
            LazyColumn(Modifier.heightIn(max = 420.dp)) {
                items(l) { f -> val on = f in picked; Item(f.name, f.pageTitle, { picked = if (on) picked - f else picked + f }, lead = { Lead(KIND[f.kind] ?: "file-text") }) { if (on) Glyph("check", null, size = 18.dp, tint = colors.accent) } }
            }
            Btn(if (picked.isEmpty()) tr("views-drive-imp-pick") else trOf("views-drive-imp-add-n", "count" to picked.size), Modifier.fillMaxWidth().padding(top = 14.dp), enabled = picked.isNotEmpty()) { onClose(); onDone(l.filter { it in picked }) }
        }
    }
}
