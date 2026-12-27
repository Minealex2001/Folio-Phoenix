package app.folio.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.PageRow
import app.folio.core.tr
import app.folio.core.trWith

/** The pages, at the side. */
@Composable
fun Tree(phone: Phone, side: Boolean = false) {
    val nb = phone.notebook?.id().orEmpty()
    var shut by remember(nb) { mutableStateOf(phone.likes.shut(nb)) }
    val fold = { id: String -> shut = if (id in shut) shut - id else shut + id; phone.likes.shut(nb, shut) }
    var making by remember { mutableStateOf<Making?>(null) }
    var plus by remember { mutableStateOf(false) }
    var asked by remember { mutableStateOf<PageRow?>(null) }
    // What hangs from a closed page is not shown.
    val hidden = HashSet<String>()
    val rows = phone.tree.filter { p ->
        val out = p.parent != null && (p.parent in hidden || p.parent in shut)
        if (out) hidden += p.id
        !out
    }
    val here = (phone.place as? Place.Page)?.id
    // Under a section, its pages start at the side.
    val sections = phone.tree.any { it.section }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().height(56.dp).padding(start = 16.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            NotebookName(phone, Modifier.weight(1f))
            IconBtn("plus", tr("mobile-new-page")) { plus = true }
        }
        if (side) Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 10.dp), Arrangement.SpaceBetween) { for (i in SECTIONS.indices) SectionBtn(phone, i) }
        val shape = RoundedCornerShape(12.dp)
        Row(Modifier.padding(horizontal = 12.dp).fillMaxWidth().height(if (side) 36.dp else 40.dp).clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable { phone.treeOpen = false; phone.palette = true }.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph("search", null, size = 17.dp, tint = colors.faint)
            Text(tr("mobile-search-hint"), Modifier.weight(1f).padding(start = 10.dp), colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
            if (side && typed()) Text("Ctrl K", color = colors.faint, style = MaterialTheme.typography.bodySmall)
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(8.dp, 10.dp, 8.dp, 20.dp)) {
            if (phone.favorites.isNotEmpty()) {
                item("favorites") { Group(tr("mobile-favorites"), "star") }
                items(phone.favorites, { "f " + it.id }) { p -> Leaf(phone, p, side, 0, false, p.id == here, Modifier.animateItem(), null, { asked = p }) { phone.go(Place.Page(p.id)) } }
                item("space") { Spacer(Modifier.height(10.dp)) }
            }
            items(rows, { it.id }) { p ->
                val turn = { fold(p.id) }
                if (p.section) Group(p.title, null, Modifier.animateItem().rightClick { asked = p }.combinedClickable(onLongClick = { asked = p }, onClick = turn)) { IconBtn("plus", tr("mobile-new-page"), size = 36.dp) { phone.newPage(p.id) } }
                else Leaf(phone, p, side, (p.depth.toInt() - if (sections) 1 else 0).coerceAtLeast(0), p.id in shut, p.id == here, Modifier.animateItem(), if (p.children) turn else null, { asked = p }) { if (p.folder) turn() else phone.go(Place.Page(p.id)) }
            }
        }
        if (side) MiniPlayer(phone)
        HorizontalDivider(color = colors.line)
        Row(Modifier.fillMaxWidth().height(if (side) 48.dp else 58.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (!side) IconBtn("house", tr("mobile-home")) { phone.home() }
            IconBtn("trash-2", tr("mobile-trash")) { phone.go(Place.Trash) }
            Spacer(Modifier.weight(1f))
            if (side) Me(phone) else IconBtn("settings", tr("mobile-settings")) { phone.go(Place.Settings) }
        }
    }
    asked?.let { p -> PageAsk(phone, p, { asked = null }) { making = it } }
    making?.let { m -> Name(phone, m) { making = null } }
    if (plus) Sheet({ plus = false }) {
        Item(tr("mobile-new-page"), onClick = { plus = false; phone.newPage(null) }, lead = { Lead("file-plus") })
        Item(tr("shell-chrome-new-folder"), onClick = { plus = false; making = Making.Folder(null) }, lead = { Lead("folder") })
        Item(tr("shell-chrome-new-section"), onClick = { plus = false; making = Making.Section }, lead = { Lead("layers") })
    }
}

/** What is being given a name. */
private sealed interface Making {
    data class Folder(val into: String?) : Making
    data object Section : Making
    data class Again(val p: PageRow) : Making
}

@Composable
private fun Name(phone: Phone, m: Making, onClose: () -> Unit) {
    var name by remember { mutableStateOf((m as? Making.Again)?.p?.title.orEmpty()) }
    val title = tr(when (m) { is Making.Folder -> "shell-chrome-new-folder"; Making.Section -> "shell-chrome-new-section"; is Making.Again -> "common-rename" })
    val go = {
        if (name.isNotBlank()) {
            phone.change { when (m) { is Making.Folder -> createFolder(m.into, name); Making.Section -> createSection(name); is Making.Again -> renamePage(m.p.id, name.trim()) } }
            onClose()
        }
    }
    Sheet(onClose) {
        Text(title, Modifier.padding(bottom = 12.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
        Field(name, tr("mobile-name"), focus = true, onDone = go) { name = it }
        Btn(tr("mobile-done"), Modifier.fillMaxWidth().padding(top = 14.dp), enabled = name.isNotBlank(), onClick = go)
    }
}

/** What can be done to a page, a folder or a section of the tree. */
@Composable
private fun PageAsk(phone: Phone, p: PageRow, onClose: () -> Unit, onName: (Making) -> Unit) {
    var moving by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    val fav = phone.favorites.any { it.id == p.id }
    val own = phone.tree.filter { it.parent == p.parent && it.section == p.section }
    val top = phone.tree.none { it.section }
    if (moving) return PagePick(phone, tr("mobile-move-to"), p.id, onClose, true) { to -> phone.change { movePageTo(p.id, to.id) } }
    Sheet(onClose) {
        Row(Modifier.padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            if (!p.section) PageIcon(p.icon, 24.dp, p.folder)
            Text(p.title.ifBlank { tr("mobile-untitled") }, Modifier.padding(start = 8.dp).weight(1f), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
            if (own.size > 1) {
                IconBtn("arrow-up", tr("mobile-block-up"), enabled = own.first().id != p.id) { phone.change { stepPage(p.id, true) } }
                IconBtn("arrow-down", tr("mobile-block-down"), enabled = own.last().id != p.id) { phone.change { stepPage(p.id, false) } }
            }
        }
        if (deleting) return@Sheet Away(phone, p, onClose)
        if (!p.section && !p.folder) Item(tr("mobile-open-tab"), onClick = { onClose(); phone.go(Place.Page(p.id), true) }, lead = { Lead("square-stack") })
        Item(tr("mobile-page-below"), onClick = { onClose(); phone.newPage(p.id) }, lead = { Lead("file-plus") })
        Item(tr("shell-chrome-new-folder"), onClick = { onClose(); onName(Making.Folder(p.id)) }, lead = { Lead("folder") })
        Item(tr("common-rename"), onClick = { onClose(); onName(Making.Again(p)) }, lead = { Lead("pencil") })
        if (!p.section) {
            Item(tr("mobile-move-to"), onClick = { moving = true }, lead = { Lead("move") })
            if (top && p.parent != null) Item(tr("mobile-to-top"), onClick = { onClose(); phone.change { movePageTo(p.id, null) } }, lead = { Lead("arrow-up") })
            Item(tr(if (p.folder) "shell-chrome-turn-into-page" else "shell-chrome-turn-into-folder"), onClick = { onClose(); if (!p.folder) phone.closeTab(p.id); phone.change { setFolder(p.id, !p.folder) } }, lead = { Lead(if (p.folder) "file-text" else "folder") })
            if (!p.folder) Item(tr("mobile-duplicate"), onClick = { onClose(); phone.duplicatePage(p.id) }, lead = { Lead("copy") })
            if (!p.folder) Item(tr(if (fav) "mobile-favorite-remove" else "mobile-favorite-add"), onClick = { onClose(); phone.favorite(p.id, !fav) }, lead = { Lead("star") })
        }
        val asks = p.section || p.folder && p.children
        Item(tr(if (p.section) "shell-chrome-delete-section" else "mobile-delete-page"), onClick = { if (asks) deleting = true else { onClose(); phone.trashPage(p.id) } }, danger = true, lead = { Lead("trash-2") })
    }
}

/** A folder or a section goes: and what it holds? */
@Composable
private fun Away(phone: Phone, p: PageRow, onClose: () -> Unit) {
    if (p.folder) {
        Item(tr("shell-chrome-delete-only-the-folder-its-contents-move"), tr("shell-chrome-the-pages-stay-where-the-folder-was"), { onClose(); phone.change { emptyFolder(p.id) } }, lead = { Lead("folder-open") })
        Item(tr("shell-chrome-move-the-folder-and-its-contents-to-tras"), tr("shell-chrome-you-can-recover-them-from-trash"), { onClose(); phone.trashPage(p.id) }, true, { Lead("trash-2") })
        return
    }
    val others = phone.tree.filter { it.section && it.id != p.id }
    for (o in others) Item(trWith("shell-chrome-move-them-to", "name", o.title), onClick = { onClose(); phone.change { deleteSection(p.id, o.id) } }, lead = { Lead("move") })
    if (others.isEmpty()) Item(tr("shell-chrome-leave-them-loose"), tr("shell-chrome-the-notebook-goes-back-to-having-no-sect"), { onClose(); phone.change { looseSection(p.id) } }, lead = { Lead("move") })
    Item(tr("shell-chrome-send-them-to-trash"), tr("shell-chrome-you-can-recover-them-from-trash"), { onClose(); phone.change { deleteSection(p.id, null) } }, true, { Lead("trash-2") })
}

@Composable
private fun Group(name: String, icon: String?, modifier: Modifier = Modifier, end: @Composable () -> Unit = {}) {
    Row(modifier.fillMaxWidth().height(40.dp).padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        icon?.let { Glyph(it, null, size = 14.dp, tint = colors.faint); Spacer(Modifier.width(6.dp)) }
        Text(name, Modifier.weight(1f), colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall)
        end()
    }
}

@Composable
private fun Leaf(phone: Phone, p: PageRow, side: Boolean, depth: Int, shut: Boolean, here: Boolean, modifier: Modifier, onFold: (() -> Unit)?, onAsk: () -> Unit, onOpen: () -> Unit) {
    val turn by animateFloatAsState(if (shut) 0f else 90f, label = "fold")
    val high = if (side) 36.dp else 42.dp
    Row(
        modifier.fillMaxWidth().height(high).clip(RoundedCornerShape(10.dp)).background(if (here) colors.surface else colors.chrome)
            .rightClick(f = onAsk).lifted(phone, p, onAsk).clickable(onClick = onOpen).padding(start = (depth.coerceAtMost(8) * 15).dp, end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(30.dp, high).then(if (onFold != null) Modifier.clickable(onClickLabel = p.title, onClick = onFold) else Modifier), Alignment.Center) { if (onFold != null) Glyph("chevron-right", null, Modifier.rotate(turn), 15.dp, colors.faint) }
        PageIcon(p.icon, 19.dp, p.folder)
        Spacer(Modifier.width(7.dp))
        Text(p.title.ifBlank { tr("mobile-untitled") }, color = if (here) colors.strong else colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
    }
}
