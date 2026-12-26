package app.folio.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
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
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.SyncLook
import app.folio.core.tr
import kotlinx.coroutines.launch
import java.time.LocalDate
import java.time.LocalTime
import kotlin.math.PI
import kotlin.math.sin

/** The sections, one beside the other. */
private val SECTIONS = listOf("house" to "mobile-home", "square-check" to "mobile-tasks", "calendar" to "mobile-calendar", "mic" to "mobile-meetings")

@Composable
fun HomeScreen(phone: Phone) {
    val pager = rememberPagerState(phone.section) { SECTIONS.size }
    // Those in between are not where it was going.
    LaunchedEffect(pager.settledPage) { phone.section = pager.settledPage }
    LaunchedEffect(phone.section) { if (pager.targetPage != phone.section) pager.animateScrollToPage(phone.section) }
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Head(phone)
        Sections(pager)
        HorizontalPager(pager, Modifier.weight(1f)) { when (it) { 0 -> Home(phone); 1 -> Tasks(phone); 2 -> Calendar(phone); else -> Meetings(phone) } }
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
private fun Me(phone: Phone) {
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
    val today = LocalDate.now().toString()
    val open = phone.open.filter { it.due != null && it.due!!.take(10) <= today }
    val done = phone.done.filter { it.due?.take(10) == today && open.none { o -> o.block == it.block } }
    val all = open + done
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp)) {
        Hero()
        NewFolio(phone.renew)
        Invitations(phone, false)
        Heading(tr("mobile-today"), if (all.isEmpty()) null else trOf("mobile-today-count", "done" to all.count { it.done }, "all" to all.size))
        Card {
            if (all.isEmpty()) Text(tr("mobile-today-none"), Modifier.padding(16.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
            else all.take(8).forEachIndexed { i, t -> if (i > 0) Divide(); TaskRow(phone, t) }
        }
        phone.soon?.let { Heading(tr("mobile-next-event")); NextEvent(phone, it) }
        Heading(tr("mobile-recent"))
        if (phone.recent.isEmpty()) Card { Text(tr("mobile-recent-none"), Modifier.padding(16.dp), colors.faint, style = MaterialTheme.typography.bodyMedium) }
        else Row(Modifier.bleed(16.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(10.dp)) {
            for (r in phone.recent) {
                val shape = RoundedCornerShape(18.dp)
                Column(Modifier.size(142.dp, 124.dp).clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable { phone.go(Place.Page(r.page)) }.padding(13.dp)) {
                    PageIcon(r.icon, 24.dp)
                    Spacer(Modifier.weight(1f))
                    Text(r.title.ifBlank { tr("mobile-untitled") }, color = colors.text, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
                    Text(ago(r.atMs), color = colors.faint, maxLines = 1, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

private class Sky(val top: Color, val mid: Color, val low: Color, val far: Color, val near: Color, val front: Color, val sun: Color)

/** The landscape of the desktop's Home, simpler: the light is that of the hour. */
@Composable
private fun Hero() {
    val hour = LocalTime.now().hour
    val s = remember(hour) {
        when (hour) {
            in 6..8 -> Sky(Color(0xFF7C93B8), Color(0xFFE5B7A0), Color(0xFFF6D3A2), Color(0xFF8E7F9C), Color(0xFF64697F), Color(0xFF4F6148), Color(0xFFFFE9BE))
            in 9..16 -> Sky(Color(0xFF5E93C4), Color(0xFF9CC1D8), Color(0xFFDCE8DC), Color(0xFF8FA9B0), Color(0xFF7D9A72), Color(0xFF5C7A48), Color(0xFFFFF6DC))
            in 17..20 -> Sky(Color(0xFFD98A52), Color(0xFFE08E63), Color(0xFFD9807A), Color(0xFF7E5F7E), Color(0xFF5B4A66), Color(0xFF45553A), Color(0xFFFFDB98))
            else -> Sky(Color(0xFF131A2B), Color(0xFF22304A), Color(0xFF3D4C66), Color(0xFF2C3850), Color(0xFF222D3C), Color(0xFF1B2620), Color(0xFFE9EAE0))
        }
    }
    val night = hour !in 6..20
    val drift = if (still()) .3f else rememberInfiniteTransition(label = "sky").animateFloat(0f, 1f, infiniteRepeatable(tween(40000, easing = LinearEasing), RepeatMode.Reverse), label = "drift").value
    Box(Modifier.fillMaxWidth().padding(top = 12.dp).height(148.dp).clip(RoundedCornerShape(20.dp))) {
        Canvas(Modifier.fillMaxSize()) {
            drawRect(Brush.verticalGradient(listOf(s.top, s.mid, s.low)))
            val at = Offset(size.width * .72f, size.height * if (night) .3f else .5f)
            for (r in listOf(58, 42)) drawCircle(s.sun.copy(alpha = .12f), r.dp.toPx(), at)
            drawCircle(s.sun, if (night) 17.dp.toPx() else 25.dp.toPx(), at)
            if (night) for (i in 0..22) drawCircle(Color.White.copy(alpha = .25f + (i * 7 % 5) * .1f), (.6f + i % 3 * .35f).dp.toPx(), Offset(size.width * ((i * 37 % 97) / 97f), size.height * ((i * 23 % 53) / 53f) * .55f))
            for (i in 0..2) {
                val x = size.width * ((i * .42f + drift * .5f) % 1.25f - .12f)
                val y = size.height * (.14f + i * .1f)
                val c = Color.White.copy(alpha = if (night) .06f else .3f)
                drawRoundRect(c, Offset(x, y), Size(58.dp.toPx(), 9.dp.toPx()), CornerRadius(5.dp.toPx()))
                drawRoundRect(c, Offset(x + 13.dp.toPx(), y - 5.dp.toPx()), Size(30.dp.toPx(), 9.dp.toPx()), CornerRadius(5.dp.toPx()))
            }
            listOf(s.far, s.near, s.front).forEachIndexed { i, c ->
                val p = Path().apply {
                    moveTo(0f, size.height)
                    var x = 0f
                    while (x <= size.width) {
                        lineTo(x, size.height * (.6f + i * .13f) + sin(x / size.width * 2 * PI * (1.15 - i * .18) + i * 2.1 + .4).toFloat() * size.height * (.12f - i * .03f))
                        x += 5f
                    }
                    lineTo(size.width, size.height)
                    close()
                }
                drawPath(p, Brush.verticalGradient(listOf(c, lerp(c, Color.Black, .18f)), size.height * .5f))
            }
            drawRect(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = .26f)), size.height * .45f))
        }
        Column(Modifier.align(Alignment.BottomStart).padding(16.dp, 13.dp)) {
            val lift = Shadow(Color.Black.copy(alpha = .4f), Offset(0f, 1f), 8f)
            Text(tr(if (hour in 6..12) "mobile-morning" else if (hour in 13..20) "mobile-afternoon" else "mobile-night"), color = Color.White, style = MaterialTheme.typography.headlineMedium.copy(fontFamily = serif, fontWeight = FontWeight.Bold, shadow = lift))
            Text(longDay(LocalDate.now()), color = Color.White, style = MaterialTheme.typography.labelMedium.copy(shadow = lift))
        }
    }
}
