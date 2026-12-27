package app.folio.ui

import android.graphics.Bitmap
import android.graphics.SurfaceTexture
import android.media.MediaPlayer
import android.view.Surface
import android.view.TextureView
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.folio.Lent
import app.folio.PageState
import app.folio.Phone
import app.folio.Place
import app.folio.core.BlockRow
import app.folio.core.Pdf
import app.folio.core.PdfBox
import app.folio.core.PdfHit
import app.folio.core.PdfPick
import app.folio.core.PdfSize
import app.folio.core.Problem
import app.folio.core.tr
import app.folio.said
import java.io.File
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// -- films and sounds

/** What is playing, from the copy that was lent. Only one sounds at a time. */
internal class Movie(private val file: File) {
    private val p: MediaPlayer = MediaPlayer().apply { setDataSource(file.path); prepare() }
    val ms: Long = p.duration.coerceAtLeast(0).toLong()
    var playing by mutableStateOf(false)
        private set
    var at by mutableLongStateOf(0)
    var shape by mutableFloatStateOf(if (p.videoWidth > 0 && p.videoHeight > 0) p.videoWidth.toFloat() / p.videoHeight else 16 / 9f)
        private set
    var speed by mutableFloatStateOf(1f)
        private set
    var muted by mutableStateOf(false)
        private set

    init {
        p.setOnVideoSizeChangedListener { _, w, h -> if (w > 0 && h > 0) shape = w.toFloat() / h }
        p.setOnCompletionListener { playing = false; at = ms }
    }

    fun toggle() { if (playing) stop() else play() }

    fun play() {
        if (one !== this) one?.stop()
        one = this
        if (at >= ms) seek(0)
        p.start()
        // (setting it also starts it)
        if (speed != 1f) p.playbackParams = p.playbackParams.setSpeed(speed)
        playing = true
    }

    fun stop() { if (playing) p.pause(); playing = false }
    fun seek(to: Long) { at = to.coerceIn(0, ms); p.seekTo(at, MediaPlayer.SEEK_CLOSEST) }
    fun faster() { speed = SPEEDS[(SPEEDS.indexOf(speed) + 1) % SPEEDS.size]; if (playing) p.playbackParams = p.playbackParams.setSpeed(speed) }
    fun mute() { muted = !muted; (if (muted) 0f else 1f).let { p.setVolume(it, it) } }
    fun look() { if (playing) at = p.currentPosition.toLong().coerceIn(0, ms) }
    fun on(s: Surface?) { runCatching { p.setSurface(s) } }

    fun end() {
        playing = false
        if (one === this) one = null
        p.release()
        file.delete()
    }

    companion object {
        val SPEEDS = listOf(1f, 1.25f, 1.5f, 2f, .75f)
        private var one: Movie? = null
    }
}

/** The one of a block, while the block is seen. Asked for when it is touched: a large file is not copied for nothing. */
@Composable
internal fun movieOf(phone: Phone, r: BlockRow): Pair<Movie?, (then: (Movie) -> Unit) -> Unit> {
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    var m by remember(r.file) { mutableStateOf<Movie?>(null) }
    var busy by remember { mutableStateOf(false) }
    val no = tr("media-unknown")
    DisposableEffect(r.file) { onDispose { m?.end(); m = null } }
    LaunchedEffect(m?.playing) { while (m?.playing == true) { m?.look(); delay(200) } }
    return m to { then ->
        val now = m
        val (nb, h) = phone.notebook to r.file
        if (now != null) then(now)
        else if (nb != null && h != null && !busy) {
            busy = true
            scope.launch {
                try {
                    val f = Lent.out(c, r.name)
                    withContext(Dispatchers.IO) { nb.fileOut(h, f.path) }
                    val made = withContext(Dispatchers.IO) { runCatching { Movie(f) }.getOrNull() }
                    if (made == null) phone.notice = no else { m = made; then(made) }
                } catch (e: Problem) {
                    phone.notice = e.said
                } finally {
                    busy = false
                }
            }
        }
    }
}

@Composable
internal fun Slide(at: Long, ms: Long, bright: Boolean, modifier: Modifier, onSeek: (Long) -> Unit) = Slider(
    if (ms > 0) (at.toFloat() / ms).coerceIn(0f, 1f) else 0f, { onSeek((it * ms).toLong()) }, modifier.height(30.dp), ms > 0,
    colors = SliderDefaults.colors(thumbColor = if (bright) Color.White else colors.accent, activeTrackColor = if (bright) Color.White else colors.accent, inactiveTrackColor = if (bright) Color.White.copy(alpha = .3f) else colors.chip),
)

/** Where it is, how fast it goes and whether it is heard. */
@Composable
private fun Controls(m: Movie, bright: Boolean, end: @Composable () -> Unit) = Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
    val ink = if (bright) Color.White else colors.muted
    val small = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum")
    Text(songClock(m.at), color = ink, style = small)
    Slide(m.at, m.ms, bright, Modifier.weight(1f).padding(horizontal = 9.dp)) { m.seek(it) }
    Text(songClock(m.ms), color = ink, style = small)
    val say = tr("media-speed")
    Box(Modifier.height(44.dp).clip(CircleShape).clickable(onClickLabel = say, role = Role.Button) { m.faster() }.padding(horizontal = 9.dp), Alignment.Center) { Text(if (m.speed == 1f) "1×" else "%s×".format(java.util.Locale.getDefault(), java.text.DecimalFormat("0.##").format(m.speed)), color = ink, style = small) }
    end()
}

@Composable
private fun White(icon: String, label: String, onClick: () -> Unit) = Box(Modifier.size(44.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onClick), Alignment.Center) { Glyph(icon, label, size = 18.dp, tint = Color.White) }

/** A sound in the page, under its name. */
@Composable
internal fun SoundBar(m: Movie) = Controls(m, false) { IconBtn(if (m.muted) "volume-x" else "volume-2", tr(if (m.muted) "media-unmute" else "media-mute"), size = 40.dp) { m.mute() } }

/** A film in the page; whole, over everything. */
@Composable
fun Film(phone: Phone, r: BlockRow) {
    val (m, ask) = movieOf(phone, r)
    var whole by remember { mutableStateOf(false) }
    Column(Modifier.padding(vertical = 6.dp).fillMaxWidth().clip(androidx.compose.foundation.shape.RoundedCornerShape(14.dp)).background(Color.Black)) {
        if (m == null || whole) {
            val say = tr("media-play")
            Box(Modifier.fillMaxWidth().aspectRatio(m?.shape?.coerceIn(.6f, 2.4f) ?: (16 / 9f)).clickable(role = Role.Button) { ask { it.play() } }.semantics { contentDescription = say }, Alignment.Center) {
                Box(Modifier.size(58.dp).clip(CircleShape).background(colors.accent), Alignment.Center) { Glyph("play", null, size = 24.dp, tint = colors.onAccent) }
                Text(r.name, Modifier.align(Alignment.BottomStart).padding(12.dp), Color.White.copy(alpha = .8f), maxLines = 1, style = MaterialTheme.typography.bodySmall)
            }
        } else Screened(m, Modifier.fillMaxWidth().aspectRatio(m.shape.coerceIn(.6f, 2.4f)), false) { whole = true }
    }
    if (whole && m != null) Dialog({ whole = false }, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) { Screened(m, Modifier.fillMaxSize().background(Color.Black), true) { whole = false } }
}

/** The picture and, while they are wanted, its controls. */
@Composable
private fun Screened(m: Movie, modifier: Modifier, whole: Boolean, onWhole: () -> Unit) {
    var shown by remember { mutableStateOf(true) }
    LaunchedEffect(shown, m.playing) { if (shown && m.playing) { delay(3000); shown = false } }
    Box(modifier.clickable(remember { MutableInteractionSource() }, null) { shown = !shown }, Alignment.Center) {
        AndroidView({ c ->
            TextureView(c).apply {
                surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                    private var s: Surface? = null
                    override fun onSurfaceTextureAvailable(t: SurfaceTexture, w: Int, h: Int) { s = Surface(t).also(m::on); if (!m.playing) m.seek(m.at) }
                    override fun onSurfaceTextureSizeChanged(t: SurfaceTexture, w: Int, h: Int) {}
                    override fun onSurfaceTextureDestroyed(t: SurfaceTexture): Boolean { s?.release(); return true }
                    override fun onSurfaceTextureUpdated(t: SurfaceTexture) {}
                }
            }
        }, Modifier.aspectRatio(m.shape))
        AnimatedVisibility(shown || !m.playing, Modifier.matchParentSize(), enter = fadeIn(), exit = fadeOut()) {
            Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = .35f)).then(if (whole) Modifier.statusBarsPadding().navigationBarsPadding() else Modifier)) {
                Box(Modifier.align(Alignment.Center).size(58.dp).clip(CircleShape).background(Color.Black.copy(alpha = .5f)).clickable(role = Role.Button) { m.toggle() }, Alignment.Center) { Glyph(if (m.playing) "pause" else "play", tr(if (m.playing) "media-pause" else "media-play"), size = 24.dp, tint = Color.White) }
                Box(Modifier.align(Alignment.BottomCenter)) {
                    Controls(m, true) {
                        White(if (m.muted) "volume-x" else "volume-2", tr(if (m.muted) "media-unmute" else "media-mute")) { m.mute() }
                        White(if (whole) "minimize" else "maximize", tr(if (whole) "mobile-canvas-full-exit" else "mobile-canvas-full"), onWhole)
                    }
                }
            }
        }
    }
}

// -- PDF

private fun bitmap(d: Pdf, page: Int, scale: Float): ImageBitmap? = runCatching {
    val p = d.draw(page.toUInt(), scale) ?: return null
    Bitmap.createBitmap(p.width.toInt(), p.height.toInt(), Bitmap.Config.ARGB_8888).apply { copyPixelsFromBuffer(ByteBuffer.wrap(p.rgba)) }.asImageBitmap()
}.getOrNull()

/** Read and opened, or why not. */
@Composable
private fun opened(phone: Phone, hash: String): Pair<Pdf?, String?> {
    var got by remember(hash) { mutableStateOf<Pair<Pdf?, String?>>(null to null) }
    val none = tr("media-pdf-missing")
    LaunchedEffect(hash, phone.files) {
        if (got.first != null) return@LaunchedEffect
        val nb = phone.notebook ?: return@LaunchedEffect
        got = withContext(Dispatchers.IO) { try { nb.pdf(hash) to null } catch (e: Problem) { null to if (e is Problem.Other) e.said else none } }
    }
    DisposableEffect(hash) { onDispose { got.first?.close(); got = null to null } }
    return got
}

/** One page, as wide as it is given, with what was found and what is chosen on it. */
@Composable
private fun Leaf(d: Pdf, page: Int, size: PdfSize, modifier: Modifier, hits: List<List<PdfBox>> = emptyList(), now: List<PdfBox>? = null, picked: List<PdfBox>? = null, onPick: ((PdfPick?) -> Unit)? = null) = BoxWithConstraints(modifier.fillMaxWidth().aspectRatio(size.width / size.height.coerceAtLeast(1f)).background(Color.White)) {
    val k = constraints.maxWidth / size.width.coerceAtLeast(1f)
    val scope = rememberCoroutineScope()
    val pic by produceState<ImageBitmap?>(null, d, page, k) { value = withContext(Dispatchers.Default) { bitmap(d, page, k) } ?: value }
    pic?.let { Image(it, null, Modifier.fillMaxSize()) }
    val (found, at, own) = Triple(Color(0x55E8C84A), Color(0x99E5A05C), colors.accent.copy(alpha = .35f))
    val choose = if (onPick == null) Modifier else Modifier.pointerInput(d, page, k) {
        var from = Offset.Zero
        fun to(p: Offset) { val a = from; scope.launch { onPick(withContext(Dispatchers.Default) { runCatching { d.pick(page.toUInt(), a.x / k, a.y / k, p.x / k, p.y / k) }.getOrNull() }) } }
        detectDragGesturesAfterLongPress({ from = it; to(it) }) { c, _ -> c.consume(); to(c.position) }
    }
    Canvas(Modifier.fillMaxSize().then(choose)) {
        fun put(all: List<PdfBox>, ink: Color) { for (b in all) drawRect(ink, Offset(b.x * k, b.y * k), Size(b.w * k, b.h * k)) }
        for (h in hits) put(h, if (h === now) at else found)
        picked?.let { put(it, own) }
    }
}

/** A PDF in the page: a leaf at a time, and whole when it is touched. */
@Composable
fun PdfInPage(phone: Phone, page: PageState, r: BlockRow) {
    val hash = r.file ?: return
    val name = r.name
    val (d, why) = opened(phone, hash)
    var at by rememberSaveable(hash) { mutableIntStateOf(0) }
    val sizes = remember(d) { d?.sizes().orEmpty() }
    Column(Modifier.box()) {
        fun open() = phone.go(Place.Paper(page.id, r.id, hash, name))
        if (d == null || sizes.isEmpty()) Text(why ?: tr("media-pdf-opening"), Modifier.fillMaxWidth().clickable { open() }.padding(16.dp, 26.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
        else Box(Modifier.clickable(role = Role.Button, onClickLabel = tr("mobile-canvas-full")) { open() }) { Leaf(d, at.coerceIn(sizes.indices), sizes[at.coerceIn(sizes.indices)], Modifier) }
        Row(Modifier.padding(start = 14.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(name, Modifier.weight(1f), colors.strong, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
            if (sizes.size > 1) {
                IconBtn("chevron-left", tr("media-pdf-prev"), enabled = at > 0, size = 44.dp) { at-- }
                Text(trOf("media-pdf-page-of", "page" to at + 1, "pages" to sizes.size), color = colors.muted, style = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum"))
                IconBtn("chevron-right", tr("media-pdf-next"), enabled = at < sizes.lastIndex, size = 44.dp) { at++ }
            }
            IconBtn("maximize", tr("mobile-canvas-full"), size = 44.dp) { open() }
        }
    }
}

/** All of it: its leaves one after another, larger with two fingers, searched, and what it says chosen by holding. */
@Composable
fun PaperScreen(phone: Phone, p: Place.Paper) {
    val c = LocalContext.current
    val scope = rememberCoroutineScope()
    val (d, why) = opened(phone, p.hash)
    val sizes = remember(d) { d?.sizes().orEmpty() }
    val list = rememberLazyListState()
    var zoom by rememberSaveable { mutableFloatStateOf(1f) }
    // What is drawn: it waits for the fingers.
    var drawn by remember { mutableFloatStateOf(1f) }
    LaunchedEffect(zoom) { delay(220); drawn = zoom }
    var finding by rememberSaveable { mutableStateOf(false) }
    var words by rememberSaveable { mutableStateOf("") }
    var hits by remember { mutableStateOf<List<PdfHit>?>(null) }
    var at by remember { mutableIntStateOf(0) }
    var picked by remember { mutableStateOf<Pair<Int, PdfPick>?>(null) }
    var menu by remember { mutableStateOf(false) }
    val left by produceState<app.folio.core.PdfMarks?>(null, d) { value = d?.let { withContext(Dispatchers.Default) { runCatching { it.leftOnIt() }.getOrNull() } } }
    LaunchedEffect(d, words, finding) {
        hits = null
        if (d == null || !finding || words.isBlank()) return@LaunchedEffect
        delay(300)
        at = 0
        hits = withContext(Dispatchers.Default) { runCatching { d.find(words) }.getOrNull() }
    }
    val now = hits?.getOrNull(at)
    val dens = LocalDensity.current
    val bar by remember { derivedStateOf { list.firstVisibleItemIndex } }
    val empty = tr("media-pdf-no-text")
    fun bring(marks: Boolean) {
        val pdf = d ?: return
        scope.launch {
            try {
                val n = withContext(phone.calls) { phone.notebook?.bringPdf(p.page, p.block, pdf, marks) } ?: 0u
                if (n == 0u) phone.notice = empty else { phone.look(); phone.goBack(); phone.page?.reload() }
            } catch (e: Problem) { phone.notice = e.said }
        }
    }
    Column(Modifier.fillMaxSize().background(colors.sunken)) {
        Column(Modifier.background(colors.content).statusBarsPadding()) {
            Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                IconBtn("chevron-left", tr("mobile-back")) { phone.goBack() }
                Column(Modifier.weight(1f)) {
                    Text(p.name, color = colors.strong, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                    if (sizes.isNotEmpty()) Text(trOf("media-pdf-page-of", "page" to bar + 1, "pages" to sizes.size), color = colors.muted, style = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum"))
                }
                IconBtn("search", tr("media-pdf-find"), on = finding, enabled = d != null) { finding = !finding }
                Box {
                    IconBtn("ellipsis", tr("mobile-more")) { menu = true }
                    DropdownMenu(menu, { menu = false }, containerColor = colors.raised) {
                        @Composable fun one(text: String, icon: String, sub: String? = null, f: () -> Unit) = Item(text, sub, { menu = false; f() }, lead = { Lead(icon) })
                        Column(Modifier.width(270.dp)) {
                            val l = left
                            if (l != null && l.marks + l.notes > 0u) one(tr("media-pdf-bring"), "highlighter", marked(l)) { bring(true) }
                            if (d != null) one(tr("media-pdf-bring-text"), "file-text") { bring(false) }
                            one(tr("mobile-file-share"), "share-2") {
                                scope.launch {
                                    val f = Lent.out(c, p.name)
                                    try { withContext(Dispatchers.IO) { phone.notebook?.fileOut(p.hash, f.path) }; Lent.show(c, f, true) } catch (e: Problem) { phone.notice = e.said }
                                }
                            }
                        }
                    }
                }
            }
            AnimatedVisibility(finding) {
                Row(Modifier.padding(14.dp, 0.dp, 6.dp, 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.weight(1f)) { Seek(words, tr("media-pdf-find")) { words = it } }
                    val all = hits
                    if (all != null) Text(if (all.isEmpty()) tr("media-pdf-none") else trOf("media-pdf-hit-of", "hit" to at + 1, "hits" to all.size), Modifier.padding(start = 10.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
                    IconBtn("chevron-up", tr("media-pdf-hit-prev"), enabled = !all.isNullOrEmpty(), size = 40.dp) { at = (at - 1).mod(all!!.size) }
                    IconBtn("chevron-down", tr("media-pdf-hit-next"), enabled = !all.isNullOrEmpty(), size = 40.dp) { at = (at + 1).mod(all!!.size) }
                }
            }
        }
        if (d == null || sizes.isEmpty()) { Text(why ?: tr("media-pdf-opening"), Modifier.padding(24.dp), colors.muted, style = MaterialTheme.typography.bodyMedium); return@Column }
        BoxWithConstraints(Modifier.weight(1f).pointerInput(Unit) {
            // Two fingers make it larger; one goes along it.
            awaitEachGesture {
                awaitFirstDown(false, PointerEventPass.Initial)
                do {
                    val e = awaitPointerEvent(PointerEventPass.Initial)
                    if (e.changes.count { it.pressed } > 1) {
                        zoom = (zoom * e.calculateZoom()).coerceIn(1f, 4f)
                        e.changes.forEach { it.consume() }
                    }
                } while (e.changes.any { it.pressed })
            }
        }) {
            // Every leaf at the same scale: the widest one fits.
            val widest = remember(sizes) { sizes.maxOf { it.width } }
            val k = (maxWidth - 16.dp) / widest * drawn
            LaunchedEffect(now) {
                val h = now ?: return@LaunchedEffect
                list.animateScrollToItem(h.page.toInt(), with(dens) { (k * (h.boxes.firstOrNull()?.y ?: 0f)).roundToPx() - 120.dp.roundToPx() })
            }
            LazyColumn(Modifier.fillMaxSize().horizontalScroll(rememberScrollState()).width(maxOf(maxWidth, k * widest + 16.dp)), list, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp), contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 10.dp)) {
                itemsIndexed(sizes) { i, s ->
                    Leaf(d, i, s, Modifier.width(k * s.width), hits.orEmpty().filter { it.page.toInt() == i }.map { it.boxes }, now?.takeIf { it.page.toInt() == i }?.boxes, picked?.takeIf { it.first == i }?.second?.boxes) { picked = it?.let { x -> i to x } }
                }
            }
            val copied = tr("mobile-copied")
            androidx.compose.animation.AnimatedVisibility(picked != null, Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(18.dp), enter = fadeIn(), exit = fadeOut()) {
                Row(Modifier.clip(CircleShape).background(colors.raised).padding(6.dp), Arrangement.spacedBy(6.dp)) {
                    Btn(tr("mobile-copy"), icon = "copy") {
                        picked?.let { x -> c.getSystemService(android.content.ClipboardManager::class.java).setPrimaryClip(android.content.ClipData.newPlainText("Folio", x.second.text)); phone.notice = copied }
                        picked = null
                    }
                    IconBtn("x", tr("mobile-close")) { picked = null }
                }
            }
        }
    }
}

private fun marked(l: app.folio.core.PdfMarks): String {
    val (m, n) = l.marks.toInt() to l.notes.toInt()
    return if (n == 0) trOf("media-pdf-marks", "marks" to m) else if (m == 0) trOf("media-pdf-notes", "notes" to n) else trOf("media-pdf-marks-notes", "marks" to m, "notes" to n)
}
