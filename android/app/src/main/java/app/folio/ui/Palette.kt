package app.folio.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.CalEvent
import app.folio.core.Found
import app.folio.core.tr
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private class Command(val icon: String, val name: String, val does: () -> Unit)

/** The same over the whole window: nothing pulls it, it is asked for. */
@Composable
fun WidePalette(phone: Phone) {
    val scope = rememberCoroutineScope()
    val still = still()
    val pull = remember { Pull(scope, 1f, { false }) {} }
    LaunchedEffect(phone.palette) { if (still) pull.at.snapTo(if (phone.palette) 1f else 0f) else pull.to(if (phone.palette) 1f else 0f) }
    BackHandler(phone.palette) { phone.palette = false }
    Palette(phone, pull)
}

/** What is looked for or asked for, coming down from above. */
@Composable
fun Palette(phone: Phone, pull: Pull) {
    val p = pull.at.value
    if (p <= 0.001f && !phone.palette) return
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    var text by remember { mutableStateOf("") }
    var only by remember { mutableIntStateOf(0) }
    var found by remember { mutableStateOf<List<Found>>(emptyList()) }
    var events by remember { mutableStateOf<List<CalEvent>>(emptyList()) }
    val ask = text.trim()
    val field = remember { FocusRequester() }
    LaunchedEffect(phone.palette) { if (phone.palette) runCatching { field.requestFocus() } else { focus.clearFocus(); phone.elsewhere = false } }
    LaunchedEffect(ask) {
        if (ask.isEmpty()) { found = emptyList(); events = emptyList(); return@LaunchedEffect }
        delay(140)
        phone.notebook?.let { n -> phone.call(f = { n.search(ask) }, then = { if (ask == text.trim()) found = it }); phone.call({}, { n.findEvents(ask) }) { if (ask == text.trim()) events = it } }
    }
    val dark = colors.content.red < .5f
    val narrow = LocalShape.current == Shape.Phone
    val commands = listOfNotNull(
        Command("file-plus", tr("mobile-cmd-page")) { phone.palette = false; phone.newPage(null) },
        Command("circle-check", tr("mobile-cmd-task")) { phone.palette = false; phone.catching = true },
        Command("layout-grid", tr("tpl-from")) { phone.palette = false; phone.stencils = true },
        Command("mic", tr("mobile-record")) { phone.palette = false; phone.newMeeting() },
        Command("quill", tr("mobile-quill-ask")) { phone.palette = false; phone.quill.show() },
        Command("square-stack", tr("mobile-tabs")) { phone.go(Place.Tabs); phone.palette = false }.takeIf { narrow },
        Command(if (dark) "sun" else "moon", tr(if (dark) "mobile-cmd-light" else "mobile-cmd-dark")) { phone.likes.theme(if (dark) "light" else "dark") },
        Command("git-branch", tr("views-graph-title")) { phone.palette = false; phone.go(Place.Graph) },
        Command("trash-2", tr("mobile-trash")) { phone.go(Place.Trash) },
        Command("settings", tr("mobile-settings")) { phone.go(Place.Settings) },
    )
    Box(Modifier.fillMaxSize().graphicsLayer { alpha = (p * 1.4f).coerceAtMost(1f) }.background(Color.Black.copy(alpha = .55f)).pointerInput(Unit) { detectTapGestures { phone.palette = false } })
    Box(Modifier.fillMaxSize().imePadding()) {
        val shape = if (narrow) RoundedCornerShape(bottomStart = 28.dp, bottomEnd = 28.dp) else RoundedCornerShape(20.dp)
        Column(Modifier.then(if (narrow) Modifier else Modifier.middle(640.dp).padding(top = 56.dp)).fillMaxWidth().heightIn(max = 660.dp).padding(bottom = 10.dp).graphicsLayer { translationY = if (narrow) -size.height * (1 - p).coerceAtLeast(0f) else -24.dp.toPx() * (1 - p); alpha = if (narrow) 1f else p.coerceIn(0f, 1f) }.clip(shape).background(colors.raised).then(if (narrow) Modifier else Modifier.border(1.dp, colors.lineStrong, shape)).pointerInput(Unit) { detectTapGestures { } }.then(if (narrow) Modifier.statusBarsPadding() else Modifier.padding(top = 4.dp))) {
            Row(Modifier.padding(12.dp, 8.dp, 12.dp, 10.dp).fillMaxWidth().height(46.dp).clip(RoundedCornerShape(14.dp)).background(colors.content).border(1.dp, colors.accent, RoundedCornerShape(14.dp)).padding(horizontal = 13.dp), verticalAlignment = Alignment.CenterVertically) {
                Glyph("search", null, size = 18.dp, tint = colors.second)
                Spacer(Modifier.width(10.dp))
                val style = MaterialTheme.typography.bodyLarge.copy(color = colors.strong)
                val say = tr("mobile-search")
                BasicTextField(
                    text, { text = it }, Modifier.weight(1f).focusRequester(field).semantics { contentDescription = say }, textStyle = style, singleLine = true, cursorBrush = SolidColor(colors.accent),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go), keyboardActions = KeyboardActions(onGo = { found.firstOrNull()?.let { phone.go(Place.Page(it.page)) } }),
                ) { inner -> Box { if (text.isEmpty()) Text(tr("mobile-palette-hint"), style = style.copy(color = colors.faint), maxLines = 1); inner() } }
                if (text.isNotEmpty()) IconBtn("x", tr("mobile-clear"), size = 34.dp) { text = "" }
            }
            if (ask.isEmpty()) LazyColumn(Modifier.weight(1f, false), contentPadding = PaddingValues(12.dp, 0.dp)) {
                item { Said(tr("mobile-suggestions")) }
                items(commands.size) { Row0(commands[it].icon, AnnotatedString(commands[it].name)) { commands[it].does() } }
                if (phone.recent.isNotEmpty()) item { Said(tr("mobile-recent-pages")) }
                items(minOf(6, phone.recent.size)) { i -> phone.recent[i].let { r -> PageRow0(r.icon, AnnotatedString(r.title.ifBlank { tr("mobile-untitled") }), null, ago(r.atMs)) { phone.go(Place.Page(r.page)) } } }
            } else {
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp), Arrangement.spacedBy(6.dp)) {
                    listOf("mobile-tasks-all", "mobile-pages", "mobile-tasks", "mobile-found-text", "shell-home-legend-events", "mobile-commands").forEachIndexed { i, n -> Chip(tr(n), on = only == i) { only = i } }
                }
                val pages = found.filter { it.block == null }
                val tasks = (phone.open + phone.done).distinctBy { it.block }.filter { it.text.contains(ask, true) }.take(12)
                val inside = found.filter { f -> f.block != null && tasks.none { it.block == f.block } }
                val does = commands.filter { it.name.contains(ask, true) }
                LazyColumn(Modifier.weight(1f, false), contentPadding = PaddingValues(12.dp, 0.dp)) {
                    fun shown(i: Int) = only == 0 || only == i
                    if (shown(1) && pages.isNotEmpty()) {
                        item { Said(tr("mobile-pages")) }
                        items(pages.size) { i -> pages[i].let { f -> PageRow0(f.icon, marked(f.title.ifBlank { tr("mobile-untitled") }, ask), null, null) { phone.go(Place.Page(f.page)) } } }
                    }
                    if (shown(2) && tasks.isNotEmpty()) {
                        item { Said(tr("mobile-tasks")) }
                        items(tasks.size) { i -> tasks[i].let { t -> Row0("square-check", marked(t.text, ask), t.due?.let { dayText(it) + (t.minute?.let { m -> " " + timeText(m) } ?: "") }) { phone.go(Place.Page(t.page)) } } }
                    }
                    if (shown(3) && inside.isNotEmpty()) {
                        item { Said(tr("mobile-found-text")) }
                        items(inside.size) { i -> inside[i].let { f -> PageRow0(f.icon, AnnotatedString(f.title.ifBlank { tr("mobile-untitled") }), marked(f.around, ask), null) { phone.go(Place.Page(f.page)) } } }
                    }
                    if (shown(4) && events.isNotEmpty()) {
                        item { Said(tr("shell-home-legend-events")) }
                        items(minOf(events.size, if (only == 4) 30 else 6)) { i -> events[i].let { e -> Row0("calendar", marked(e.title.ifBlank { tr("cal-alarms-event-untitled") }, ask), dayText(e.day) + if (e.allDay) "" else " " + timeText(e.minute)) { phone.palette = false; phone.home(); phone.section = 2; phone.see(java.time.LocalDate.parse(e.day)) } } }
                    }
                    if (shown(5) && does.isNotEmpty()) {
                        item { Said(tr("mobile-commands")) }
                        items(does.size) { Row0(does[it].icon, marked(does[it].name, ask)) { does[it].does() } }
                    }
                    if (only == 0 && phone.notebook != null) item { Row0("quill", AnnotatedString(trOf("mobile-quill-ask-about", "what" to ask))) { phone.palette = false; phone.quill.show(ask, true) } }
                    if (pages.isEmpty() && tasks.isEmpty() && inside.isEmpty() && events.isEmpty() && does.isEmpty()) item { Text(tr("mobile-search-none"), Modifier.padding(6.dp, 18.dp), colors.faint) }
                }
            }
            // Pushed up, it goes.
            if (narrow) Box(Modifier.fillMaxWidth().height(28.dp).pointerInput(Unit) {
                var y = 0f
                detectVerticalDragGestures({ y = 0f }, { if (y < -40.dp.toPx()) phone.palette = false else scope.launch { pull.to(1f) } }) { c, by -> c.consume(); y += by; scope.launch { pull.at.snapTo((1f + y / size.width).coerceIn(0f, 1f)) } }
            }, Alignment.Center) { Box(Modifier.size(38.dp, 4.dp).clip(RoundedCornerShape(2.dp)).background(colors.lineStrong)) }
        }
    }
}

@Composable
private fun Said(text: String) = Text(text, Modifier.padding(start = 4.dp, top = 12.dp, bottom = 6.dp), colors.muted, style = MaterialTheme.typography.labelSmall)

@Composable
private fun Row0(icon: String, text: AnnotatedString, end: String? = null, onClick: () -> Unit) = Line0({ Box(Modifier.width(26.dp), Alignment.Center) { Glyph(icon, null, size = 18.dp, tint = colors.muted) } }, text, null, end, onClick)

@Composable
private fun PageRow0(icon: String?, text: AnnotatedString, sub: AnnotatedString?, end: String?, onClick: () -> Unit) = Line0({ PageIcon(icon) }, text, sub, end, onClick)

@Composable
private fun Line0(lead: @Composable () -> Unit, text: AnnotatedString, sub: AnnotatedString?, end: String?, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable(onClick = onClick).heightIn(min = 45.dp).padding(horizontal = 4.dp, vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
        lead()
        Column(Modifier.weight(1f).padding(horizontal = 9.dp)) {
            Text(text, color = colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
            if (sub != null && sub.isNotEmpty()) Text(sub, color = colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
        }
        end?.let { Text(it, color = colors.faint, maxLines = 1, style = MaterialTheme.typography.bodySmall) }
    }
}

/** [text] with what was looked for marked in it. */
@Composable
private fun marked(text: String, ask: String): AnnotatedString {
    val back = colors.accent.copy(alpha = .3f)
    return buildAnnotatedString {
        var i = 0
        while (true) {
            val at = text.indexOf(ask, i, true)
            if (at < 0 || ask.isEmpty()) break
            append(text.substring(i, at))
            withStyle(SpanStyle(background = back)) { append(text.substring(at, at + ask.length)) }
            i = at + ask.length
        }
        append(text.substring(i))
    }
}
