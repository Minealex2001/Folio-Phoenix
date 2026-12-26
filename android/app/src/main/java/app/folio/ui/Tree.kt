package app.folio.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.PageRow
import app.folio.core.tr

/** The pages, at the side. */
@Composable
fun Tree(phone: Phone) {
    var shut by rememberSaveable { mutableStateOf(emptyList<String>()) }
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
            IconBtn("file-plus", tr("mobile-new-page")) { phone.newPage(null) }
        }
        val shape = RoundedCornerShape(12.dp)
        Row(Modifier.padding(horizontal = 12.dp).fillMaxWidth().height(40.dp).clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable { phone.treeOpen = false; phone.palette = true }.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph("search", null, size = 17.dp, tint = colors.faint)
            Text(tr("mobile-search-hint"), Modifier.padding(start = 10.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(8.dp, 10.dp, 8.dp, 20.dp)) {
            if (phone.favorites.isNotEmpty()) {
                item("favorites") { Group(tr("mobile-favorites"), "star") }
                items(phone.favorites, { "f " + it.id }) { p -> Leaf(p, 0, false, p.id == here, Modifier.animateItem(), null, { asked = p }) { phone.go(Place.Page(p.id)) } }
                item("space") { Spacer(Modifier.height(10.dp)) }
            }
            items(rows, { it.id }) { p ->
                val fold = { shut = if (p.id in shut) shut - p.id else shut + p.id }
                if (p.section) Group(p.title, null, Modifier.animateItem().clickable(onClick = fold)) { IconBtn("plus", tr("mobile-new-page"), size = 36.dp) { phone.newPage(p.id) } }
                else Leaf(p, (p.depth.toInt() - if (sections) 1 else 0).coerceAtLeast(0), p.id in shut, p.id == here, Modifier.animateItem(), if (p.children) fold else null, { asked = p }) { phone.go(Place.Page(p.id)) }
            }
        }
        HorizontalDivider(color = colors.line)
        Row(Modifier.fillMaxWidth().height(58.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("house", tr("mobile-home")) { phone.home() }
            IconBtn("trash-2", tr("mobile-trash")) { phone.go(Place.Trash) }
            Spacer(Modifier.weight(1f))
            IconBtn("settings", tr("mobile-settings")) { phone.go(Place.Settings) }
        }
    }
    asked?.let { p ->
        val fav = phone.favorites.any { it.id == p.id }
        Sheet({ asked = null }) {
            Row(Modifier.padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                PageIcon(p.icon, 24.dp)
                Text(p.title.ifBlank { tr("mobile-untitled") }, Modifier.padding(start = 8.dp), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
            }
            Item(tr("mobile-open-tab"), onClick = { asked = null; phone.go(Place.Page(p.id), true) }, lead = { Lead("square-stack") })
            Item(tr("mobile-page-below"), onClick = { asked = null; phone.newPage(p.id) }, lead = { Lead("file-plus") })
            Item(tr("mobile-duplicate"), onClick = { asked = null; phone.duplicatePage(p.id) }, lead = { Lead("copy") })
            Item(tr(if (fav) "mobile-favorite-remove" else "mobile-favorite-add"), onClick = { asked = null; phone.favorite(p.id, !fav) }, lead = { Lead("star") })
            Item(tr("mobile-delete-page"), onClick = { asked = null; phone.trashPage(p.id) }, danger = true, lead = { Lead("trash-2") })
        }
    }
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
private fun Leaf(p: PageRow, depth: Int, shut: Boolean, here: Boolean, modifier: Modifier, onFold: (() -> Unit)?, onAsk: () -> Unit, onOpen: () -> Unit) {
    val turn by animateFloatAsState(if (shut) 0f else 90f, label = "fold")
    val feel = LocalHapticFeedback.current
    Row(
        modifier.fillMaxWidth().height(42.dp).clip(RoundedCornerShape(10.dp)).background(if (here) colors.surface else colors.chrome)
            .combinedClickable(onLongClick = { feel.performHapticFeedback(HapticFeedbackType.LongPress); onAsk() }, onClick = onOpen).padding(start = (depth.coerceAtMost(8) * 15).dp, end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(30.dp, 42.dp).then(if (onFold != null) Modifier.clickable(onClickLabel = p.title, onClick = onFold) else Modifier), Alignment.Center) { if (onFold != null) Glyph("chevron-right", null, Modifier.rotate(turn), 15.dp, colors.faint) }
        PageIcon(p.icon, 19.dp)
        Spacer(Modifier.width(7.dp))
        Text(p.title.ifBlank { tr("mobile-untitled") }, color = if (here) colors.strong else colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
    }
}
