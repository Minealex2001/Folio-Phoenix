package app.folio.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.folio.Phone
import app.folio.Place
import app.folio.core.Glance
import app.folio.core.tr
import kotlinx.coroutines.withContext

/** The pages open, small. */
@Composable
fun TabsScreen(phone: Phone) {
    val last = phone.lastPage
    fun fresh() {
        phone.elsewhere = true
        phone.palette = true
    }
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(56.dp).padding(start = 18.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(trOf("mobile-tabs-count", "n" to phone.tabs.size), Modifier.weight(1f), colors.strong, style = MaterialTheme.typography.titleLarge)
            if (phone.tabs.isNotEmpty()) IconBtn("trash-2", tr("mobile-tabs-close")) { phone.closeTabs() }
            IconBtn("plus", tr("mobile-tab-new")) { fresh() }
            Chip(tr("mobile-done")) { if (phone.canGoBack) phone.goBack() else phone.home() }
        }
        LazyVerticalGrid(GridCells.Adaptive(158.dp), contentPadding = PaddingValues(16.dp, 6.dp, 16.dp, 24.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            items(phone.tabs, { it }) { id -> Small(phone, id, id == last, Modifier.animateItem()) }
            item("new") {
                val shape = RoundedCornerShape(16.dp)
                Column(Modifier.animateItem().height(214.dp).clip(shape).background(colors.sunken).border(1.dp, colors.line, shape).clickable(role = Role.Button) { fresh() }, Arrangement.Center, Alignment.CenterHorizontally) {
                    Glyph("plus", null, size = 20.dp, tint = colors.faint)
                    Text(tr("mobile-tab-new"), Modifier.padding(top = 8.dp), colors.faint, style = MaterialTheme.typography.labelMedium)
                }
            }
        }
    }
}

@Composable
private fun Small(phone: Phone, id: String, here: Boolean, modifier: Modifier) {
    val nb = phone.notebook ?: return
    val g by produceState<Glance?>(null, id, phone.tree) { value = withContext(phone.calls) { runCatching { nb.glance(id) }.getOrNull() } ?: value }
    val title = g?.title?.ifBlank { tr("mobile-untitled") }.orEmpty()
    val shape = RoundedCornerShape(16.dp)
    Column(modifier.height(214.dp).clip(shape).background(colors.surface).border(if (here) 2.dp else 1.dp, if (here) colors.accent else colors.line, shape).clickable { phone.go(Place.Page(id)) }) {
        Row(Modifier.fillMaxWidth().height(36.dp).padding(start = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            PageIcon(g?.icon, 16.dp)
            Text(title, Modifier.weight(1f).padding(start = 4.dp), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall)
            IconBtn("x", tr("mobile-tab-close"), size = 34.dp) { phone.closeTab(id) }
        }
        g?.cover?.let { CoverBand(phone, it, 40.dp) }
        Column(Modifier.padding(12.dp, 10.dp)) {
            Text(title, color = colors.strong, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall.copy(fontFamily = serif))
            Spacer(Modifier.height(6.dp))
            for (l in g?.lines.orEmpty()) Text(l, color = colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall.copy(fontSize = 9.5.sp, lineHeight = 14.sp))
        }
    }
}
