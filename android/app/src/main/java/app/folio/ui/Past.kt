package app.folio.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.folio.Line
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.Against
import app.folio.core.Problem
import app.folio.core.Tie
import app.folio.core.Ties
import app.folio.core.Version
import app.folio.core.VersionLook
import app.folio.core.VersionMark
import app.folio.core.tr
import app.folio.said
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** How many of each are seen until the rest is asked for. */
private const val FEW = 6

private fun dated(ms: Long): LocalDateTime = Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).toLocalDateTime()
private fun hour(ms: Long): String = dated(ms).let { timeText((it.hour * 60 + it.minute).toUInt()) }
private fun day(d: LocalDate): String = dayText("$d").replaceFirstChar(Char::uppercase)

@Composable
private fun well() = if (colors.content.red < .5f) Color(0xFFA9C06A) else Color(0xFF5F7A2E)

@Composable
private fun Nothing(text: String) = Text(text, Modifier.padding(2.dp, 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)

// -- how it was

/** How the page was, day by day. */
@Composable
fun History(phone: Phone, page: PageState) {
    val nb = phone.notebook
    var read by remember { mutableIntStateOf(0) }
    var asked by remember { mutableStateOf<Version?>(null) }
    var keeping by remember { mutableStateOf(false) }
    var bringing by remember { mutableStateOf<Long?>(null) }
    val l by produceState<List<Version>?>(null, page.id, page.past, read) { value = withContext(phone.calls) { runCatching { nb?.versions(page.id) }.getOrNull() } ?: value }
    val saved = tr("views-history-saved")
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) { Label(tr("mobile-history")) }
        if (page.writable) IconBtn("plus", tr("views-history-save-now"), size = 40.dp) { keeping = true }
    }
    val list = l ?: return
    if (list.isEmpty()) return Nothing(tr("mobile-history-none"))
    fun see(v: Version) {
        if (v.id > 0) { page.past = v.id; return }
        bringing = v.id
        phone.call(failed = { bringing = null; phone.notice = it.said }, f = { bringVersion(v.id) }, then = { bringing = null; read++; page.past = it })
    }
    for ((d, of) in list.groupBy { dated(it.atMs).toLocalDate() }) {
        Text(day(d), Modifier.padding(start = 2.dp, top = 12.dp, bottom = 2.dp), colors.faint, style = MaterialTheme.typography.labelSmall)
        for (v in of) Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable { see(v) }.padding(start = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
                Text(listOfNotNull(hour(v.atMs), v.label).joinToString(" · "), color = if (v.label != null) colors.strong else colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                val far = if (v.id < 0) tr("views-history-elsewhere") else null
                Text(if (bringing == v.id) tr("views-history-loading-version") else listOfNotNull(far, v.reason, v.change).joinToString(" · "), color = colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
            }
            if (v.pinned) Glyph("pin", tr("views-history-unpin"), size = 14.dp, tint = colors.accent)
            if (v.id < 0) Glyph("cloud", tr("views-history-elsewhere"), Modifier.padding(horizontal = 12.dp), size = 16.dp, tint = colors.faint)
            else if (page.writable) IconBtn("ellipsis", tr("mobile-more"), size = 40.dp) { asked = v }
        }
    }
    if (keeping) Naming(tr("views-history-save-now"), "", tr("views-history-form-save-hint"), { keeping = false }) { name ->
        keeping = false
        page.flush()
        phone.call(f = { nb?.saveVersion(page.id, name) }, then = { read++; phone.notice = saved })
    }
    asked?.let { v -> VersionSheet(phone, v, { asked = null }) { read++ } }
}

@Composable
private fun Naming(title: String, now: String, hint: String, onClose: () -> Unit, onName: (String) -> Unit) = Sheet(onClose) {
    var name by remember { mutableStateOf(now) }
    Text(title, Modifier.padding(bottom = 14.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
    Field(name, tr("views-history-set-label"), hint = hint, focus = true, onDone = { onName(name) }) { name = it }
    Btn(tr("mobile-save"), Modifier.fillMaxWidth().padding(top = 16.dp)) { onName(name) }
}

@Composable
private fun VersionSheet(phone: Phone, v: Version, onClose: () -> Unit, onDone: () -> Unit) {
    val nb = phone.notebook ?: return
    var naming by remember { mutableStateOf(false) }
    var sure by remember { mutableStateOf(false) }
    fun act(f: () -> Unit) { onClose(); phone.call(f = { f() }, then = { onDone() }) }
    if (naming) return Naming(tr("views-history-set-label"), v.label.orEmpty(), tr("views-history-form-rename-hint"), onClose) { act { nb.nameVersion(v.id, it) } }
    Sheet(onClose) {
        Text(listOfNotNull("${day(dated(v.atMs).toLocalDate())}, ${hour(v.atMs)}", v.label).joinToString(" · "), Modifier.padding(start = 14.dp, bottom = 8.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
        Column(Modifier.animateContentSize()) {
            if (sure) {
                Text(tr("views-history-delete-confirm"), Modifier.padding(14.dp, 8.dp), colors.text, style = MaterialTheme.typography.bodyMedium)
                Row(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(10.dp)) {
                    Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false) { sure = false }
                    Btn(tr("mobile-delete"), Modifier.weight(1f)) { act { nb.deleteVersion(v.id) } }
                }
            } else {
                Item(tr("views-history-set-label"), onClick = { naming = true }, lead = { Lead("pencil") })
                Item(tr(if (v.pinned) "views-history-unpin" else "views-history-pin"), onClick = { act { nb.pinVersion(v.id, !v.pinned) } }, lead = { Lead("pin") })
                Item(tr("views-history-delete-version"), onClick = { sure = true }, danger = true, lead = { Lead("trash-2") })
            }
        }
    }
}

/** A version of the page over the page: as it was, or what is not the same. */
@Composable
fun PastScreen(phone: Phone, page: PageState) {
    val at = page.past
    var last by remember { mutableStateOf(at) }
    if (at != null) last = at
    BackHandler(at != null) { page.past = null }
    AnimatedVisibility(at != null, enter = slideInVertically(tween(280, easing = Ease)) { it / 6 } + fadeIn(tween(200)), exit = slideOutVertically(tween(220, easing = Ease)) { it / 6 } + fadeOut(tween(160))) {
        last?.let { Past(phone, page, it) }
    }
}

@Composable
private fun Past(phone: Phone, page: PageState, id: Long) {
    val nb = phone.notebook ?: return
    var to by remember(id) { mutableStateOf(Against.NOTHING) }
    val look by produceState<Pair<Against, VersionLook>?>(null, id, to) {
        val t = to
        try { value = t to withContext(phone.calls) { nb.version(id, t) } } catch (e: Problem) { phone.notice = e.said; page.past = null }
    }
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    var on by remember(id, to) { mutableStateOf<Int?>(null) }
    LaunchedEffect(id) { list.scrollToItem(0) }
    // Nothing of what is behind is touched.
    Column(Modifier.fillMaxSize().background(colors.content).pointerInput(Unit) {}.statusBarsPadding().navigationBarsPadding()) {
        val s = look?.second
        val marked = remember(s) { s?.rows.orEmpty().withIndex().filter { it.value.mark != VersionMark.SAME }.map { it.index } }
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("x", tr("views-history-back-current")) { page.past = null }
            Column(Modifier.weight(1f).padding(start = 4.dp)) {
                s?.let { Text("${day(dated(it.atMs).toLocalDate())}, ${hour(it.atMs)}", color = colors.strong, maxLines = 1, style = MaterialTheme.typography.titleSmall) }
            }
            if (page.writable) TextBtn(tr("mobile-history-restore")) { val v = id; page.past = null; page.panel = false; page.set { restoreVersion(v) } }
        }
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 14.dp, vertical = 6.dp), Arrangement.spacedBy(8.dp)) {
            Chip(tr("views-history-tab-version"), on = to == Against.NOTHING) { to = Against.NOTHING }
            Chip(tr("mobile-history-to-now"), on = to == Against.NOW) { to = Against.NOW }
            if (s?.hasBefore == true) Chip(tr("mobile-history-to-before"), on = to == Against.BEFORE) { to = Against.BEFORE }
        }
        AnimatedVisibility(to != Against.NOTHING) {
            Row(Modifier.fillMaxWidth().heightIn(min = 44.dp).padding(start = 20.dp, end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(s?.summary.orEmpty(), Modifier.weight(1f), colors.muted, style = MaterialTheme.typography.bodySmall)
                fun step(by: Int) { val i = (on?.let { marked.indexOf(it) + by } ?: if (by > 0) 0 else marked.size - 1).mod(marked.size); on = marked[i]; scope.launch { list.animateScrollToItem(marked[i] + 1) } }
                if (marked.isNotEmpty()) {
                    IconBtn("chevron-up", tr("views-history-prev-change"), size = 40.dp) { step(-1) }
                    IconBtn("chevron-down", tr("views-history-next-change"), size = 40.dp) { step(1) }
                }
            }
        }
        HorizontalDivider(color = colors.line)
        if (s != null) LazyColumn(Modifier.weight(1f), list, PaddingValues(bottom = 40.dp)) {
            item("title") {
                Column(Modifier.padding(20.dp, 18.dp, 20.dp, 8.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        if (s.icon != null) { PageIcon(s.icon, 26.dp); Spacer(Modifier.width(8.dp)) }
                        Text(s.title.ifBlank { tr("mobile-untitled") }, color = colors.strong, fontFamily = serif, fontWeight = FontWeight.Bold, fontSize = 29.sp, lineHeight = 35.sp)
                    }
                    s.otherTitle?.let { Text(it, Modifier.padding(top = 4.dp), colors.warning, style = MaterialTheme.typography.bodySmall) }
                }
            }
            itemsIndexed(s.rows, { _, r -> "${look?.first} ${r.row.id}" }) { i, r ->
                val ink = when (r.mark) { VersionMark.ADDED -> well(); VersionMark.REMOVED -> colors.danger; VersionMark.CHANGED -> colors.warning; VersionMark.MOVED -> colors.info; VersionMark.SAME -> Color.Transparent }
                val edge by animateColorAsState(if (on == i) colors.accent else Color.Transparent, label = "change")
                val word = when (r.mark) { VersionMark.ADDED -> "views-history-mark-added"; VersionMark.REMOVED -> "views-history-mark-removed"; VersionMark.CHANGED -> "views-history-mark-changed"; VersionMark.MOVED -> "views-history-mark-moved"; VersionMark.SAME -> null }
                Column(
                    Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = if (word == null) 0.dp else 2.dp).then(if (word == null) Modifier else Modifier.clip(RoundedCornerShape(8.dp)).background(ink.copy(alpha = .1f)).border(1.dp, edge, RoundedCornerShape(8.dp)).drawBehind { drawRect(ink, size = Size(3.dp.toPx(), size.height)) })
                        .padding(start = 8.dp, end = 8.dp, top = if (word == null) 0.dp else 6.dp, bottom = if (word == null) 0.dp else 4.dp),
                ) {
                    word?.let { Text(tr(it), color = ink, style = MaterialTheme.typography.labelSmall) }
                    Box(Modifier.alpha(if (r.mark == VersionMark.REMOVED) .6f else 1f)) { Block(phone, page, remember(r) { Line(r.row) }, true) }
                    r.before?.let { Text(trOf("views-history-before", "what" to it), Modifier.padding(bottom = 4.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
                }
            }
        }
    }
}

// -- what joins it to the others

@Composable
fun Links(phone: Phone, page: PageState, all: Boolean) {
    val nb = phone.notebook
    var read by remember { mutableIntStateOf(0) }
    val l by produceState<Ties?>(null, page.id, page.edited, read) { value = withContext(phone.calls) { runCatching { nb?.ties(page.id) }.getOrNull() } ?: value }
    val t = l ?: return
    fun to(k: Tie, there: Boolean) { val p = k.page ?: return; page.panel = false; if (there) phone.seek = k.block; phone.go(Place.Page(p)) }
    Label(trOf("mobile-links-count", "n" to t.here.size))
    if (t.here.isEmpty()) Nothing(tr("mobile-links-none"))
    Few(t.here) { TieRow(it, if (it.times > 1u) trOf("views-links-n-links", "count" to it.times) else it.said) { to(it, true) } }
    if (!all) return
    if (t.out.isNotEmpty()) { Label(tr("views-links-h-outgoing")); Few(t.out) { TieRow(it, null) { to(it, false) } } }
    if (t.untied.isNotEmpty()) {
        Label(tr("views-links-h-unlinked"))
        val gone = tr("views-links-nothing")
        Few(t.untied) { k ->
            val made = trOf("views-links-created", "title" to k.title)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { TieRow(k, k.said) { to(k, true) } }
                if (k.can) TextBtn(tr("views-links-link")) { phone.call(f = { nb?.tie(k.block, page.id) }, then = { read++; phone.notice = if (it == true) made else gone }) }
            }
        }
    }
    if (t.broken.isNotEmpty()) {
        Label(tr("views-links-h-broken"))
        Few(t.broken) { k -> TieRow(k, k.said, true) { page.panel = false; phone.seek = k.block } }
    }
}

@Composable
private fun Few(list: List<Tie>, row: @Composable (Tie) -> Unit) {
    var whole by remember { mutableStateOf(false) }
    Column(Modifier.animateContentSize()) {
        for (k in if (whole) list else list.take(FEW)) row(k)
        if (!whole && list.size > FEW) TextBtn(trOf("views-links-more", "count" to list.size - FEW)) { whole = true }
    }
}

@Composable
private fun TieRow(k: Tie, said: String?, broken: Boolean = false, onClick: () -> Unit) = Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button, onClick = onClick).heightIn(min = 44.dp).padding(vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
    if (broken) Glyph("triangle-alert", null, Modifier.padding(horizontal = 4.dp), size = 16.dp, tint = colors.warning) else PageIcon(k.icon, 18.dp)
    Column(Modifier.padding(start = 8.dp)) {
        Text(k.title.ifBlank { tr("mobile-untitled") }, color = colors.text, maxLines = if (broken) 2 else 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
        if (!said.isNullOrBlank()) Text(said, color = colors.faint, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
    }
}
