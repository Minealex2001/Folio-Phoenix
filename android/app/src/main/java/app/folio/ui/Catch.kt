package app.folio.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Catch
import app.folio.Phone
import app.folio.Place
import app.folio.core.pieces
import app.folio.core.tr
import app.folio.core.understood
import java.time.LocalDate

/** A note or a task in a line: «Llamar al dentista mañana a las 10». */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun CatchSheet(phone: Phone, first: Catch) {
    var what by remember { mutableStateOf(first) }
    var text by remember { mutableStateOf("") }
    val close = { phone.catching = null }
    fun keep() {
        if (text.isBlank()) return
        phone.caught(text.trim(), what)
        close()
    }
    Sheet(close) {
        Choose(listOf(tr("mobile-new-note"), tr("mobile-new-task")), what.ordinal) { what = Catch.entries[it] }
        Spacer(Modifier.height(14.dp))
        Field(text, tr(if (what == Catch.Task) "mobile-new-task" else "mobile-new-note"), hint = tr(if (what == Catch.Task) "mobile-task-hint" else "mobile-write-hint"), focus = true, onDone = ::keep) { text = it }
        AnimatedVisibility(what == Catch.Task) {
            val u = remember(text) { understood(text, LocalDate.now().toString()) }
            FlowRow(Modifier.fillMaxWidth().padding(top = 12.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                val day = u.day
                if (day != null) Chip(dayText(day) + (u.minute?.let { ", " + timeText(it) } ?: ""), "calendar", true)
                else for (w in listOf("mobile-task-today", "mobile-task-tomorrow")) Chip(tr(w), "calendar") { text = text.trimEnd() + " " + tr(w).lowercase() }
                if (u.minute != null) Chip(tr("mobile-will-tell"), "bell")
                priorityName(u.priority)?.let { Chip(it, "flag", true) }
                for (t in u.tags) Chip(t, "tag", true)
                Chip(tr("mobile-inbox"), "inbox")
            }
        }
        Spacer(Modifier.height(18.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Btn(tr("mobile-cancel"), Modifier.weight(.7f), primary = false, onClick = close)
            Btn(tr(if (what == Catch.Task) "mobile-keep-task" else "mobile-keep-note"), Modifier.weight(1.3f), enabled = text.isNotBlank()) { keep() }
        }
    }
}

/** Where what another app shared goes. */
@Composable
fun SharedSheet(phone: Phone) {
    val s = phone.sent ?: return
    if (phone.notebook == null || phone.place == Place.Opening) return
    val pages = remember(phone.recent, phone.favorites) { (phone.favorites.map { Triple(it.id, it.icon, it.title) } + phone.recent.map { Triple(it.page, it.icon, it.title) }).distinctBy { it.first }.filter { it.third != tr("shell-misc-inbox-title") }.take(8) }
    Sheet({ phone.sent = null }) {
        Text(tr("mobile-share-where"), color = colors.strong, style = MaterialTheme.typography.titleLarge)
        val what = pieces(s.text).joinToString("") { it.text }.ifEmpty { trOf("mobile-share-pictures", "n" to s.pictures.size) }
        Text(what, Modifier.padding(top = 6.dp, bottom = 10.dp), colors.second, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
        Item(tr("mobile-inbox"), onClick = { phone.keep(s, null) }, lead = { Box(Modifier.width(26.dp), Alignment.Center) { Glyph("inbox", null, size = 18.dp, tint = colors.muted) }; Spacer(Modifier.width(10.dp)) })
        for ((id, icon, title) in pages) Item(title.ifBlank { tr("mobile-untitled") }, onClick = { phone.keep(s, id) }, lead = { PageIcon(icon); Spacer(Modifier.width(10.dp)) })
    }
}
