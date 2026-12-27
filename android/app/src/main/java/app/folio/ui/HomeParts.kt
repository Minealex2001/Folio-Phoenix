package app.folio.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.folio.Phone
import app.folio.Place
import app.folio.core.City
import app.folio.core.HomeSeen
import app.folio.core.HomeThing
import app.folio.core.WeatherNow
import app.folio.core.clockLook
import app.folio.core.clockSaid
import app.folio.core.clockSet
import app.folio.core.homeNews
import app.folio.core.homeNewsPage
import app.folio.core.homePieces
import app.folio.core.homeTip
import app.folio.core.tr
import app.folio.core.weatherChoice
import app.folio.core.weatherCities
import app.folio.core.weatherSet
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.format.TextStyle
import java.util.TimeZone

private val PARTS = mapOf(
    "today" to "circle-check", "next" to "clock", "calendar" to "calendar", "capture" to "plus", "writing" to "pencil", "favorites" to "star", "roots" to "file-text", "search" to "search",
    "clock" to "clock", "notebook" to "book-open", "news" to "sparkles", "tip" to "zap", "shortcuts" to "layout-grid", "quill" to "quill", "cloud" to "cloud", "links" to "link", "music" to "music", "repeats" to "repeat",
    "bookmarks" to "link", "databases" to "table", "activity" to "history", "weather" to "cloud-sun",
)

@Composable
private fun Quiet(text: String) = Card { Text(text, Modifier.padding(16.dp), colors.faint, style = MaterialTheme.typography.bodyMedium) }

/** Rows with a line between them, or [none]. */
@Composable
private fun <T> Rows(name: String, all: List<T>, none: String, row: @Composable (T) -> Unit) {
    Heading(name)
    if (all.isEmpty()) Quiet(none) else Card { all.forEachIndexed { i, x -> if (i > 0) Divide(); row(x) } }
}

/** One of the parts of Home. What a phone does not have says nothing. */
@Composable
fun HomePart(phone: Phone, part: String, name: String, seen: HomeSeen?) {
    val today = LocalDate.now().toString()
    @Composable fun things(icon: String, all: List<HomeThing>?, none: String) { Rows(name, all ?: return, none) { t ->
        Item(t.title.ifBlank { tr("mobile-untitled") }, t.sub.ifBlank { null }, { t.url?.let { open(phone, it) } ?: run { phone.seek = t.block; phone.go(Place.Page(t.page)) } }, lead = { Lead(icon) })
    } }
    when (part) {
        "today" -> {
            val open = phone.open.filter { it.due != null && it.due!!.take(10) <= today }
            val done = phone.done.filter { it.due?.take(10) == today && open.none { o -> o.block == it.block } }
            val all = open + done
            Heading(name, if (all.isEmpty()) null else trOf("mobile-today-count", "done" to done.size, "all" to all.size))
            if (all.isEmpty()) Quiet(tr("mobile-today-none")) else Card { all.take(8).forEachIndexed { i, t -> if (i > 0) Divide(); TaskRow(phone, t) } }
        }
        "next" -> {
            val soon = phone.soon
            val to = LocalDate.now().plusDays(7).toString()
            val more = phone.events.filter { it.key != soon?.key && it.lastDay >= today && it.day <= to && (it.allDay || soon == null || it.day > soon.day || it.day == soon.day && it.minute >= soon.minute) }.sortedWith(compareBy({ it.day }, { it.minute })).take(3)
            if (soon == null && more.isEmpty()) return
            Heading(if (more.isEmpty()) tr("mobile-next-event") else name)
            soon?.let { NextEvent(phone, it) }
            if (soon != null && more.isNotEmpty()) Spacer(Modifier.height(8.dp))
            if (more.isNotEmpty()) Card {
                more.forEachIndexed { i, e ->
                    if (i > 0) Divide()
                    Item(e.title.ifBlank { tr("cal-alarms-event-untitled") }, (if (e.day == e.lastDay && e.day != today) dayText(e.day) + " " else "") + spanText(e), { phone.see(LocalDate.parse(maxOf(e.day, today))); phone.section = 2 },
                        lead = { Box(Modifier.size(4.dp, 26.dp).clip(RoundedCornerShape(2.dp)).background(colorOf(e.color))); Spacer(Modifier.width(13.dp)) })
                }
            }
        }
        "writing" -> {
            Heading(name)
            if (phone.recent.isEmpty()) Quiet(tr("mobile-recent-none"))
            else Row((if (LocalShape.current == Shape.Phone) Modifier.bleed(16.dp) else Modifier).horizontalScroll(rememberScrollState()).padding(horizontal = if (LocalShape.current == Shape.Phone) 16.dp else 0.dp), Arrangement.spacedBy(10.dp)) {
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
        "calendar" -> {
            Heading(monthText(phone.day))
            Card {
                val first = remember { firstDay() }
                Spacer(Modifier.height(10.dp))
                Weekdays(first)
                Month(phone, first, marks(phone)) { phone.see(it); phone.section = 2 }
                Spacer(Modifier.height(6.dp))
            }
        }
        "capture" -> if (phone.writes) {
            Heading(name)
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
                Chip(tr("shell-home-task-note"), "circle-check") { phone.catching = true }
                Chip(tr("shell-home-capture-note"), "file-plus") { phone.newPage(null) }
                Chip(tr("shell-home-capture-event"), "calendar") { phone.section = 2; phone.making = true }
            }
        }
        "favorites" -> Rows(name, phone.favorites, tr("shell-home-favorites-none")) { p -> Item(p.title.ifBlank { tr("mobile-untitled") }, onClick = { phone.go(Place.Page(p.id)) }, lead = { PageIcon(p.icon, 19.dp, p.folder); Spacer(Modifier.width(7.dp)) }) }
        "roots" -> {
            // With sections, those are the ones of the first level.
            val all = phone.tree.filter { it.depth == 0u }.take(8)
            if (all.isEmpty()) return
            Heading(name)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (p in all) {
                    val shape = RoundedCornerShape(12.dp)
                    Row(Modifier.clip(shape).background(colors.surface).border(1.dp, colors.line, shape).clickable { phone.go(Place.Page(p.id)) }.heightIn(min = 44.dp).padding(start = 8.dp, end = 13.dp), verticalAlignment = Alignment.CenterVertically) {
                        PageIcon(p.icon, 18.dp, p.folder)
                        Text(p.title.ifBlank { tr("mobile-untitled") }, Modifier.padding(start = 5.dp), colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
                    }
                }
            }
        }
        "search" -> {
            val shape = RoundedCornerShape(14.dp)
            Row(Modifier.padding(top = 18.dp).fillMaxWidth().height(48.dp).clip(shape).background(colors.surface).border(1.dp, colors.lineStrong, shape).clickable(role = Role.Button) { phone.palette = true }.padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                Glyph("search", null, size = 18.dp, tint = colors.muted)
                Text(tr("shell-home-search-notebook"), Modifier.padding(start = 11.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
            }
        }
        "clock" -> Clock(phone)
        "weather" -> Weather(phone, name)
        "notebook" -> {
            val lines = seen?.notebook ?: return
            Heading(remember(phone.notebook) { phone.notebook?.name().orEmpty() })
            Card { Column(Modifier.padding(15.dp, 13.dp), Arrangement.spacedBy(9.dp)) { for ((icon, words) in lines) Fact(icon, words) } }
        }
        "news" -> {
            val said = remember { homeNews() }
            Heading(said.first())
            Card {
                Column(Modifier.padding(15.dp, 13.dp), Arrangement.spacedBy(9.dp)) {
                    for (s in said.drop(1)) Row {
                        Box(Modifier.padding(top = 8.dp, end = 11.dp).size(5.dp).clip(CircleShape).background(colors.accent))
                        Text(s, color = colors.text, style = MaterialTheme.typography.bodyMedium)
                    }
                }
                Divide(0.dp)
                Item(tr("shell-home-news-all"), onClick = { open(phone, homeNewsPage()) }) { Glyph("external-link", null, size = 16.dp, tint = colors.faint) }
            }
        }
        "tip" -> { Heading(name); Card { Text(remember(today) { homeTip(LocalDate.now().toEpochDay()) }, Modifier.padding(15.dp, 13.dp), colors.text, style = MaterialTheme.typography.bodyMedium) } }
        "shortcuts" -> {
            Heading(name)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Chip(tr("shell-home-go-graph"), "share-2") { phone.go(Place.Graph) }
                if (phone.writes) {
                    Chip(tr("shell-home-go-templates"), "layout-grid") { phone.stencils = true }
                    Import(phone) { Chip(tr("shell-home-go-import"), "upload", onClick = it) }
                }
                if (phone.email != null) Chip(tr("shell-home-go-sync"), "refresh-cw") { phone.call({}, { syncNow() }) }
                if (phone.secret) Chip(tr("shell-home-go-lock"), "lock") { phone.shut() }
                Chip(tr("shell-home-go-settings"), "settings") { phone.go(Place.Settings) }
            }
        }
        "quill" -> {
            if (phone.quill.now == null) return
            Heading(name)
            Card {
                for (q in listOf(tr("shell-home-quill-tasks"), tr("shell-home-quill-week"), tr("shell-home-quill-notes"))) { Item(q, onClick = { phone.quill.show(q, true) }, lead = { Lead("quill") }); Divide() }
                Item(tr("shell-home-quill-open"), onClick = { phone.quill.show() }, lead = { Lead("message-square") })
            }
        }
        "cloud" -> {
            Heading(name)
            val who = phone.email
            Card {
                if (who == null) Item(tr("shell-home-cloud-in"), tr("shell-home-cloud-why"), { phone.go(Place.SignIn) }, lead = { Lead("log-in") })
                else {
                    Item(who, phone.sync.text.ifEmpty { null }, { phone.go(Place.Cloud) }, lead = { Lead("cloud") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
                    for (x in phone.clashes.take(3)) { Divide(); Item(x.title, tr("shell-home-cloud-conflict"), { phone.seek = x.block; phone.go(Place.Page(x.page)) }, lead = { Lead("triangle-alert") }) }
                }
            }
        }
        "links" -> {
            Heading(name)
            val all = phone.desk.links?.conns.orEmpty()
            if (all.isEmpty()) Row { Chip(tr("shell-home-links-connect"), "link") { phone.go(Place.Links) } }
            else Card { all.forEachIndexed { i, c -> if (i > 0) Divide(); Item(c.service, c.name.ifBlank { null }, { phone.go(Place.Links) }, lead = { Lead("link") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) } } }
        }
        "music" -> MusicPart(phone, name)
        "repeats" -> things("repeat", seen?.repeats, tr("shell-home-repeats-none"))
        "bookmarks" -> things("link", seen?.bookmarks, tr("shell-home-bookmarks-none"))
        "databases" -> things("table", seen?.databases, tr("shell-home-databases-none"))
        "activity" -> Rows(name, seen?.did ?: return, tr("shell-home-activity-none")) { d -> Item(d.title.ifBlank { tr("mobile-untitled") }, "${d.what} · ${ago(d.atMs)}", d.page?.let { p -> { phone.go(Place.Page(p)) } }, lead = { Lead(d.icon) }) }
    }
}

@Composable
private fun Import(phone: Phone, button: @Composable (() -> Unit) -> Unit) {
    var on by remember { mutableStateOf(false) }
    if (on) ImportSheet(phone) { on = false }
    button { on = true }
}

@Composable
private fun Fact(icon: String, words: String) = Row(verticalAlignment = Alignment.CenterVertically) {
    Glyph(icon, null, size = 16.dp, tint = colors.muted)
    Text(words, Modifier.padding(start = 10.dp), colors.text, style = MaterialTheme.typography.bodyMedium)
}

private fun offset() = TimeZone.getDefault().getOffset(System.currentTimeMillis()).toLong()

@Composable
private fun Clock(phone: Phone) {
    val look = phone.likes.clock
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    val here = LocalLifecycleOwner.current
    LaunchedEffect(look) {
        val every = if (clockLook(look).seconds) 1_000L else 60_000L
        here.repeatOnLifecycle(Lifecycle.State.RESUMED) { while (true) { now = System.currentTimeMillis(); delay(every + 20 - now % every) } }
    }
    val s = remember(look, now) { clockSaid(look, now, offset()) }
    Column(Modifier.padding(top = 18.dp).fillMaxWidth()) {
        Row(verticalAlignment = Alignment.Bottom) {
            Text(s.time, color = colors.strong, style = MaterialTheme.typography.displaySmall.copy(fontFamily = serif))
            if (s.half.isNotEmpty()) Text(s.half, Modifier.padding(start = 6.dp, bottom = 5.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
        }
        Text(longDay(LocalDate.now()), color = colors.muted, style = MaterialTheme.typography.bodyMedium)
        s.zone?.let { Text(it, color = colors.faint, style = MaterialTheme.typography.bodySmall) }
    }
}

/** The weather of the city that was chosen. It is asked only while Home is there. */
@Composable
private fun Weather(phone: Phone, name: String) {
    val said = phone.likes.weather
    val choice = remember(said) { weatherChoice(said) }
    var picking by remember { mutableStateOf(false) }
    var now by remember(said) { mutableStateOf<WeatherNow?>(null) }
    var failed by remember(said) { mutableStateOf(false) }
    var again by remember { mutableIntStateOf(0) }
    val here = LocalLifecycleOwner.current
    LaunchedEffect(said, again) {
        if (choice.city != null) here.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (true) {
                val r = withContext(Dispatchers.IO) { runCatching { phone.core.weather(said, System.currentTimeMillis(), offset()) }.getOrNull() }
                now = r?.now
                failed = r?.now == null
                delay(r?.waitMs ?: 600_000)
            }
        }
    }
    if (picking) CitySheet(phone) { picking = false }
    Heading(choice.city ?: name)
    Card {
        val w = now
        if (choice.city == null) Item(tr("weather-city"), onClick = { picking = true }, lead = { Lead("map-pin") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
        else if (w == null) Row(Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(start = 15.dp, end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(tr(if (failed) "weather-failed" else "common-loading"), Modifier.weight(1f), colors.faint, style = MaterialTheme.typography.bodyMedium)
            if (failed) TextBtn(tr("common-retry")) { failed = false; again++ }
        } else Column(Modifier.padding(start = 15.dp, top = 8.dp, end = 6.dp, bottom = 12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Glyph(w.icon, null, size = 34.dp, tint = colors.accent)
                Text(w.degrees, Modifier.padding(horizontal = 12.dp), colors.strong, style = MaterialTheme.typography.displaySmall.copy(fontFamily = serif))
                Text(w.sky, Modifier.weight(1f), colors.text, style = MaterialTheme.typography.titleSmall)
                IconBtn("pencil", tr("weather-change")) { picking = true }
            }
            FlowRow(Modifier.padding(top = 4.dp), Arrangement.spacedBy(16.dp), Arrangement.spacedBy(4.dp)) {
                w.range?.let { Text(it, color = colors.text, style = MaterialTheme.typography.bodyMedium) }
                Fact("wind", w.wind)
                w.rain?.let { Fact("droplet", it) }
            }
            Row(Modifier.fillMaxWidth().padding(top = 12.dp, end = 9.dp), Arrangement.SpaceBetween) {
                for (d in w.days) Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(5.dp)) {
                    Text(LocalDate.parse(d.day).dayOfWeek.getDisplayName(TextStyle.SHORT, tongue()), color = colors.faint, style = MaterialTheme.typography.labelSmall)
                    Glyph(d.icon, null, size = 19.dp, tint = colors.text)
                    Text(d.high, color = colors.strong, style = MaterialTheme.typography.labelMedium)
                    Text(d.low, color = colors.faint, style = MaterialTheme.typography.labelMedium)
                }
            }
            Text(w.credit, Modifier.padding(top = 10.dp).clickable { open(phone, w.creditUrl) }, colors.faint, style = MaterialTheme.typography.labelSmall)
        }
    }
}

@Composable
private fun CitySheet(phone: Phone, onClose: () -> Unit) {
    var text by remember { mutableStateOf("") }
    var hits by remember { mutableStateOf<List<City>>(emptyList()) }
    var none by remember { mutableStateOf(false) }
    val likes = phone.likes
    val hot = remember(likes.weather) { weatherChoice(likes.weather).fahrenheit }
    LaunchedEffect(text) {
        delay(120)
        hits = withContext(Dispatchers.IO) { weatherCities(text) }
        none = hits.isEmpty() && text.trim().length > 1
    }
    Sheet(onClose) {
        SheetTitle(tr("shell-home-part-weather"), null)
        Seek(text, tr("weather-city"), focus = true) { text = it }
        for (c in hits) Item(c.name, c.sub, { likes.weather(weatherSet(likes.weather, c.place, hot)); onClose() }, lead = { Lead("map-pin") })
        if (none) Text(tr("weather-none"), Modifier.padding(14.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
        Spacer(Modifier.height(12.dp))
        Choose(listOf("°C", "°F"), if (hot) 1 else 0) { likes.weather(weatherSet(likes.weather, null, it == 1)) }
    }
}

/** «Personalizar Inicio»: its head, its parts and their order. */
@Composable
fun ArrangeScreen(phone: Phone) {
    val likes = phone.likes
    val c = androidx.compose.ui.platform.LocalContext.current
    val scope = rememberCoroutineScope()
    val lost = tr("shell-home-image-cannot-open")
    val pick = photo { bytes, _ ->
        scope.launch {
            // Its name is another each time: whoever draws it knows that it changed.
            val f = withContext(Dispatchers.IO) { keepPicture(File(c.filesDir, "home"), bytes) }
            if (f == null) phone.notice = lost else { likes.framing(.5f); likes.picture(f.path) }
        }
    }
    fun back() { likes.picture(""); scope.launch(Dispatchers.IO) { File(c.filesDir, "home").listFiles()?.forEach { it.delete() } } }
    Screen(tr("shell-home-arrange"), phone::goBack) {
        Hero(phone, false)
        val own = likes.picture.isNotEmpty()
        if (!own) {
            Label(tr("shell-home-scene"))
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
                for ((k, name) in listOf("hills" to tr("ui-scene-hills"), "mountains" to tr("ui-scene-mountains"), "sea" to tr("ui-scene-sea"), "dunes" to tr("ui-scene-dunes"))) {
                    val on = likes.scene == k
                    Column(Modifier.weight(1f).clip(RoundedCornerShape(12.dp)).clickable(role = Role.RadioButton) { likes.scene(k) }.semantics(true) { contentDescription = name; selected = on }, horizontalAlignment = Alignment.CenterHorizontally) {
                        Landscape(k, likes.tint, Modifier.fillMaxWidth().height(54.dp).border(if (on) 2.dp else 1.dp, if (on) colors.accent else colors.line, RoundedCornerShape(12.dp)).clip(RoundedCornerShape(12.dp)), small = true)
                        Text(name, Modifier.padding(vertical = 5.dp), if (on) colors.strong else colors.faint, maxLines = 1, style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
            Label(tr("shell-home-color"))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
                for ((k, name) in listOf("accent" to tr("ui-tint-accent"), "hour" to tr("ui-tint-hour"), "forest" to tr("ui-tint-forest"), "coast" to tr("ui-tint-coast"), "ember" to tr("ui-tint-ember"), "lavender" to tr("ui-tint-lavender"))) Chip(name, null, likes.tint == k) { likes.tint(k) }
            }
        }
        Spacer(Modifier.height(16.dp))
        Card {
            if (own) {
                Label("  " + tr("shell-home-frame"))
                val say = tr("shell-home-frame")
                Slider(likes.framing, likes::framing, Modifier.padding(horizontal = 16.dp).semantics { contentDescription = say }, colors = SliderDefaults.colors(thumbColor = colors.accent, activeTrackColor = colors.accent, inactiveTrackColor = colors.chip))
                Item(tr("shell-home-image-change"), tr("mobile-home-picture-sub"), pick, lead = { Lead("image") })
                Divide()
                Item(tr("shell-home-back-to-landscape"), onClick = ::back, lead = { Lead("undo-2") })
            } else {
                Item(tr("shell-home-motion"), onClick = { likes.moving(!likes.moving) }, lead = { Lead("wind") }) { Toggle(likes.moving, tr("shell-home-motion"), likes::moving) }
                Divide()
                Item(tr("shell-home-image-own"), tr("mobile-home-picture-sub"), pick, lead = { Lead("image") })
            }
        }
        val all = remember(likes.language) { homePieces() }
        val names = all.associate { it.key to it.name }
        Heading(tr("mobile-home-parts"))
        Card {
            // Those shown first, in their order.
            val on = likes.parts.filter { it in names }
            Orders(on.map { it to true } + all.filter { it.key !in on }.map { it.key to false }, { PARTS[it] ?: "square" }, { names.getValue(it) }) { v -> likes.parts(v.filter { it.second }.map { it.first }) }
        }
        if ("clock" in likes.parts) {
            val l = remember(likes.clock) { clockLook(likes.clock) }
            Heading(tr("shell-home-part-clock"))
            Card {
                @Composable fun one(name: String, on: Boolean, f: (Boolean) -> Unit) = Item(name, onClick = { f(!on) }) { Toggle(on, name, f) }
                one(tr("shell-home-clock-twelve"), l.twelve) { likes.clock(clockSet(likes.clock, l.copy(twelve = it))) }
                Divide(14.dp)
                one(tr("shell-home-clock-seconds"), l.seconds) { likes.clock(clockSet(likes.clock, l.copy(seconds = it))) }
                Divide(14.dp)
                one(tr("shell-home-clock-zone"), l.zone) { likes.clock(clockSet(likes.clock, l.copy(zone = it))) }
            }
        }
        if (likes.partsSaid.isNotEmpty()) TextBtn(tr("shell-home-arrange-reset"), Modifier.align(Alignment.CenterHorizontally).padding(top = 12.dp)) { likes.takeParts("") }
        Spacer(Modifier.height(30.dp))
    }
}

/** A copy of it, no larger than a screen needs. The one before goes. */
private fun keepPicture(dir: File, bytes: ByteArray): File? = runCatching {
    val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
    var by = 1
    while (maxOf(o.outWidth, o.outHeight) / (by * 2) >= 1600) by *= 2
    val b = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = by })!!
    dir.mkdirs()
    val old = dir.listFiles().orEmpty()
    val f = File(dir, "${System.currentTimeMillis()}.jpg")
    f.outputStream().use { check(b.compress(Bitmap.CompressFormat.JPEG, 90, it)) }
    old.forEach { it.delete() }
    f
}.getOrNull()
