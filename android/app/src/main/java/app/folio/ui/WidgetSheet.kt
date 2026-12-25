package app.folio.ui

import android.appwidget.AppWidgetManager
import android.content.ComponentName
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import app.folio.Phone
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.folio.Choices
import app.folio.Kind
import app.folio.Wish
import app.folio.core.tr

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Chips(content: @Composable () -> Unit) = FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) { content() }

/** Which notebook, what it shows and how it looks: what each widget has of it. */
@Composable
fun WidgetSheet(kind: Kind, was: Wish, all: Choices, onClose: () -> Unit, onDone: (Wish) -> Unit) = Sheet(onClose) { WidgetWishes(kind, was, all, onDone) }

@Composable
fun ColumnScope.WidgetWishes(kind: Kind, was: Wish, all: Choices, onDone: (Wish) -> Unit) {
    // A page is of a notebook that can be read without its password.
    val open = all.notebooks.filter { !it.locked }
    var w by remember { mutableStateOf(if (kind == Kind.Page && open.none { it.id == was.notebook }) was.copy(notebook = open.firstOrNull()?.id.orEmpty(), page = "") else was) }
    val gone = w.notebook !in listOf(Wish.LAST, Wish.ALL) && all.notebooks.none { it.id == w.notebook }
    Text(tr(when (kind) { Kind.Tasks -> "mobile-tasks"; Kind.Quill -> "mobile-quill"; Kind.Make -> "mobile-widget-make"; Kind.Agenda -> "mobile-widget-agenda"; Kind.Page -> "mobile-widget-page"; Kind.Full -> "mobile-widget-full" }), color = colors.strong, style = MaterialTheme.typography.titleLarge)
    Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
        if (kind != Kind.Quill && kind != Kind.Make) {
            Label(tr("mobile-notebook"))
            Chips {
                // The board of another one is not in this one.
                fun of(id: String) = w.copy(notebook = id, what = if (w.what == "board") "today" else w.what, page = "", block = "")
                if (kind != Kind.Page) {
                    Chip(tr("mobile-widget-last"), null, w.notebook == Wish.LAST || gone) { w = of(Wish.LAST) }
                    Chip(tr("mobile-widget-all"), null, w.notebook == Wish.ALL) { w = of(Wish.ALL) }
                }
                for (n in if (kind == Kind.Page) open else all.notebooks) Chip(n.name, if (n.locked) "lock" else null, w.notebook == n.id) { if (w.notebook != n.id) w = of(n.id) }
            }
            if (kind == Kind.Page && open.isEmpty()) Text(tr("mobile-widget-locked"), color = colors.faint, style = MaterialTheme.typography.bodyMedium)
            AnimatedVisibility(kind != Kind.Page && all.notebooks.any { it.locked && (w.notebook == it.id || w.notebook == Wish.ALL) }) { Text(tr("mobile-widget-only-count"), Modifier.padding(top = 8.dp, start = 2.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
        }
        if (kind == Kind.Tasks) {
            Label(tr("mobile-widget-what"))
            val boards = all.boards.filter { b -> when (w.notebook) { Wish.ALL -> true; Wish.LAST -> b.notebook == all.notebooks.firstOrNull()?.id; else -> b.notebook == w.notebook } }
            Chips {
                for ((id, name) in listOf("today" to "mobile-widget-today", "week" to "mobile-widget-seven", "board" to "mobile-widget-a-board")) Chip(tr(name), null, w.what == id) {
                    w = if (id != "board") w.copy(what = id, page = "", block = "") else if (w.what == id) w else w.copy(what = id)
                }
            }
            AnimatedVisibility(w.what == "board") {
                Column {
                    Label(tr("mobile-widget-which-board"))
                    if (boards.isEmpty()) Text(tr("mobile-widget-no-boards"), Modifier.padding(start = 2.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
                    // A board is of its notebook: that is the one chosen with it.
                    Chips { for (b in boards) Chip(b.title.ifBlank { tr("mobile-untitled") } + if (w.notebook == Wish.ALL) " · ${b.inside}" else "", "square-kanban", w.block == b.block) { w = w.copy(notebook = b.notebook, page = b.page, block = b.block) } }
                }
            }
        }
        if (kind == Kind.Page && open.isNotEmpty()) {
            var ask by remember { mutableStateOf("") }
            Spacer(Modifier.height(14.dp))
            Field(ask, tr("mobile-widget-page"), hint = tr("mobile-search")) { ask = it }
            val seen = all.pages.filter { it.notebook == w.notebook && it.title.contains(ask.trim(), true) }
            if (seen.isEmpty()) Text(tr("mobile-search-none"), Modifier.padding(8.dp, 16.dp), colors.faint)
            LazyColumn(Modifier.padding(top = 6.dp).heightIn(max = 260.dp)) {
                items(seen, { it.page }) { p ->
                    Item(p.title.ifBlank { tr("mobile-untitled") }, p.inside, { w = w.copy(page = p.page) }, lead = { PageIcon(p.icon); Spacer(Modifier.width(10.dp)) }) { AnimatedVisibility(w.page == p.page) { Glyph("check", null, size = 18.dp, tint = colors.accent) } }
                }
            }
        }
        Label(tr("mobile-widget-look"))
        Chips { for ((id, name) in listOf("auto" to "mobile-widget-look-phone", "light" to "mobile-theme-light", "dark" to "mobile-theme-dark", "clear" to "mobile-widget-look-clear")) Chip(tr(name), null, w.look == id) { w = w.copy(look = id) } }
    }
    Spacer(Modifier.height(20.dp))
    val whole = if (kind == Kind.Page) w.page.isNotEmpty() else w.what != "board" || w.block.isNotEmpty()
    Btn(tr("mobile-done"), Modifier.fillMaxWidth(), enabled = whole) { onDone(if (gone) w.copy(notebook = Wish.LAST) else w) }
}

/**
 * «Página de Folio»: its widget on a page of the home screen of its own, where the phone had another one. The first two
 * steps are of the home screen, and each phone has its own: Folio can only do the third.
 */
@Composable
fun FolioPageSheet(phone: Phone, onClose: () -> Unit) = Sheet(onClose) {
    val c = LocalContext.current
    val system = remember { AppWidgetManager.getInstance(c) }
    val can = remember { system.isRequestPinAppWidgetSupported }
    val still = still()
    Text(tr("mobile-folio-page"), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
    Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
        for (i in 1..3) {
            // One after another, as they are done.
            var there by remember { mutableStateOf(false) }
            LaunchedEffect(Unit) { there = true }
            val on by animateFloatAsState(if (there) 1f else 0f, if (still) snap() else tween(320, 90 * i, Ease), label = "step")
            Row(Modifier.graphicsLayer { alpha = on; translationY = (1 - on) * 14.dp.toPx() }.padding(top = 14.dp)) {
                Box(Modifier.size(28.dp).clip(CircleShape).background(colors.accentSoft), Alignment.Center) { Text("$i", color = colors.accentText, style = MaterialTheme.typography.labelMedium) }
                Column(Modifier.weight(1f).padding(start = 12.dp, top = 3.dp)) {
                    Text(tr("mobile-folio-page-$i"), color = colors.strong, style = MaterialTheme.typography.titleSmall)
                    Text(tr(if (i == 3 && !can) "mobile-folio-page-3-hand" else "mobile-folio-page-$i-how"), Modifier.padding(top = 2.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
    }
    if (can) {
        Spacer(Modifier.height(22.dp))
        // Android asks where, and it may say no.
        Btn(tr("mobile-folio-page-add"), Modifier.fillMaxWidth(), "plus") { if (runCatching { system.requestPinAppWidget(ComponentName(c, Kind.Full.of), null, null) }.getOrDefault(false)) onClose() else phone.notice = tr("mobile-folio-page-3-hand") }
    }
}
