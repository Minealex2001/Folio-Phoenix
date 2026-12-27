package app.folio.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.HomeSeen
import app.folio.core.SyncLook
import app.folio.core.daySentence
import app.folio.core.homePieces
import app.folio.core.tr
import java.io.File
import java.time.LocalDate
import java.time.LocalDateTime
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The sections, one beside the other. */
val SECTIONS = listOf("house" to "mobile-home", "square-check" to "mobile-tasks", "calendar" to "mobile-calendar", "mic" to "mobile-meetings")

@Composable
fun HomeScreen(phone: Phone) {
    val pager = rememberPagerState(phone.section) { SECTIONS.size }
    // Those in between are not where it was going.
    LaunchedEffect(pager.settledPage) { phone.section = pager.settledPage }
    LaunchedEffect(phone.section) { if (pager.targetPage != phone.section) pager.animateScrollToPage(phone.section) }
    val narrow = LocalShape.current == Shape.Phone
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        // Where there is a side bar, the sections are in it.
        if (narrow) { Head(phone); Sections(pager) }
        HorizontalPager(pager, Modifier.weight(1f), userScrollEnabled = narrow) {
            when (it) {
                0 -> Home(phone)
                1 -> Box(Modifier.fillMaxHeight().middle(900.dp)) { Tasks(phone) }
                2 -> Box(Modifier.fillMaxHeight().middle(980.dp)) { Calendar(phone) }
                else -> Box(Modifier.fillMaxHeight().middle(820.dp)) { Meetings(phone) }
            }
        }
    }
}

@Composable
private fun Head(phone: Phone) {
    Row(Modifier.fillMaxWidth().height(56.dp).padding(start = 16.dp, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        NotebookName(phone, Modifier.weight(1f))
        Faces(phone)
        Me(phone)
    }
}

@Composable
fun NotebookName(phone: Phone, modifier: Modifier = Modifier) {
    Row(modifier.clip(RoundedCornerShape(10.dp)).clickable { phone.treeOpen = false; phone.go(Place.Notebooks) }.padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(28.dp).clip(RoundedCornerShape(8.dp)).background(colors.accentSoft), Alignment.Center) { Glyph("leaf", null, size = 16.dp, tint = colors.accent) }
        Spacer(Modifier.width(10.dp))
        val name = remember(phone.notebook) { phone.notebook?.name().orEmpty() }
        Text(name, Modifier.weight(1f, false), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
        Spacer(Modifier.width(6.dp))
        Glyph("chevron-down", null, size = 16.dp, tint = colors.faint)
    }
}

/** Whoever has the account, and how its synchronisation goes. */
@Composable
fun Me(phone: Phone) {
    val s = phone.sync
    val who = phone.email
    val say = tr("mobile-settings")
    Box(Modifier.size(44.dp).clip(CircleShape).clickable(role = Role.Button) { phone.go(Place.Settings) }.semantics { contentDescription = say; stateDescription = s.text }, Alignment.Center) {
        Box(Modifier.size(32.dp).clip(CircleShape).background(if (who == null) Brush.linearGradient(listOf(colors.chip, colors.chip)) else Brush.linearGradient(listOf(Color(0xFF7FA36A), Color(0xFF3F6C86)))), Alignment.Center) {
            if (who == null) Glyph("settings", null, size = 18.dp, tint = colors.second)
            else Text(who.take(1).uppercase(), color = Color.White, style = MaterialTheme.typography.titleSmall)
        }
        if (who != null && s.look != SyncLook.DONE && s.look != SyncLook.LOCAL) {
            val turn = if (s.look == SyncLook.WORKING && !still()) rememberInfiniteTransition(label = "sync").animateFloat(0f, 360f, infiniteRepeatable(tween(1100, easing = LinearEasing), RepeatMode.Restart), label = "turn").value else 0f
            Box(Modifier.align(Alignment.BottomEnd).size(18.dp).clip(CircleShape).background(colors.content), Alignment.Center) {
                Glyph(when (s.look) { SyncLook.WORKING -> "refresh-cw"; SyncLook.OFFLINE -> "cloud-off"; else -> "circle-alert" }, s.text, Modifier.rotate(turn), 13.dp, if (s.look == SyncLook.FAILED) colors.danger else colors.second)
            }
        }
    }
}

@Composable
private fun Sections(pager: PagerState) {
    val scope = rememberCoroutineScope()
    val line = colors.accent
    Column {
        Row(Modifier.fillMaxWidth().drawBehind {
            // The line follows the finger from one section to the other.
            val w = size.width / SECTIONS.size
            val at = w * (pager.currentPage + pager.currentPageOffsetFraction + .5f)
            val half = 22.dp.toPx()
            drawRoundRect(line, Offset(at - half, size.height - 3.dp.toPx()), Size(half * 2, 3.dp.toPx()), CornerRadius(1.5.dp.toPx()))
        }) {
            SECTIONS.forEachIndexed { i, (icon, name) ->
                val on = pager.currentPage == i
                val c by animateColorAsState(if (on) colors.accent else colors.faint, label = "icon")
                val t by animateColorAsState(if (on) colors.strong else colors.faint, label = "name")
                Column(Modifier.weight(1f).clip(RoundedCornerShape(12.dp)).clickable(role = Role.Tab) { scope.launch { pager.animateScrollToPage(i) } }.padding(top = 9.dp, bottom = 11.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Glyph(icon, null, size = 20.dp, tint = c)
                    Spacer(Modifier.height(5.dp))
                    Text(tr(name), color = t, style = MaterialTheme.typography.labelSmall)
                }
            }
        }
        HorizontalDivider(color = colors.line)
    }
}

@Composable
private fun Home(phone: Phone) {
    val likes = phone.likes
    val names = remember(likes.language) { homePieces().associate { it.key to it.name } }
    val nb = phone.notebook
    // Read again when something was written.
    val seen by produceState<HomeSeen?>(null, nb, phone.recent, phone.open, likes.partsSaid) {
        if (nb != null) value = withContext(phone.calls) { runCatching { nb.home(likes.parts, LocalDate.now().toString()) }.getOrNull() } ?: value
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
    val hollow = remember { mutableStateMapOf<String, Boolean>() }
    // Two columns, where each one is as wide as a phone.
    val two = maxWidth >= 700.dp
    Column(Modifier.fillMaxHeight().verticalScroll(rememberScrollState()).middle(1012.dp).padding(horizontal = 16.dp).padding(bottom = if (two) 90.dp else 24.dp)) {
        Hero(phone, true)
        NewFolio(phone.renew)
        Invitations(phone, false)
        if (!two) for (p in likes.parts) key(p) { names[p]?.let { HomePart(phone, p, it, seen) } }
        else {
            // What is a row of things takes the whole width, and parts what is above it from what is below.
            var some = mutableListOf<String>()
            val rows = mutableListOf<List<String>>()
            for (p in likes.parts) if (p in ACROSS) { if (some.isNotEmpty()) rows += some; rows += listOf(p); some = mutableListOf() } else some += p
            if (some.isNotEmpty()) rows += some
            for (r in rows) key(r) {
                if (r.size == 1) names[r[0]]?.let { HomePart(phone, r[0], it, seen) }
                else {
                    // A part with nothing to say takes no room: it does not leave a hole beside the others.
                    val full = r.filter { it !in hollow }
                    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(22.dp)) {
                        for (c in 0..if (full.size > 1) 1 else 0) Column(Modifier.weight(1f)) {
                            for (p in r) if ((full.indexOf(p).coerceAtLeast(0)) % 2 == c) key(p) { Column(Modifier.onSizeChanged { if (it.height == 0) hollow[p] = true else hollow.remove(p) }) { names[p]?.let { HomePart(phone, p, it, seen) } } }
                        }
                    }
                }
            }
        }
        TextBtn(tr("shell-home-arrange"), Modifier.align(Alignment.CenterHorizontally).padding(top = 18.dp)) { phone.go(Place.Arrange) }
    }
    }
}

/** The parts of Home that go from side to side. */
private val ACROSS = setOf("writing")

/** The words of the day over the landscape, or over a picture of the person's. */
@Composable
fun Hero(phone: Phone, live: Boolean) {
    val likes = phone.likes
    val whole = Modifier.fillMaxSize()
    Box(Modifier.fillMaxWidth().padding(top = 12.dp).height(176.dp).clip(RoundedCornerShape(20.dp)).background(colors.sunken)) {
        val b by produceState<ImageBitmap?>(null, likes.picture) { value = likes.picture.ifEmpty { null }?.let { f -> withContext(Dispatchers.IO) { runCatching { decode(File(f).readBytes()) }.getOrNull() } } }
        val own = b.takeIf { likes.picture.isNotEmpty() }
        if (own != null) Framed(own, likes.framing, whole)
        else AnimatedContent(likes.scene, whole, transitionSpec = { fadeIn(tween(420)) togetherWith fadeOut(tween(420)) }, label = "scene") { Landscape(it, likes.tint, whole, likes.moving) }
        val now = LocalDateTime.now()
        val (hour, day) = now.hour to now.toLocalDate()
        Column(Modifier.fillMaxWidth(.66f).padding(start = 18.dp, top = 16.dp), Arrangement.spacedBy(3.dp)) {
            Text(longDay(day), color = colors.text, style = MaterialTheme.typography.labelMedium)
            Text(tr(if (hour in 5..11) "mobile-morning" else if (hour in 12..19) "mobile-afternoon" else "mobile-night"), color = colors.strong, style = MaterialTheme.typography.headlineMedium.copy(fontFamily = serif, fontWeight = FontWeight.SemiBold))
            val said = "$day"
            val words = remember(phone.open, phone.done, phone.events, said, likes.language) {
                val todo = phone.open.count { t -> t.due.let { it != null && it.take(10) <= said } }
                val done = phone.done.count { t -> t.due?.take(10) == said && phone.open.none { it.block == t.block } }
                val (left, past) = phone.events.filter { said in it.day..it.lastDay }.partition { it.allDay || it.lastDay > said || it.endMinute.toInt() > hour * 60 + now.minute }
                daySentence(todo.toUInt(), left.size.toUInt(), done.toUInt(), past.size.toUInt())
            }
            val mark = SpanStyle(colors.strong, fontWeight = FontWeight.SemiBold)
            Text(buildAnnotatedString {
                words.forEachIndexed { i, w ->
                    if (i > 0) append(" ")
                    if (!w.tasks && !w.events || !live) append(w.text)
                    else withLink(LinkAnnotation.Clickable(if (w.tasks) "tasks" else "events", TextLinkStyles(mark)) { if (w.tasks) phone.section = 1 else { phone.see(LocalDate.now()); phone.section = 2 } }) { append(w.text) }
                }
            }, color = colors.text, style = MaterialTheme.typography.bodyMedium)
        }
    }
}
