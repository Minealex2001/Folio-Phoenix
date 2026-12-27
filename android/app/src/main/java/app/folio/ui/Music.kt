package app.folio.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.provider.Settings
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.Sounds
import app.folio.core.MusicFound
import app.folio.core.MusicKind
import app.folio.core.MusicPlace
import app.folio.core.MusicRepeat
import app.folio.core.MusicShelf
import app.folio.core.MusicSign
import app.folio.core.MusicTrack
import app.folio.core.MusicWhich
import app.folio.core.musicOpen
import app.folio.core.tr
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** `3:07` */
internal fun songClock(ms: Long): String { val s = ms.coerceAtLeast(0) / 1000; return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60) }

private fun lasting(ms: Long): String { val m = ((ms + 30_000) / 60_000).toInt(); return if (m >= 60) trOf("music-hours", "h" to m / 60, "m" to m % 60) else trOf("music-minutes", "m" to m) }

/** A cover, whole and with corners as small as Spotify asks. */
@Composable
internal fun CoverPic(phone: Phone, address: String?, size: Dp?, art: ImageBitmap? = null, round: Boolean = false, icon: String = "music") {
    val pic by androidx.compose.runtime.produceState(address?.let(phone.music::cover), address) { value = address?.let { phone.music.bring(it) } }
    val shape = if (round) CircleShape else RoundedCornerShape(if (size != null && size < 100.dp) 4.dp else 8.dp)
    Box((if (size != null) Modifier.size(size) else Modifier.fillMaxWidth().aspectRatio(1f)).clip(shape).background(colors.chip), Alignment.Center) {
        val p = art ?: pic
        if (p == null) Glyph(icon, null, size = if (size != null) size * .42f else 64.dp, tint = colors.faint)
        else Image(p, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
    }
}

@Composable
private fun PlayBtn(on: Boolean, size: Dp, onClick: () -> Unit) {
    val say = tr(if (on) "music-pause" else "music-play")
    Box(Modifier.size(size).clip(CircleShape).background(colors.accent).clickable(role = Role.Button, onClick = onClick).semantics { contentDescription = say }, Alignment.Center) {
        AnimatedContent(on, transitionSpec = { fadeIn() togetherWith fadeOut() }, label = "play") { Glyph(if (it) "pause" else "play", null, size = size * .45f, tint = colors.onAccent) }
    }
}

/** While something sounds or is paused, over the bar of below. */
@Composable
fun MiniPlayer(phone: Phone) {
    val n = phone.music.now
    var last by remember { mutableStateOf<Sounds?>(null) }
    if (n != null) last = n
    AnimatedVisibility(n != null, enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
        val s = last ?: return@AnimatedVisibility
        val shape = RoundedCornerShape(14.dp)
        Column(Modifier.padding(10.dp, 4.dp, 10.dp, 6.dp).fillMaxWidth().clip(shape).background(colors.raised).border(1.dp, colors.line, shape).clickable(role = Role.Button) { phone.go(Place.Player) }) {
            Row(Modifier.padding(8.dp, 7.dp, 4.dp, 7.dp), verticalAlignment = Alignment.CenterVertically) {
                CoverPic(phone, s.track?.small, 40.dp, s.art)
                Column(Modifier.weight(1f).padding(horizontal = 11.dp)) {
                    Text(s.title, color = colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelLarge)
                    Text(s.by, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                }
                IconBtn(if (s.on) "pause" else "play", tr(if (s.on) "music-pause" else "music-play"), size = 44.dp) { phone.music.toggle() }
                IconBtn("skip-forward", tr("music-next"), enabled = s.next, size = 44.dp) { phone.music.skip(true) }
            }
            if (s.ms > 0) Box(Modifier.fillMaxWidth().height(2.dp).background(colors.line)) { Box(Modifier.fillMaxWidth((s.atMs.toFloat() / s.ms).coerceIn(0f, 1f)).height(2.dp).background(colors.accent)) }
        }
    }
}

/** What sounds, for Home. */
@Composable
internal fun MusicPart(phone: Phone, name: String) {
    Heading(name)
    val m = phone.music
    val n = m.now
    if (n == null) Card {
        if (m.state?.connected == true) Item(tr("music-title"), tr("music-silence"), { phone.go(Place.Music) }, lead = { Lead("music") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
        else Item(tr("music-connect"), tr("music-connect-text"), { phone.go(Place.MusicSetup) }, lead = { Lead("music") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
    } else Card {
        Column(Modifier.clickable { phone.go(Place.Player) }.padding(14.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                CoverPic(phone, n.track?.small, 56.dp, n.art)
                Column(Modifier.weight(1f).padding(start = 13.dp)) {
                    Text(n.title, color = colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                    Text(n.by, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                }
            }
            Along(n) { m.seek(it) }
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
                IconBtn("skip-back", tr("music-previous"), enabled = n.previous) { m.skip(false) }
                PlayBtn(n.on, 46.dp) { m.toggle() }
                IconBtn("skip-forward", tr("music-next"), enabled = n.next) { m.skip(true) }
            }
        }
    }
}

/** Where the song is, moved with the finger. */
@Composable
private fun Along(n: Sounds, onSeek: (Long) -> Unit) {
    var held by remember { mutableFloatStateOf(-1f) }
    val at = if (held >= 0) (held * n.ms).toLong() else n.atMs
    val small = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum")
    if (n.ms <= 0) { Text(songClock(at), Modifier.padding(vertical = 8.dp), colors.muted, style = small); return }
    Column(Modifier.padding(top = 4.dp)) {
        Bar(at.toFloat() / n.ms, n.seek, { held = it }) { if (held >= 0) onSeek((held * n.ms).toLong()); held = -1f }
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) { Text(songClock(at), color = colors.muted, style = small); Text(songClock(n.ms), color = colors.muted, style = small) }
    }
}

@Composable
private fun Bar(v: Float, enabled: Boolean, onMove: (Float) -> Unit, onDone: () -> Unit) = Slider(
    v.coerceIn(0f, 1f), onMove, Modifier.fillMaxWidth().height(30.dp), enabled, onValueChangeFinished = onDone,
    colors = SliderDefaults.colors(thumbColor = colors.accent, activeTrackColor = colors.accent, inactiveTrackColor = colors.chip, disabledThumbColor = colors.faint, disabledActiveTrackColor = colors.faint, disabledInactiveTrackColor = colors.chip),
)

/** The whole screen for what sounds, with its words and what comes after. */
@Composable
fun PlayerScreen(phone: Phone) {
    val m = phone.music
    var side by rememberSaveable { mutableIntStateOf(0) }
    var places by remember { mutableStateOf(false) }
    var song by remember { mutableStateOf<MusicTrack?>(null) }
    DisposableEffect(Unit) { m.seen = true; m.wantWords(); m.wantQueue(); onDispose { m.seen = false } }
    val n = m.now
    Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("chevron-down", tr("music-fold")) { phone.goBack() }
            Spacer(Modifier.weight(1f))
            if (m.state?.connected == true) IconBtn("music", tr("music-title")) { phone.go(Place.Music) }
            n?.track?.let { t -> IconBtn("ellipsis", tr("mobile-more")) { song = t } }
        }
        if (n == null) { Said(tr("music-silence")); return@Column }
        LazyColumn(Modifier.weight(1f).padding(horizontal = 22.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            item {
                Box(Modifier.fillMaxWidth(if (side == 0) .82f else .42f)) { CoverPic(phone, n.track?.large, null, n.art) }
                Row(Modifier.fillMaxWidth().padding(top = 18.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(n.title, color = colors.strong, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleLarge)
                        Text(n.by, Modifier.padding(top = 2.dp), colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge)
                    }
                    n.track?.let { t -> val on = m.liked == t.uri to true; IconBtn(if (on) "heart-filled" else "heart", tr(if (on) "music-unlike" else "music-like"), on = on) { m.like(t, !on) } }
                }
                Along(n) { m.seek(it) }
                Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
                    val f = m.far.takeIf { !n.other }
                    if (f != null) IconBtn("shuffle", tr("music-shuffle"), on = f.shuffle) { m.shuffle(!f.shuffle) }
                    IconBtn("skip-back", tr("music-previous"), enabled = n.previous, size = 52.dp) { m.skip(false) }
                    PlayBtn(n.on, 62.dp) { m.toggle() }
                    IconBtn("skip-forward", tr("music-next"), enabled = n.next, size = 52.dp) { m.skip(true) }
                    if (f != null) IconBtn(if (f.repeat == MusicRepeat.ONE) "repeat-1" else "repeat", tr(when (f.repeat) { MusicRepeat.OFF -> "music-repeat-off"; MusicRepeat.ALL -> "music-repeat-all"; MusicRepeat.ONE -> "music-repeat-one" }), on = f.repeat != MusicRepeat.OFF) {
                        m.repeat(when (f.repeat) { MusicRepeat.OFF -> MusicRepeat.ALL; MusicRepeat.ALL -> MusicRepeat.ONE; MusicRepeat.ONE -> MusicRepeat.OFF })
                    }
                }
                val f = m.far
                if (!n.other && f != null) {
                    Row(Modifier.fillMaxWidth().padding(top = 8.dp).clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button) { places = true }.heightIn(min = 44.dp), Arrangement.spacedBy(9.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
                        Glyph("speaker", null, size = 16.dp, tint = colors.accentText)
                        Text(f.place.ifBlank { tr("music-places") }, color = colors.accentText, maxLines = 1, style = MaterialTheme.typography.labelLarge)
                    }
                    val names = listOf(tr("music-words"), tr("music-queue"))
                    Spacer(Modifier.height(10.dp))
                    Choose(names, side - 1) { side = if (side == it + 1) 0 else it + 1 }
                }
            }
            if (!n.other && side == 1) item { Lyrics(phone, n) }
            if (!n.other && side == 2) {
                val q = m.queue.orEmpty()
                if (q.isEmpty()) item { Said(tr("music-queue-empty")) }
                itemsIndexed(q) { _, t -> Song(phone, t, null, { m.play { playSongs(listOf(t.uri), 0u) } }) { song = t } }
            }
            item { Spacer(Modifier.height(30.dp)) }
        }
    }
    if (places) PlacesSheet(phone) { places = false }
    song?.let { SongSheet(phone, it) { song = null } }
}

@Composable
private fun Said(text: String) = Text(text, Modifier.fillMaxWidth().padding(vertical = 22.dp), colors.muted, textAlign = TextAlign.Center, style = MaterialTheme.typography.bodyMedium)

@Composable
private fun Lyrics(phone: Phone, n: Sounds) {
    val m = phone.music
    val w = m.words?.takeIf { it.uri == n.track?.uri }
    LaunchedEffect(n.track?.uri, m.state?.lyrics) { m.wantWords() }
    if (m.state?.lyrics != true) Column(horizontalAlignment = Alignment.CenterHorizontally) { Said(tr("music-words-off")); Chip(tr("music-words-show")) { m.lyrics(true) } }
    else if (w == null || !w.ready) Said(tr("music-looking"))
    else if (w.failed != null) Said(w.failed)
    else if (w.all == null) Said(tr("music-words-none"))
    else Column(Modifier.fillMaxWidth().padding(top = 14.dp)) {
        val lines = w.all.lines
        val at = if (w.all.timed) lines.indexOfLast { it.ms <= n.atMs } else -1
        val list = rememberLazyListState()
        LaunchedEffect(at) { if (at >= 0) list.animateScrollToItem((at - 3).coerceAtLeast(0)) }
        LazyColumn(Modifier.fillMaxWidth().height(300.dp), list) {
            itemsIndexed(lines) { i, l ->
                val ink by animateColorAsState(if (i == at || !w.all.timed) colors.strong else colors.faint, label = "line")
                Text(l.text.ifBlank { "♪" }, Modifier.fillMaxWidth().then(if (w.all.timed) Modifier.clickable { m.seek(l.ms) } else Modifier).padding(vertical = 6.dp), ink, style = MaterialTheme.typography.titleMedium.copy(fontWeight = if (i == at) FontWeight.SemiBold else FontWeight.Medium))
            }
        }
        Text(tr("music-words-from"), Modifier.padding(top = 10.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun PlacesSheet(phone: Phone, onClose: () -> Unit) = Sheet(onClose) {
    var all by remember { mutableStateOf<List<MusicPlace>?>(null) }
    var why by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(phone.noticesLooked) { why = null; phone.music.ask({ why = it }) { places() }?.let { all = it } }
    SheetTitle(tr("music-places"))
    Failed(why)
    if (all == null && why == null) Said(tr("music-looking"))
    for (d in all.orEmpty()) Item(d.name, onClick = { onClose(); phone.music.move(d.id) }, lead = { Lead(when (d.kind) { "Computer" -> "laptop"; "Smartphone", "Tablet" -> "smartphone"; else -> "speaker" }) }) { if (d.active) Glyph("check", null, size = 18.dp, tint = colors.accent) }
    if (all?.isEmpty() == true) Said(tr("mobile-music-nowhere"))
    Item(tr("mobile-music-open"), onClick = { phone.music.openSpotify() }, lead = { Lead("external-link") })
    phone.music.far?.volume?.let { v ->
        var to by remember { mutableFloatStateOf(v.toInt() / 100f) }
        Row(Modifier.padding(top = 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Glyph("volume-2", null, size = 18.dp, tint = colors.muted)
            Bar(to, true, { to = it }) { phone.music.volume((to * 100).toInt()) }
        }
    }
}

/** A song in a list: touched, it sounds; its button says what else. */
@Composable
private fun Song(phone: Phone, t: MusicTrack, number: Int?, onPlay: () -> Unit, onMore: () -> Unit) {
    val on = phone.music.far?.track?.uri == t.uri
    Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button, onClick = onPlay).heightIn(min = 56.dp).padding(start = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        if (number != null) Text("$number", Modifier.width(28.dp), if (on) colors.accentText else colors.faint, style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum")) else CoverPic(phone, t.small, 42.dp)
        Column(Modifier.weight(1f).padding(start = 12.dp)) {
            Text(t.name, color = if (on) colors.accentText else colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge)
            Text(t.artist, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
        }
        Text(songClock(t.ms), color = colors.faint, style = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum"))
        IconBtn("ellipsis", tr("mobile-more") + ": " + t.name, size = 44.dp, onClick = onMore)
    }
}

@Composable
private fun SongSheet(phone: Phone, t: MusicTrack, onClose: () -> Unit) = Sheet(onClose) {
    val m = phone.music
    var likes by remember { mutableStateOf(m.liked?.takeIf { it.first == t.uri }?.second) }
    LaunchedEffect(t.uri) { if (likes == null) likes = m.ask({}) { likes(t.uri) } }
    Row(Modifier.padding(bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        CoverPic(phone, t.small, 52.dp)
        Column(Modifier.padding(start = 13.dp)) {
            Text(t.name, color = colors.strong, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
            Text(t.artist, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
        }
    }
    val yes = likes == true
    Item(tr(if (yes) "music-unlike" else "music-like"), onClick = { onClose(); m.like(t, !yes) }, lead = { Lead(if (yes) "heart-filled" else "heart") })
    Item(tr("music-add-queue"), onClick = { onClose(); m.add(t) }, lead = { Lead("list") })
    val url = remember(t) { musicOpen(t.uri) }
    val page = phone.tabs.lastOrNull()
    if (url != null && page != null) Item(tr("music-into-page"), phone.tree.firstOrNull { it.id == page }?.title?.ifBlank { null } ?: tr("mobile-untitled"), { onClose(); phone.change { addSong(page, "${t.name} · ${t.artist}", url, java.util.UUID.randomUUID().toString()) } }, lead = { Lead("file-text") })
    if (url != null) Item(tr("music-open-spotify"), onClick = { onClose(); open(phone, url) }, lead = { Lead("external-link") })
}

// -- choosing

@Composable
fun MusicScreen(phone: Phone) {
    val m = phone.music
    var at by rememberSaveable { mutableIntStateOf(0) }
    var words by rememberSaveable { mutableStateOf("") }
    var song by remember { mutableStateOf<MusicTrack?>(null) }
    if (m.state?.connected != true || m.state?.out == true) { LaunchedEffect(Unit) { m.load() }; return MusicSetupScreen(phone) }
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("chevron-left", tr("mobile-back")) { phone.goBack() }
            Text(tr("music-title"), Modifier.weight(1f).padding(start = 4.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            IconBtn("settings", tr("mobile-settings")) { phone.go(Place.MusicSetup) }
        }
        Box(Modifier.padding(horizontal = 16.dp)) { Choose(listOf(tr("music-home"), tr("music-search"), tr("music-library")), at) { at = it } }
        Spacer(Modifier.height(10.dp))
        if (at == 1) Box(Modifier.padding(16.dp, 0.dp, 16.dp, 8.dp)) { Seek(words, tr("music-search-hint")) { words = it } }
        Crossfade(at, Modifier.weight(1f), label = "music") { when (it) { 0 -> Start(phone) { t -> song = t }; 1 -> Finding(phone, words) { t -> song = t }; else -> Library(phone) } }
        MiniPlayer(phone)
        Spacer(Modifier.navigationBarsPadding())
    }
    song?.let { SongSheet(phone, it) { song = null } }
}

/** Something asked once for the screen: `null`, it is on its way. */
@Composable
private fun <T> asked(phone: Phone, key: Any?, f: app.folio.core.Tunes.() -> T): Pair<T?, String?> {
    var got by remember(key) { mutableStateOf<Pair<T?, String?>>(null to null) }
    LaunchedEffect(key) { var why: String? = null; val r = phone.music.ask({ why = it }) { f() }; got = r to why }
    return got
}

@Composable
private fun Start(phone: Phone, onMore: (MusicTrack) -> Unit) {
    val (lists, why) = asked(phone, "lists") { library(MusicWhich.PLAYLISTS, 12u) }
    val (liked, _) = asked(phone, "liked") { liked() }
    val (recent, _) = asked(phone, "recent") { recent() }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        if (why != null) item { Failed(why) }
        else if (lists == null) item { Said(tr("music-looking")) }
        liked?.let { s -> item { Card { Item(s.name, s.count?.let { trOf("music-songs-n", "n" to it.toInt()) }, { phone.go(Place.Shelf(s)) }, lead = { Lead("heart-filled") }) { PlayBtn(false, 36.dp) { phone.music.playAll(s) } } } } }
        if (!lists.isNullOrEmpty()) item { Heading(tr("music-your-lists")); Shelves(phone, lists) }
        if (!recent.isNullOrEmpty()) {
            item { Heading(tr("music-recent")) }
            itemsIndexed(recent) { i, t -> Song(phone, t, null, { phone.music.play { playSongs(recent.map { it.uri }, i.toUInt()) } }) { onMore(t) } }
        }
        item { Spacer(Modifier.height(20.dp)) }
    }
}

@Composable
private fun Shelves(phone: Phone, all: List<MusicShelf>) = Row(Modifier.bleed(16.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(12.dp)) {
    for (s in all) Column(Modifier.width(126.dp).clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button) { phone.go(Place.Shelf(s)) }) {
        CoverPic(phone, s.small, 126.dp, round = s.kind == MusicKind.ARTIST)
        Text(s.name, Modifier.padding(top = 7.dp), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelLarge)
        Text(s.by.ifBlank { kindOf(s) }, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
    }
}

private fun kindOf(s: MusicShelf) = tr(when (s.kind) { MusicKind.SONGS, MusicKind.LIKED -> "music-list"; MusicKind.ALBUM -> "music-album"; MusicKind.ARTIST -> "music-artist" })

@Composable
private fun Finding(phone: Phone, words: String, onMore: (MusicTrack) -> Unit) {
    var found by remember { mutableStateOf<MusicFound?>(null) }
    var why by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(words) {
        why = null
        if (words.isBlank()) { found = null; return@LaunchedEffect }
        delay(350)
        phone.music.ask({ why = it }) { search(words.trim()) }?.let { found = it }
    }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        if (why != null) item { Failed(why) }
        val f = found ?: return@LazyColumn
        if (f.tracks.isEmpty() && f.artists.isEmpty() && f.albums.isEmpty() && f.lists.isEmpty()) item { Said(tr("music-nothing-found")) }
        if (f.tracks.isNotEmpty()) {
            item { Heading(tr("music-songs")) }
            itemsIndexed(f.tracks) { _, t -> Song(phone, t, null, { phone.music.play { playSongs(listOf(t.uri), 0u) } }) { onMore(t) } }
        }
        for ((name, all) in listOf("music-artists" to f.artists, "music-albums" to f.albums, "music-lists" to f.lists)) if (all.isNotEmpty()) item { Heading(tr(name)); Shelves(phone, all) }
        item { Spacer(Modifier.height(20.dp)) }
    }
}

@Composable
private fun Library(phone: Phone) {
    var which by rememberSaveable { mutableIntStateOf(0) }
    val of = listOf(MusicWhich.PLAYLISTS, MusicWhich.ALBUMS, MusicWhich.ARTISTS)[which]
    val (all, why) = asked(phone, of) { library(of, 200u) }
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        item { Row(Modifier.padding(bottom = 8.dp), Arrangement.spacedBy(7.dp)) { listOf("music-lists", "music-albums", "music-artists").forEachIndexed { i, n -> Chip(tr(n), on = which == i) { which = i } } } }
        if (why != null) item { Failed(why) } else if (all == null) item { Said(tr("music-looking")) } else if (all.isEmpty()) item { Said(tr("music-empty")) }
        itemsIndexed(all.orEmpty()) { _, s ->
            Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button) { phone.go(Place.Shelf(s)) }.padding(6.dp), verticalAlignment = Alignment.CenterVertically) {
                CoverPic(phone, s.small, 52.dp, round = s.kind == MusicKind.ARTIST)
                Column(Modifier.weight(1f).padding(start = 13.dp)) {
                    Text(s.name, color = colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge)
                    Text(listOfNotNull(s.by.ifBlank { null }, s.count?.let { trOf("music-songs-n", "n" to it.toInt()) }).joinToString(" · ").ifBlank { kindOf(s) }, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        item { Spacer(Modifier.height(20.dp)) }
    }
}

/** A list, an album or an artist, with its songs. */
@Composable
fun ShelfScreen(phone: Phone, s: MusicShelf) {
    val m = phone.music
    var songs by remember(s) { mutableStateOf(emptyList<MusicTrack>()) }
    var next by remember(s) { mutableStateOf<UInt?>(0u) }
    var asking by remember(s) { mutableStateOf(false) }
    var why by remember(s) { mutableStateOf<String?>(null) }
    var song by remember { mutableStateOf<MusicTrack?>(null) }
    val scope = rememberCoroutineScope()
    fun more() {
        val from = next ?: return
        if (asking) return
        asking = true
        scope.launch {
            val r = m.ask({ why = it }) { songs(s, from) }
            if (r != null) { songs = songs + r.tracks; next = r.next } else next = null
            asking = false
        }
    }
    LaunchedEffect(s) { more() }
    val (albums, _) = if (s.kind == MusicKind.ARTIST) asked(phone, s.uri) { albumsOf(s.uri) } else null to null
    Column(Modifier.fillMaxSize().statusBarsPadding()) {
        Row(Modifier.fillMaxWidth().height(54.dp).padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            IconBtn("chevron-left", tr("mobile-back")) { phone.goBack() }
            Spacer(Modifier.weight(1f))
            musicOpen(s.uri)?.let { u -> IconBtn("external-link", tr("music-open-spotify")) { open(phone, u) } }
        }
        LazyColumn(Modifier.weight(1f).padding(horizontal = 16.dp)) {
            item {
                Row(Modifier.padding(bottom = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    CoverPic(phone, s.large ?: s.small, 116.dp, round = s.kind == MusicKind.ARTIST, icon = if (s.kind == MusicKind.LIKED) "heart-filled" else "music")
                    Column(Modifier.weight(1f).padding(start = 16.dp)) {
                        Text(s.name, color = colors.strong, maxLines = 3, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleLarge)
                        val all = songs.takeIf { next == null }?.sumOf { it.ms }?.takeIf { it > 0 }
                        Text(listOfNotNull(s.by.ifBlank { null }, s.year.ifBlank { null }, s.count?.let { trOf("music-songs-n", "n" to it.toInt()) }, all?.let(::lasting)).joinToString(" · ").ifBlank { kindOf(s) }, Modifier.padding(top = 3.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
                        Row(Modifier.padding(top = 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                            PlayBtn(false, 46.dp) { m.playAll(s) }
                            IconBtn("shuffle", tr("music-shuffle"), on = m.far?.shuffle == true) { m.shuffle(m.far?.shuffle != true) }
                        }
                    }
                }
            }
            if (why != null) item { Failed(why) } else if (songs.isEmpty()) item { Said(tr(if (asking || next != null) "music-looking" else "music-empty")) }
            itemsIndexed(songs) { i, t ->
                if (i >= songs.size - 12) LaunchedEffect(songs.size) { more() }
                Song(phone, t, if (s.kind == MusicKind.ALBUM) i + 1 else null, { m.play { playFrom(s, songs.map { it.uri }, i.toUInt()) } }) { song = t }
            }
            if (!albums.isNullOrEmpty()) item { Heading(tr("music-albums")); Shelves(phone, albums) }
            item { Spacer(Modifier.height(20.dp)) }
        }
        MiniPlayer(phone)
        Spacer(Modifier.navigationBarsPadding())
    }
    song?.let { SongSheet(phone, it) { song = null } }
}

// -- connecting

@Composable
fun MusicSetupScreen(phone: Phone) {
    val m = phone.music
    val scope = rememberCoroutineScope()
    var signing by remember { mutableStateOf<MusicSign?>(null) }
    var failed by remember { mutableStateOf<String?>(null) }
    var id by rememberSaveable { mutableStateOf("") }
    var leaving by remember { mutableStateOf(false) }
    var allowing by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { m.load() }
    DisposableEffect(Unit) { onDispose { signing?.stop() } }
    fun enter(client: String) {
        failed = null
        scope.launch {
            val s = m.ask({ failed = it }) { signIn(client) } ?: return@launch
            signing = s
            open(phone, s.address())
            val ok = m.ask({ failed = it }) { s.finish() }
            signing = null
            if (ok == true) { m.entered(); phone.go(Place.Music) }
        }
    }
    Screen("Spotify", phone::goBack) {
        val s = m.state ?: return@Screen
        if (s.connected) {
            Card {
                Item(s.name.ifBlank { "Spotify" }, if (s.out) tr("music-signed-out") else null, if (s.out) null else { { phone.go(Place.Music) } }, lead = { Lead("music") }) { Glyph(if (s.out) "triangle-alert" else "circle-check", null, size = 16.dp, tint = if (s.out) colors.warning else colors.accent) }
                if (s.out) Column(Modifier.padding(14.dp, 0.dp, 14.dp, 14.dp)) { Btn(tr("music-sign-in"), busy = signing != null) { s.client?.let(::enter) }; Failed(failed) }
                Divide()
                Item(tr("music-disconnect"), onClick = { leaving = true }, danger = true, lead = { Lead("unlink") })
            }
        } else {
            Text(tr("music-premium") + " " + tr("mobile-music-step-tip"), Modifier.padding(horizontal = 4.dp, vertical = 6.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
            Step(1, tr("music-step-app")) {
                Text(tr("music-step-app-text"), color = colors.second, style = MaterialTheme.typography.bodyMedium)
                val copied = tr("music-copied")
                Row(Modifier.padding(vertical = 10.dp).fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(colors.sunken).clickable(role = Role.Button) {
                    phone.getApplication<android.app.Application>().getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText("Folio", s.redirect))
                    phone.notice = copied
                }.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(s.redirect, Modifier.weight(1f), colors.text, style = MaterialTheme.typography.bodyMedium)
                    Glyph("copy", tr("mobile-copy"), size = 16.dp, tint = colors.muted)
                }
                Btn(tr("music-step-open"), primary = false, icon = "external-link") { open(phone, "https://developer.spotify.com/dashboard") }
            }
            Step(2, tr("music-step-id")) { Field(id, tr("music-client-hint"), code = true) { id = it; failed = null } }
            Step(3, tr("music-step-in")) {
                Text(tr("music-step-in-text"), Modifier.padding(bottom = 10.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
                Btn(tr(if (signing != null) "music-sign-waiting" else "music-sign-in"), busy = signing != null, enabled = id.isNotBlank()) { enter(id) }
                if (signing != null) TextBtn(tr("mobile-cancel")) { signing?.stop() }
                Failed(failed)
            }
        }
        Spacer(Modifier.height(18.dp))
        Card { Switch(tr("music-words"), tr("music-words-where"), s.lyrics) { m.lyrics(it) } }
        Heading(tr("music-others-title"))
        Card {
            Switch(tr("mobile-music-others"), null, s.others) { on -> m.others(on); if (on && !m.allowed) allowing = true }
            if (s.others && remember(phone.noticesLooked, s.others) { !m.allowed }) { Divide(14.dp); Item(tr("mobile-music-allow"), onClick = { allowing = true }, lead = { Lead("triangle-alert") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) } }
        }
        Text(tr("mobile-music-others-text"), Modifier.padding(6.dp, 8.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
        Spacer(Modifier.height(30.dp))
    }
    LaunchedEffect(allowing) {
        if (!allowing) return@LaunchedEffect
        allowing = false
        runCatching { phone.getApplication<android.app.Application>().startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }
    if (leaving) Sheet({ leaving = false }) { Sure(tr("music-disconnect-ask"), tr("music-disconnect-text"), tr("music-disconnect"), { leaving = false }) { leaving = false; m.leave() } }
}

@Composable
private fun Step(n: Int, title: String, body: @Composable () -> Unit) = Box(Modifier.padding(top = 10.dp)) { Card {
    Column(Modifier.padding(14.dp)) {
        Row(Modifier.padding(bottom = 10.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Box(Modifier.size(24.dp).clip(CircleShape).background(colors.accentSoft), Alignment.Center) { Text("$n", color = colors.accentText, style = MaterialTheme.typography.labelMedium) }
            Text(title, color = colors.strong, style = MaterialTheme.typography.titleSmall)
        }
        body()
    }
} }
