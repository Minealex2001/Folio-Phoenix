package app.folio.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.Cover
import app.folio.core.tr
import kotlinx.coroutines.withContext

/** The colours of the desktop (`cover_presets` in `crates/app/src/page_header.rs`). */
private val COVERS = listOf("musgo", "verde", "ambar", "cielo", "lavanda", "coral", "grafito", "aurora", "atardecer", "noche", "colinas")

@Composable
private fun fill(id: String): Brush {
    val c = colors
    val violet = Colors.accents(c.content.red < .5f).getValue("violet")
    fun of(a: Color, t: Float) = lerp(c.content, a, t)
    fun soft(a: Color) = of(a, .42f).let { Brush.linearGradient(listOf(it, it)) }
    fun two(a: Color, b: Color) = Brush.horizontalGradient(listOf(of(a, .5f), of(b, .36f)))
    return when (id) {
        "verde" -> soft(lerp(c.info, Color(0xFFA9C06A), .45f))
        "ambar" -> soft(c.warning)
        "cielo" -> soft(c.info)
        "lavanda" -> soft(violet)
        "coral" -> soft(c.danger)
        "grafito" -> of(c.faint, .3f).let { Brush.linearGradient(listOf(it, it)) }
        "aurora" -> two(c.accent, c.info)
        "atardecer" -> two(c.warning, c.danger)
        "noche" -> two(violet, c.info)
        "colinas" -> of(c.accent, .14f).let { Brush.linearGradient(listOf(it, it)) }
        else -> soft(c.accent)
    }
}

/** What is over the title of a page. */
@Composable
fun CoverBand(phone: Phone, cover: Cover, height: Dp, modifier: Modifier = Modifier) {
    val color = cover.color
    val whole = modifier.fillMaxWidth().height(height)
    if (color != null) {
        val c = colors
        Box(whole.background(fill(color))) {
            if (color == "colinas") Canvas(Modifier.fillMaxSize()) {
                // The three hills and the sun of the desktop (`crates/ui/src/surfaces.rs`), 760 by 130.
                val (w, h) = size.width / 760f to size.height / 130f
                drawCircle(lerp(c.strong, c.accent, .45f).copy(alpha = .55f), 26f * h, Offset(590f * w, 46f * h))
                for ((hill, by) in listOf(floatArrayOf(84f, 120f, 40f, 210f, 96f, 330f, 66f, 450f, 36f, 560f, 30f, 760f, 78f) to .34f, floatArrayOf(104f, 140f, 70f, 260f, 116f, 400f, 90f, 540f, 64f, 640f, 72f, 760f, 100f) to .22f, floatArrayOf(120f, 180f, 100f, 320f, 128f, 470f, 112f, 620f, 96f, 680f, 104f, 760f, 116f) to .12f)) {
                    val p = Path().apply {
                        moveTo(0f, hill[0] * h)
                        for (i in listOf(1, 7)) cubicTo(hill[i] * w, hill[i + 1] * h, hill[i + 2] * w, hill[i + 3] * h, hill[i + 4] * w, hill[i + 5] * h)
                        lineTo(size.width, size.height); lineTo(0f, size.height); close()
                    }
                    drawPath(p, lerp(c.content, c.accent, by))
                }
            }
        }
        return
    }
    val nb = phone.notebook
    val b by produceState<ImageBitmap?>(null, cover.picture, phone.files) { if (value == null) value = cover.picture?.let { h -> withContext(phone.calls) { runCatching { nb?.picture(h) }.getOrNull()?.let(::decode) } } }
    Box(whole.background(colors.sunken)) { b?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) } }
}

/** What is said of the page, in the panel. */
private const val TALK = 3

/** At the other side: what the page has inside, how it was, and who names it. */
@Composable
fun Panel(phone: Phone, page: PageState, open: Boolean, onClose: () -> Unit, onLine: (Int) -> Unit) {
    PanelAt(phone, page)
    AnimatedVisibility(open, enter = fadeIn(tween(200)), exit = fadeOut(tween(160))) { Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = .55f)).pointerInput(Unit) { detectTapGestures { onClose() } }) }
    Box(Modifier.fillMaxSize(), Alignment.CenterEnd) {
        AnimatedVisibility(open, enter = slideInHorizontally(tween(280, easing = Ease)) { it }, exit = slideOutHorizontally(tween(220, easing = Ease)) { it }) {
            Column(Modifier.width(316.dp).fillMaxHeight().background(colors.chrome).pointerInput(Unit) {
                var x = 0f
                detectHorizontalDragGestures({ x = 0f }, { if (x > 60.dp.toPx()) onClose() }) { c, by -> c.consume(); x += by }
            }.statusBarsPadding().navigationBarsPadding()) {
                Row(Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 10.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                    // Its icons are at the edge already, where there is one.
                    if (LocalShape.current != Shape.Phone) Text(parts(phone).firstOrNull { it.first == page.panelAt }?.let { tr(it.third) }.orEmpty(), Modifier.padding(start = 6.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
                    else for ((i, icon, name) in parts(phone)) Dotted(i == TALK && phone.talks.news) { IconBtn(icon, tr(name), on = page.panelAt == i) { page.panelAt = i } }
                    Spacer(Modifier.weight(1f))
                    IconBtn("x", tr("mobile-close"), onClick = onClose)
                }
                HorizontalDivider(color = colors.line)
                PanelPart(phone, page, onLine)
            }
        }
    }
}

private fun parts(phone: Phone) = listOfNotNull(Triple(0, "align-left", "mobile-outline"), Triple(1, "history", "mobile-history"), Triple(2, "link", "mobile-links"), Triple(TALK, "message-square", "cloud-talk-title").takeIf { phone.talks.can })

/** The part that something else asks for. */
@Composable
private fun PanelAt(phone: Phone, page: PageState) {
    // Words of the page to comment on.
    LaunchedEffect(phone.talks.writing) { if (phone.talks.writing != null) page.panelAt = TALK }
    LaunchedEffect(page.talk) { if (page.talk) { page.talk = false; page.panelAt = TALK; page.panel = true } }
    LaunchedEffect(phone.talks.can) { if (page.panelAt == TALK && !phone.talks.can) page.panelAt = 0 }
}

@Composable
private fun PanelPart(phone: Phone, page: PageState, onLine: (Int) -> Unit) = AnimatedContent(page.panelAt, label = "panel") { i ->
    if (i == TALK) return@AnimatedContent TalkPart(phone) { b -> page.lines.indexOfFirst { it.id == b }.let { if (it >= 0) onLine(it) } }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp).padding(bottom = 24.dp)) {
        when (i) {
            0 -> { Outline(page, onLine); Links(phone, page, false) }
            1 -> History(phone, page)
            else -> Links(phone, page, true)
        }
    }
}

/** Where there is room: the icons of the panel at the edge, and the panel [beside] the page or over it. */
@Composable
fun Saying(phone: Phone, page: PageState, beside: Boolean, onLine: (Int) -> Unit) {
    val still = still()
    val likes = phone.likes
    val whole = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp() }
    // With Quill beside too, it is left for the page to be read: the panel comes back when Quill goes.
    val room = !phone.quill.open || whole - (if (likes.side) 262.dp else 62.dp) - 372.dp - 320.dp >= 440.dp
    val open = if (beside) likes.panel && room else page.panel
    // On a half folded screen, from the crease on.
    val wide = LocalCrease.current?.let { whole - it - 49.dp }?.takeIf { it >= 220.dp && !phone.quill.open } ?: 270.dp
    if (beside) PanelAt(phone, page)
    Row(Modifier.fillMaxHeight()) {
        AnimatedVisibility(beside && open, enter = if (still) fadeIn(snap()) else expandHorizontally(tween(260, easing = Ease), Alignment.Start) + fadeIn(), exit = if (still) fadeOut(snap()) else shrinkHorizontally(tween(200, easing = Ease), Alignment.Start) + fadeOut()) {
            Row(Modifier.width(wide).fillMaxHeight().background(colors.chrome)) {
                VerticalDivider(color = colors.line)
                Box(Modifier.weight(1f).imePadding().padding(top = 6.dp)) { PanelPart(phone, page, onLine) }
            }
        }
        VerticalDivider(color = colors.line)
        Column(Modifier.width(48.dp).fillMaxHeight().background(colors.chrome).padding(top = 8.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally) {
            for ((i, icon, name) in parts(phone)) Dotted(i == TALK && phone.talks.news) {
                TipBtn(icon, tr(name), open && page.panelAt == i, Beside.Start) {
                    val shut = open && page.panelAt == i
                    page.panelAt = i
                    if (beside) { if (!room) phone.quill.hide(); likes.panel(!shut) } else page.panel = !shut
                }
            }
        }
    }
}

@Composable
private fun Outline(page: PageState, onLine: (Int) -> Unit) {
    Label(tr("mobile-outline"))
    val heads = page.lines.withIndex().filter { it.value.row.kind in setOf("h1", "h2", "h3") && it.value.text.isNotBlank() }
    if (heads.isEmpty()) return None(tr("mobile-outline-none"))
    val top = heads.minOf { it.value.row.kind }[1]
    for ((i, l) in heads) Text(rich(l.text), Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable { onLine(i) }.padding(start = (2 + (l.row.kind[1] - top) * 14).dp, top = 11.dp, bottom = 11.dp, end = 4.dp), if (l.row.kind[1] == top) colors.text else colors.second, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun None(text: String) = Text(text, Modifier.padding(2.dp, 6.dp), colors.faint, style = MaterialTheme.typography.bodySmall)

private enum class Part { All, Export, Icon, Cover, Template }

/** What can be done with a page. */
@Composable
fun PageMenu(phone: Phone, page: PageState, onClose: () -> Unit) {
    var part by remember { mutableStateOf(Part.All) }
    val c = LocalContext.current
    LaunchedEffect(Unit) { phone.notebook?.let { n -> phone.call({}, { n.keepVersion(page.id) }) } }
    val photo = photo { b, n -> page.set { setCoverPicture(page.id, b, n) }; onClose() }
    if (part == Part.Export) return ExportSheet(phone, page.id, onClose)
    Sheet(onClose) {
        when (part) {
            Part.Export -> {}
            Part.All -> {
                Item(tr(if (page.favorite) "mobile-favorite-remove" else "mobile-favorite-add"), onClick = { onClose(); phone.favorite(page.id, !page.favorite) }, lead = { Lead("star") })
                if (page.writable) {
                    Item(tr("mobile-page-icon"), onClick = { part = Part.Icon }, lead = { Lead("smile") })
                    Item(tr("mobile-page-cover"), onClick = { part = Part.Cover }, lead = { Lead("image") })
                    if (page.description == null) Item(tr("editor-header-add-description"), onClick = { onClose(); page.describing = true }, lead = { Lead("align-left") })
                    Item(tr("mobile-page-props"), onClick = { onClose(); page.asking = "" }, lead = { Lead("tag") })
                }
                Item(tr("mobile-page-below"), onClick = { onClose(); phone.newPage(page.id) }, lead = { Lead("file-plus") })
                if (page.writable) {
                    Item(tr("mobile-quill-translate-page"), onClick = { onClose(); phone.quill.pen(page, emptyList()) }, lead = { Lead("languages") })
                    Item(tr("mobile-duplicate"), onClick = { onClose(); phone.duplicatePage(page.id) }, lead = { Lead("copy") })
                    Item(tr("tpl-save"), onClick = { part = Part.Template }, lead = { Lead("layout-grid") })
                }
                Item(tr("mobile-copy-link"), onClick = {
                    onClose()
                    c.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Folio", phone.notebook?.outside(page.id, null)))
                }, lead = { Lead("link") })
                val copied = tr("mobile-copied")
                Item(tr("meet-page-export-copy"), onClick = { onClose(); page.markdown(emptySet()) { c.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Folio", it)); phone.notice = copied } }, lead = { Lead("clipboard-paste") })
                Item(tr("data-impex-export-title"), onClick = { page.flush(); part = Part.Export }, lead = { Lead("upload") })
                if (page.mayLock) Item(tr(if (page.locked) "editor-header-unlock-page" else "editor-header-lock-page"), onClick = { onClose(); page.focus = null; page.flush(); page.set { lockPage(page.id, !page.locked) } }, lead = { Lead(if (page.locked) "lock-open" else "lock") })
                if (phone.email != null && !phone.out) Item(tr("cloud-pub-menu"), onClick = { onClose(); phone.pages.show(page.id, page.title.orEmpty()) }, lead = { Lead("globe") })
                if (page.writable) Item(tr("mobile-delete-page"), onClick = { onClose(); phone.trashPage(page.id) }, danger = true, lead = { Lead("trash-2") })
            }
            Part.Icon -> IconChoice(phone, page.icon) { page.set { setIcon(page.id, it) }; onClose() }
            Part.Cover -> Covers(page, photo) { page.set { setCover(page.id, it) }; onClose() }
            Part.Template -> KeepStencil(phone, page, onClose)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Covers(page: PageState, onPhoto: () -> Unit, onPick: (String?) -> Unit) {
    Text(tr("mobile-page-cover"), Modifier.padding(bottom = 12.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
    FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp), Arrangement.spacedBy(10.dp), maxItemsInEachRow = 3) {
        for (id in COVERS) {
            val say = tr("editor-header-cover-$id")
            val on = page.cover?.color == id
            Box(Modifier.weight(1f).height(54.dp).clip(RoundedCornerShape(12.dp)).background(fill(id)).border(if (on) 2.dp else 1.dp, if (on) colors.accent else colors.line, RoundedCornerShape(12.dp)).clickable(role = Role.Button) { onPick(id) }.semantics { contentDescription = say })
        }
        Box(Modifier.weight(1f).height(54.dp).clip(RoundedCornerShape(12.dp)).background(colors.chip).clickable(role = Role.Button, onClick = onPhoto), Alignment.Center) { Glyph("image", tr("mobile-page-photo"), tint = colors.second) }
    }
    if (page.cover != null) TextBtn(tr("mobile-remove")) { onPick(null) }
}
