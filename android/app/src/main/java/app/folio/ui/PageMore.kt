package app.folio.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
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
import app.folio.core.Link
import app.folio.core.Version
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
    var at by remember { mutableIntStateOf(0) }
    // Words of the page to comment on.
    LaunchedEffect(phone.talks.writing) { if (phone.talks.writing != null) at = TALK }
    if (at == TALK && !phone.talks.can) at = 0
    AnimatedVisibility(open, enter = fadeIn(tween(200)), exit = fadeOut(tween(160))) { Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = .55f)).pointerInput(Unit) { detectTapGestures { onClose() } }) }
    Box(Modifier.fillMaxSize(), Alignment.CenterEnd) {
        AnimatedVisibility(open, enter = slideInHorizontally(tween(280, easing = Ease)) { it }, exit = slideOutHorizontally(tween(220, easing = Ease)) { it }) {
            Column(Modifier.width(316.dp).fillMaxHeight().background(colors.chrome).pointerInput(Unit) {
                var x = 0f
                detectHorizontalDragGestures({ x = 0f }, { if (x > 60.dp.toPx()) onClose() }) { c, by -> c.consume(); x += by }
            }.statusBarsPadding().navigationBarsPadding()) {
                Row(Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 10.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                    IconBtn("align-left", tr("mobile-outline"), on = at == 0) { at = 0 }
                    IconBtn("history", tr("mobile-history"), on = at == 1) { at = 1 }
                    IconBtn("link", tr("mobile-links"), on = at == 2) { at = 2 }
                    if (phone.talks.can) Dotted(phone.talks.news) { IconBtn("message-square", tr("cloud-talk-title"), on = at == TALK) { at = TALK } }
                    Spacer(Modifier.weight(1f))
                    IconBtn("x", tr("mobile-close"), onClick = onClose)
                }
                HorizontalDivider(color = colors.line)
                AnimatedContent(at, label = "panel") { i ->
                    if (i == TALK) return@AnimatedContent TalkPart(phone) { b -> page.lines.indexOfFirst { it.id == b }.let { if (it >= 0) onLine(it) } }
                    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 14.dp).padding(bottom = 24.dp)) {
                        when (i) {
                            0 -> { Outline(page, onLine); Links(phone, page) }
                            1 -> History(phone, page, onClose)
                            else -> Links(phone, page)
                        }
                    }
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

@Composable
private fun Links(phone: Phone, page: PageState) {
    val nb = phone.notebook
    val l by produceState<List<Link>?>(null, page.id) { value = withContext(phone.calls) { runCatching { nb?.links(page.id) }.getOrNull() } }
    val list = l ?: return
    Label(trOf("mobile-links-count", "n" to list.size))
    if (list.isEmpty()) return None(tr("mobile-links-none"))
    for (k in list) Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable { phone.go(Place.Page(k.page)) }.heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically) {
        PageIcon(k.icon, 18.dp)
        Text(k.title.ifBlank { tr("mobile-untitled") }, Modifier.padding(start = 8.dp), colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun History(phone: Phone, page: PageState, onClose: () -> Unit) {
    val nb = phone.notebook
    var asked by remember { mutableStateOf<Version?>(null) }
    val l by produceState<List<Version>?>(null, page.id) { value = withContext(phone.calls) { runCatching { nb?.versions(page.id) }.getOrNull() } }
    val list = l ?: return
    Label(tr("mobile-history"))
    if (list.isEmpty()) return None(tr("mobile-history-none"))
    for (v in list) Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).clickable { asked = v }.padding(2.dp, 9.dp)) {
        Text(ago(v.atMs).replaceFirstChar(Char::uppercase), color = colors.text, style = MaterialTheme.typography.bodyMedium)
        Text(trOf("mobile-blocks-count", "n" to v.blocks), color = colors.faint, style = MaterialTheme.typography.bodySmall)
    }
    asked?.let { v ->
        Sheet({ asked = null }) {
            Text(ago(v.atMs).replaceFirstChar(Char::uppercase), color = colors.strong, style = MaterialTheme.typography.titleMedium)
            Text(tr("mobile-history-sub"), Modifier.padding(top = 4.dp, bottom = 18.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
            Btn(tr("mobile-history-back"), Modifier.fillMaxWidth(), enabled = page.writable) { asked = null; onClose(); page.set { restoreVersion(v.id) } }
        }
    }
}

private enum class Part { All, Icon, Cover, Tags, Template }

/** What can be done with a page. */
@Composable
fun PageMenu(phone: Phone, page: PageState, onClose: () -> Unit) {
    var part by remember { mutableStateOf(Part.All) }
    val c = LocalContext.current
    LaunchedEffect(Unit) { phone.notebook?.let { n -> phone.call({}, { n.keepVersion(page.id) }) } }
    val photo = photo { b, n -> page.set { setCoverPicture(page.id, b, n) }; onClose() }
    Sheet(onClose) {
        when (part) {
            Part.All -> {
                Item(tr(if (page.favorite) "mobile-favorite-remove" else "mobile-favorite-add"), onClick = { onClose(); phone.favorite(page.id, !page.favorite) }, lead = { Lead("star") })
                if (page.writable) {
                    Item(tr("mobile-page-icon"), onClick = { part = Part.Icon }, lead = { Lead("smile") })
                    Item(tr("mobile-page-cover"), onClick = { part = Part.Cover }, lead = { Lead("image") })
                    Item(tr("mobile-page-tags"), onClick = { part = Part.Tags }, lead = { Lead("tag") })
                }
                Item(tr("mobile-page-below"), onClick = { onClose(); phone.newPage(page.id) }, lead = { Lead("file-plus") })
                if (page.writable) {
                    Item(tr("mobile-duplicate"), onClick = { onClose(); phone.duplicatePage(page.id) }, lead = { Lead("copy") })
                    Item(tr("tpl-save"), onClick = { part = Part.Template }, lead = { Lead("layout-grid") })
                }
                Item(tr("mobile-copy-link"), onClick = {
                    onClose()
                    c.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Folio", "folio://open/${page.id}"))
                }, lead = { Lead("link") })
                if (phone.email != null && !phone.out) Item(tr("cloud-pub-menu"), onClick = { onClose(); phone.pages.show(page.id, page.title.orEmpty()) }, lead = { Lead("globe") })
                if (page.writable) Item(tr("mobile-delete-page"), onClick = { onClose(); phone.trashPage(page.id) }, danger = true, lead = { Lead("trash-2") })
            }
            Part.Icon -> Icons(page) { page.set { setIcon(page.id, it) }; onClose() }
            Part.Cover -> Covers(page, photo) { page.set { setCover(page.id, it) }; onClose() }
            Part.Tags -> Tags(page)
            Part.Template -> KeepStencil(phone, page, onClose)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Icons(page: PageState, onPick: (String?) -> Unit) {
    var own by remember { mutableStateOf("") }
    Field(own, tr("mobile-page-icon"), hint = tr("mobile-page-icon-hint")) { v ->
        // The first emoji written is the one.
        val it = android.icu.text.BreakIterator.getCharacterInstance().apply { setText(v) }
        val end = it.next()
        if (end != android.icu.text.BreakIterator.DONE && Character.isSupplementaryCodePoint(v.codePointAt(0))) onPick(v.substring(0, end)) else own = v
    }
    FlowRow(Modifier.fillMaxWidth().padding(top = 12.dp).heightIn(max = 340.dp).verticalScroll(rememberScrollState()), Arrangement.SpaceBetween) {
        for (e in EMOJI) Box(Modifier.size(46.dp).clip(RoundedCornerShape(10.dp)).background(if (page.icon == e) colors.accentSoft else colors.raised).clickable { onPick(e) }, Alignment.Center) { Text(e, fontSize = 25.sp) }
    }
    if (page.icon != null) TextBtn(tr("mobile-remove")) { onPick(null) }
}

private val EMOJI = "📝 📚 📖 📒 📌 📎 🗂️ 📅 ✅ 🎯 💡 🔖 🧭 🗺️ ✈️ 🚆 🏖️ 🏔️ 🏠 🪴 🌱 🌿 🍅 🌻 🌙 ☀️ ⭐ 🔥 🌊 🌈 ❤️ 🎉 🎁 🎂 🍲 🍕 ☕ 🍷 🛒 🧾 💶 💼 🧑‍💻 💻 📱 🔧 🧰 🔬 🧪 🎓 🎨 🎸 🎧 🎙️ 🎬 📷 🎮 ⚽ 🏃 🚲 🧘 🩺 💊 🐶 🐱 🦊 👶 👨‍👩‍👧 🤝 💬 📣 🔒 🚀 ⚙️ 🧠 ❓".split(' ')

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

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Tags(page: PageState) {
    var text by remember { mutableStateOf("") }
    fun put(l: List<String>) = page.set { setTags(page.id, l) }
    Field(text, tr("mobile-page-tags"), hint = tr("mobile-tag-hint"), focus = true, onDone = { if (text.isNotBlank()) { put(page.tags + text.trim()); text = "" } }) { text = it }
    FlowRow(Modifier.fillMaxWidth().padding(vertical = 14.dp), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) { for (t in page.tags) Chip(t, "x", true) { put(page.tags - t) } }
}
