package app.folio.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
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
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.Text
import androidx.compose.material3.TimeInput
import androidx.compose.material3.rememberDrawerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.Found
import app.folio.core.PageRow
import app.folio.core.SyncLook
import app.folio.core.Task
import app.folio.core.tr
import java.time.LocalDate
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import kotlin.math.PI
import kotlin.math.sin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun HomeScreen(phone: Phone) {
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val pager = rememberPagerState { 2 }
    val scope = rememberCoroutineScope()
    var adding by rememberSaveable { mutableStateOf(false) }
    var task by rememberSaveable { mutableStateOf(false) }
    BackHandler(drawer.isOpen) { scope.launch { drawer.close() } }
    ModalNavigationDrawer(
        { ModalDrawerSheet(Modifier.widthIn(max = 340.dp), drawerContainerColor = colors.chrome, drawerContentColor = colors.text) { Tree(phone) { scope.launch { drawer.close() } } } },
        drawerState = drawer, scrimColor = Color.Black.copy(alpha = .5f),
        // From the edge only: across the screen one goes to the other section.
        gesturesEnabled = drawer.isOpen || pager.currentPage == 0,
    ) {
        Column(Modifier.fillMaxSize().statusBarsPadding()) {
            Head(phone)
            Row(Modifier.padding(horizontal = 18.dp), Arrangement.spacedBy(20.dp)) {
                listOf(tr("mobile-home"), tr("mobile-tasks")).forEachIndexed { i, t ->
                    val on = pager.currentPage == i
                    val c by animateColorAsState(if (on) colors.strong else colors.faint, label = "section")
                    Text(t, Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Tab) { scope.launch { pager.animateScrollToPage(i) } }.padding(vertical = 6.dp), c, style = MaterialTheme.typography.titleLarge)
                }
            }
            HorizontalPager(pager, Modifier.weight(1f)) { if (it == 0) Home(phone) else Tasks(phone) }
            Bar({ scope.launch { drawer.open() } }, { phone.go(Place.Search) }) { adding = true }
        }
    }
    if (adding) Sheet({ adding = false }) {
        Item(tr("mobile-new-page"), onClick = { adding = false; phone.newPage(null) }, lead = { Lead("file-text") })
        Item(tr("mobile-new-task"), onClick = { adding = false; task = true }, lead = { Lead("circle-check") })
    }
    if (task) NewTask(phone) { task = false }
}

@Composable
private fun Head(phone: Phone) {
    Row(Modifier.fillMaxWidth().height(54.dp).padding(start = 18.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f).clip(RoundedCornerShape(10.dp)).clickable { phone.go(Place.Notebooks) }.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph("leaf", null, size = 19.dp, tint = colors.accent)
            Spacer(Modifier.width(8.dp))
            val name = remember(phone.notebook) { phone.notebook?.name().orEmpty() }
            Text(name, Modifier.weight(1f, false), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
            Spacer(Modifier.width(4.dp))
            Glyph("chevron-down", null, size = 15.dp, tint = colors.faint)
        }
        SyncIcon(phone)
        IconBtn("settings", tr("mobile-settings")) { phone.go(Place.Settings) }
    }
}

@Composable
private fun SyncIcon(phone: Phone) {
    val s = phone.sync
    if (phone.email == null) return
    val turn = if (s.look == SyncLook.WORKING && !still()) rememberInfiniteTransition(label = "sync").animateFloat(0f, 360f, infiniteRepeatable(tween(1100, easing = LinearEasing), RepeatMode.Restart), label = "turn").value else 0f
    val icon = when (s.look) {
        SyncLook.LOCAL -> "smartphone"
        SyncLook.WORKING -> "refresh-cw"
        SyncLook.DONE -> "cloud-check"
        SyncLook.OFFLINE -> "cloud-off"
        SyncLook.FAILED -> "circle-alert"
    }
    Box(Modifier.size(44.dp).clip(RoundedCornerShape(22.dp)).clickable { phone.notice = s.text }, Alignment.Center) {
        Glyph(icon, s.text, Modifier.rotate(turn), 19.dp, if (s.look == SyncLook.FAILED) colors.danger else colors.faint)
    }
}

@Composable
private fun Bar(onTree: () -> Unit, onSearch: () -> Unit, onNew: () -> Unit) {
    Row(Modifier.fillMaxWidth().background(colors.chrome).navigationBarsPadding().height(68.dp), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
        IconBtn("panel-left", tr("mobile-pages"), size = 52.dp, onClick = onTree)
        Box(Modifier.size(56.dp, 48.dp).clip(RoundedCornerShape(16.dp)).background(colors.accent).clickable(role = Role.Button, onClick = onNew), Alignment.Center) { Glyph("plus", tr("mobile-new"), size = 24.dp, tint = colors.onAccent) }
        IconBtn("search", tr("mobile-search"), size = 52.dp, onClick = onSearch)
    }
}

@Composable
private fun Home(phone: Phone) {
    val today = LocalDate.now().toString()
    val now = phone.open.filter { it.due != null && it.due!!.take(10) <= today }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 18.dp).padding(bottom = 24.dp)) {
        Hero()
        Heading(tr("mobile-today"))
        Card { if (now.isEmpty()) Nothing(tr("mobile-today-none")) else now.take(8).forEachIndexed { i, t -> if (i > 0) Divide(); TaskItem(phone, t) } }
        Heading(tr("mobile-recent"))
        if (phone.recent.isEmpty()) Card { Nothing(tr("mobile-recent-none")) }
        else Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(10.dp)) {
            for (r in phone.recent) {
                val shape = RoundedCornerShape(18.dp)
                Column(Modifier.size(140.dp, 116.dp).clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable { phone.go(Place.Page(r.page)) }.padding(12.dp)) {
                    PageIcon(r.icon, 22.dp)
                    Spacer(Modifier.weight(1f))
                    Text(r.title.ifBlank { tr("mobile-untitled") }, color = colors.text, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
                }
            }
        }
    }
}

@Composable
private fun Nothing(text: String) = Text(text, Modifier.padding(16.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)

/** The landscape of the desktop's Home, simpler: the light is that of the hour. */
@Composable
private fun Hero() {
    val hour = LocalTime.now().hour
    val (top, low, hill) = when (hour) {
        in 6..8 -> Triple(Color(0xFF6B86A8), Color(0xFFF0BE92), Color(0xFF5E6F52))
        in 9..17 -> Triple(Color(0xFF6D9CC4), Color(0xFFD5E3DC), Color(0xFF6F8A55))
        in 18..20 -> Triple(Color(0xFF5A5680), Color(0xFFE59A72), Color(0xFF4B5540))
        else -> Triple(Color(0xFF151B2C), Color(0xFF38465E), Color(0xFF232C26))
    }
    val night = hour !in 6..20
    val drift = if (still()) .3f else rememberInfiniteTransition(label = "sky").animateFloat(0f, 1f, infiniteRepeatable(tween(40000, easing = LinearEasing), RepeatMode.Reverse), label = "drift").value
    Box(Modifier.fillMaxWidth().padding(top = 10.dp).height(150.dp).clip(RoundedCornerShape(20.dp))) {
        Canvas(Modifier.fillMaxSize()) {
            drawRect(Brush.verticalGradient(listOf(top, low)))
            val at = Offset(size.width * .78f, size.height * if (night) .26f else .3f)
            drawCircle(Color.White.copy(alpha = .12f), 34.dp.toPx(), at)
            drawCircle(if (night) Color(0xFFE9EAE0) else Color(0xFFFFF1CF), 17.dp.toPx(), at)
            for (i in 0..2) {
                val x = size.width * ((i * .42f + drift * .5f) % 1.25f - .12f)
                val y = size.height * (.2f + i * .11f)
                drawRoundRect(Color.White.copy(alpha = if (night) .07f else .24f), Offset(x, y), androidx.compose.ui.geometry.Size(72.dp.toPx(), 9.dp.toPx()), androidx.compose.ui.geometry.CornerRadius(5.dp.toPx()))
            }
            for (i in 0..2) {
                val p = Path().apply {
                    moveTo(0f, size.height)
                    var x = 0f
                    while (x <= size.width) {
                        lineTo(x, size.height * (.58f + i * .13f) + sin(x / size.width * 2 * PI * (1.1 + i * .35) + i * 1.9).toFloat() * size.height * .07f)
                        x += 6f
                    }
                    lineTo(size.width, size.height)
                    close()
                }
                drawPath(p, lerp(low, hill, .5f + i * .25f))
            }
            drawRect(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = .28f)), size.height * .45f))
        }
        Column(Modifier.align(Alignment.BottomStart).padding(16.dp, 14.dp)) {
            val lift = Shadow(Color.Black.copy(alpha = .4f), Offset(0f, 1f), 8f)
            Text(tr(if (hour in 6..12) "mobile-morning" else if (hour in 13..20) "mobile-afternoon" else "mobile-night"), color = Color.White, style = MaterialTheme.typography.headlineMedium.copy(fontFamily = serif, shadow = lift))
            Text(LocalDate.now().format(DateTimeFormatter.ofPattern("EEEE d MMMM")).replaceFirstChar(Char::uppercase), color = Color.White, style = MaterialTheme.typography.labelMedium.copy(shadow = lift))
        }
    }
}

@Composable
fun dayText(day: String): String {
    val d = runCatching { LocalDate.parse(day.take(10)) }.getOrNull() ?: return day
    val now = LocalDate.now()
    return when (d) {
        now -> tr("mobile-task-today")
        now.plusDays(1) -> tr("mobile-task-tomorrow")
        else -> d.format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM))
    }
}

@Composable
private fun TaskItem(phone: Phone, t: Task) {
    val fade by animateColorAsState(if (t.done) colors.faint else colors.text, label = "done")
    Row(Modifier.fillMaxWidth().clickable { phone.go(Place.Page(t.page)) }.padding(start = 6.dp, end = 14.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Tick(t.done, t.text) { phone.tick(t) }
        Column(Modifier.weight(1f).padding(start = 4.dp)) {
            Text(rich(t.text), color = fade, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium.copy(textDecoration = if (t.done) androidx.compose.ui.text.style.TextDecoration.LineThrough else null))
            Row {
                t.due?.let { Text(dayText(it) + (t.minute?.toInt()?.let { m -> " %d:%02d".format(m / 60, m % 60) } ?: "") + "  ·  ", color = if (!t.done && it.take(10) < LocalDate.now().toString()) colors.danger else colors.faint, style = MaterialTheme.typography.bodySmall) }
                Text(t.pageTitle.ifBlank { tr("mobile-untitled") }, color = colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
            }
        }
        when (t.priority) {
            "high", "urgent" -> Box(Modifier.size(8.dp).clip(RoundedCornerShape(4.dp)).background(colors.danger))
            "medium" -> Box(Modifier.size(8.dp).clip(RoundedCornerShape(4.dp)).background(colors.warning))
        }
    }
}

@Composable
private fun Tasks(phone: Phone) {
    var done by rememberSaveable { mutableStateOf(false) }
    val today = LocalDate.now().toString()
    val groups = if (done) listOf("" to phone.done) else listOf(
        tr("mobile-late") to phone.open.filter { it.due != null && it.due!!.take(10) < today },
        tr("mobile-today") to phone.open.filter { it.due?.take(10) == today },
        tr("mobile-later") to phone.open.filter { it.due != null && it.due!!.take(10) > today },
        tr("mobile-task-no-date") to phone.open.filter { it.due == null },
    )
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(18.dp, 10.dp, 18.dp, 24.dp)) {
        item { Choose(listOf(tr("mobile-open-tasks"), tr("mobile-done-tasks")), if (done) 1 else 0) { done = it == 1 } }
        if (groups.all { it.second.isEmpty() }) item { Box(Modifier.fillMaxWidth().padding(top = 60.dp), Alignment.Center) { Text(tr("mobile-tasks-none"), color = colors.faint) } }
        for ((name, list) in groups) {
            if (list.isEmpty()) continue
            item(name) { if (name.isEmpty()) Spacer(Modifier.height(14.dp)) else Heading(name) }
            items(list, { it.block }) { Box(Modifier.animateItem()) { TaskItem(phone, it) } }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun NewTask(phone: Phone, onClose: () -> Unit) {
    var text by remember { mutableStateOf("") }
    var day by remember { mutableStateOf(0) }
    var timed by remember { mutableStateOf(false) }
    val at = rememberTimePickerState(initialHour = (LocalTime.now().hour + 1) % 24, initialMinute = 0, is24Hour = true)
    fun add() {
        if (text.isBlank()) return
        phone.newTask(text, when (day) { 0 -> LocalDate.now(); 1 -> LocalDate.now().plusDays(1); else -> null }, if (timed && day != 2) LocalTime.of(at.hour, at.minute) else null)
        onClose()
    }
    Sheet(onClose) {
        Field(text, tr("mobile-new-task"), hint = tr("mobile-task-hint"), focus = true, onDone = ::add) { text = it }
        Spacer(Modifier.height(14.dp))
        Choose(listOf(tr("mobile-task-today"), tr("mobile-task-tomorrow"), tr("mobile-task-no-date")), day) { day = it }
        AnimatedVisibility(day != 2) {
            Column {
                Item(tr("mobile-task-at"), onClick = { timed = !timed }, lead = { Lead("bell") }) { Tick(timed, tr("mobile-task-time")) { timed = !timed } }
                AnimatedVisibility(timed) { TimeInput(at, Modifier.fillMaxWidth().padding(top = 8.dp)) }
            }
        }
        Spacer(Modifier.height(18.dp))
        Btn(tr("mobile-add"), Modifier.fillMaxWidth(), enabled = text.isNotBlank()) { add() }
    }
}

@Composable
private fun Tree(phone: Phone, onClose: () -> Unit) {
    var shut by rememberSaveable { mutableStateOf(emptyList<String>()) }
    // What hangs from a closed page is not shown.
    val hidden = HashSet<String>()
    val rows = phone.tree.filter { p ->
        val out = p.parent != null && (p.parent in hidden || p.parent in shut)
        if (out) hidden += p.id
        !out
    }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 8.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(tr("mobile-pages"), Modifier.weight(1f), colors.strong, style = MaterialTheme.typography.titleLarge)
            IconBtn("plus", tr("mobile-new-page")) { onClose(); phone.newPage(null) }
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(10.dp, 6.dp, 10.dp, 20.dp)) {
            items(rows, { it.id }) { p -> TreeRow(p, p.id in shut, Modifier.animateItem(), { shut = if (p.id in shut) shut - p.id else shut + p.id }) { onClose(); phone.go(Place.Page(p.id)) } }
        }
    }
}

@Composable
private fun TreeRow(p: PageRow, shut: Boolean, modifier: Modifier, onFold: () -> Unit, onOpen: () -> Unit) {
    val turn by animateFloatAsState(if (shut) 0f else 90f, label = "fold")
    Row(modifier.fillMaxWidth().height(44.dp).clip(RoundedCornerShape(10.dp)).clickable(onClick = if (p.section) onFold else onOpen).padding(start = (p.depth.toInt().coerceAtMost(8) * 16).dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(34.dp, 44.dp).then(if (p.children) Modifier.clickable(onClickLabel = p.title, onClick = onFold) else Modifier), Alignment.Center) { if (p.children) Glyph("chevron-right", null, Modifier.rotate(turn), 15.dp, colors.faint) }
        if (!p.section) PageIcon(p.icon, 19.dp)
        Spacer(Modifier.width(6.dp))
        Text(p.title.ifBlank { tr("mobile-untitled") }, color = if (p.section) colors.faint else colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = if (p.section) MaterialTheme.typography.labelSmall else MaterialTheme.typography.bodyMedium)
    }
}

@Composable
fun Search(phone: Phone) {
    var text by rememberSaveable { mutableStateOf("") }
    var found by remember { mutableStateOf<List<Found>?>(null) }
    LaunchedEffect(text) {
        if (text.isBlank()) { found = null; return@LaunchedEffect }
        delay(160)
        val asked = text.trim()
        phone.notebook?.let { n -> phone.call(f = { n.search(asked) }, then = { if (asked == text.trim()) found = it }) }
    }
    Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
        Row(Modifier.padding(start = 6.dp, end = 18.dp, top = 6.dp), verticalAlignment = Alignment.Bottom) {
            IconBtn("chevron-left", tr("mobile-back"), Modifier.padding(bottom = 3.dp), onClick = phone::goBack)
            Field(text, tr("mobile-search"), hint = tr("mobile-search-hint"), focus = true) { text = it }
        }
        val list = found
        AnimatedVisibility(list != null && list.isEmpty()) { Text(tr("mobile-search-none"), Modifier.fillMaxWidth().padding(28.dp), colors.faint) }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 10.dp, bottom = 40.dp)) {
            items(list.orEmpty()) { f -> Item(f.title.ifBlank { tr("mobile-untitled") }, f.around.ifBlank { null }, { phone.go(Place.Page(f.page)) }, lead = { PageIcon(f.icon); Spacer(Modifier.width(10.dp)) }) }
        }
    }
}
