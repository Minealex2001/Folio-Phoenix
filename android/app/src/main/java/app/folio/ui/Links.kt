package app.folio.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.Place
import app.folio.core.KanbanCard
import app.folio.core.KanbanExt
import app.folio.core.LinkBoard
import app.folio.core.LinkConn
import app.folio.core.LinkKind
import app.folio.core.LinkPair
import app.folio.core.LinkSetup
import app.folio.core.LinkSpot
import app.folio.core.tr
import app.folio.core.trWith
import kotlinx.coroutines.launch

// Tasks of other services and notices to a channel: the same as «Integraciones» of a computer.

private fun iconOf(kind: String) = when (kind) { "github", "gitlab" -> "git-branch"; "slack", "teams", "discord" -> "bell"; else -> "layout-grid" }

@Composable
private fun Missing() = Glyph("triangle-alert", tr("connect-key-missing"), size = 16.dp, tint = colors.warning)

/** What is connected in this notebook, and what can be. */
@Composable
fun LinksScreen(phone: Phone) {
    val desk = phone.desk
    var adding by remember { mutableStateOf<LinkKind?>(null) }
    var conn by remember { mutableStateOf<LinkConn?>(null) }
    var again by remember { mutableStateOf<LinkConn?>(null) }
    var leaving by remember { mutableStateOf<LinkConn?>(null) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(phone.notebook, phone.synced.now) { desk.read() }
    Screen(tr("cal-integ-title"), phone::goBack) {
        val l = desk.links ?: return@Screen
        val pages = phone.tree.associateBy { it.id }
        Card { Item("Spotify", phone.music.state?.takeIf { it.connected }?.let { if (it.out) tr("music-signed-out") else it.name.ifBlank { null } } ?: tr("music-card"), { phone.go(Place.MusicSetup) }, lead = { ServiceLead("spotify", "music") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) } }
        Heading(tr("connect-tasks"))
        Card {
            for (c in l.conns) { Item(c.service, c.name.ifBlank { null }, { conn = c }, lead = { ServiceLead(c.kind, iconOf(c.kind)) }) { if (c.missing) Missing() else Glyph("circle-check", null, size = 16.dp, tint = colors.accent) }; Divide() }
            val all = l.kinds.filter { it.tasks }
            all.forEachIndexed { i, k -> Item(k.name, k.about, { adding = k }, lead = { ServiceLead(k.id, iconOf(k.id)) }) { Glyph("plus", null, size = 16.dp, tint = colors.faint) }; if (i < all.lastIndex) Divide() }
        }
        Heading(tr("connect-notices"))
        Card {
            for (c in l.chans) {
                Item(c.name, if (c.here) c.page?.let { pages[it]?.title?.ifBlank { null } } ?: c.scope else tr("connect-chan-elsewhere"), { phone.go(Place.LinkChan(c.id)) }, lead = { ServiceLead(c.kind, "bell") }) {
                    if (c.missing) Missing() else if (c.error != null) Glyph("circle-alert", null, size = 16.dp, tint = colors.danger)
                    Glyph("chevron-right", null, size = 16.dp, tint = colors.faint)
                }
                Divide()
            }
            val all = l.kinds.filter { !it.tasks }
            all.forEachIndexed { i, k -> Item(k.name, k.about, { adding = k }, lead = { ServiceLead(k.id, iconOf(k.id)) }) { Glyph("plus", null, size = 16.dp, tint = colors.faint) }; if (i < all.lastIndex) Divide() }
        }
        Spacer(Modifier.size(12.dp))
        Card { Item(tr("cal-connect-connect-title"), onClick = { phone.go(Place.CalLinks) }, lead = { Lead("calendar") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) } }
        Spacer(Modifier.size(30.dp))
    }
    val kinds = desk.links?.kinds.orEmpty()
    adding?.let { k -> KeySheet(phone, k, null, { adding = null }) { id -> adding = null; if (!k.tasks) phone.go(Place.LinkChan(id)) } }
    again?.let { c -> kinds.firstOrNull { it.id == c.kind }?.let { k -> KeySheet(phone, k, c, { again = null }) { again = null } } }
    conn?.let { c ->
        Sheet({ conn = null }) {
            SheetTitle(c.service, listOf(c.name, c.base).filter { it.isNotBlank() }.joinToString(" · ").ifEmpty { null })
            Item(tr("connect-put-key"), if (c.missing) tr("connect-key-missing") else null, { conn = null; again = c }, lead = { Lead("key-round") })
            Item(tr("connect-remove"), onClick = { conn = null; leaving = c }, danger = true, lead = { Lead("trash-2") })
        }
    }
    leaving?.let { c ->
        Sheet({ leaving = null }) {
            Sure(trOf("connect-quit", "name" to listOf(c.service, c.name).filter { it.isNotBlank() }.joinToString(" · ")), tr("connect-quit-tasks-stay"), tr("connect-remove"), { leaving = null }) {
                leaving = null
                scope.launch { desk.far({ phone.notice = it }) { remove(c.id) }; desk.read() }
            }
        }
    }
}

/** The key of a service or the address of a channel: tried at once. */
@Composable
private fun KeySheet(phone: Phone, k: LinkKind, was: LinkConn?, onClose: () -> Unit, id: String? = was?.id, onDone: (String) -> Unit) = Sheet(onClose) {
    val scope = rememberCoroutineScope()
    var base by remember { mutableStateOf(was?.base.orEmpty()) }
    var user by remember { mutableStateOf(was?.user.orEmpty()) }
    var secret by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    fun go() {
        if (busy) return
        busy = true
        failed = null
        scope.launch {
            val r = phone.desk.far({ failed = it }) { connect(k.id, id, base, user, secret) }
            busy = false
            if (r != null) { phone.desk.read(); phone.desk.soon(); onDone(r) }
        }
    }
    SheetTitle(k.name, k.about)
    Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState())) {
        val address: @Composable () -> Unit = { k.baseField?.let { Field(base, it, url = true, last = !k.mustAddress, onDone = ::go) { t -> base = t; failed = null }; Spacer(Modifier.size(12.dp)) } }
        if (k.mustAddress) address()
        k.userField?.let { Field(user, it, last = false) { t -> user = t; failed = null }; Spacer(Modifier.size(12.dp)) }
        Field(secret, k.secretField, secret = true, last = k.baseField == null || k.mustAddress, onDone = ::go) { secret = it; failed = null }
        Spacer(Modifier.size(12.dp))
        if (!k.mustAddress) address()
        TextBtn(tr(if (k.tasks) "connect-where-key" else "connect-where-webhook")) { scope.launch { phone.desk.far({}) { keyPage(k.id, user) }?.let { open(phone, it) } } }
        Failed(failed)
    }
    Btn(tr("connect-done"), Modifier.padding(top = 14.dp).fillMaxWidth(), busy = busy, enabled = secret.isNotBlank(), onClick = ::go)
}

/** What a channel is told, and from where. */
@Composable
fun LinkChanScreen(phone: Phone, id: String) {
    val desk = phone.desk
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var sent by remember { mutableStateOf(false) }
    var keying by remember { mutableStateOf(false) }
    var where by remember { mutableStateOf(false) }
    var picking by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    LaunchedEffect(phone.notebook, phone.synced.now, desk.turn) { desk.read() }
    val c = desk.links?.chans?.firstOrNull { it.id == id }
    fun set(f: app.folio.core.LinkDesk.() -> Unit) { scope.launch { desk.far({ phone.notice = it }, f); desk.read() } }
    Screen(c?.name.orEmpty(), phone::goBack) {
        if (c == null) return@Screen
        Card {
            Column(Modifier.padding(14.dp).animateContentSize()) {
                val say = if (!c.here) tr("connect-chan-elsewhere") else if (c.missing) tr("connect-key-missing") else c.error
                if (say != null) Text(say, Modifier.padding(bottom = 12.dp), if (c.error != null) colors.danger else colors.second, style = MaterialTheme.typography.bodyMedium)
                if (!c.here || c.missing) Btn(tr(if (c.here) "connect-put-key" else "connect-chan-from-here")) { keying = true }
                else Btn(tr(if (sent) "connect-chan-sent" else "connect-chan-test"), icon = if (sent) "check" else null, primary = false, busy = busy) {
                    busy = true
                    sent = false
                    scope.launch { val r = desk.far({ phone.notice = it }) { chanTry(id) ?: "" }; busy = false; sent = r == ""; desk.read() }
                }
            }
        }
        Heading(tr("connect-chan-what"))
        Card { c.events.forEachIndexed { i, e -> if (i > 0) Divide(14.dp); Switch(e.name, null, e.on) { on -> set { chanEvent(id, e.id, on) } } } }
        Heading(tr("connect-chan-where"))
        Card { Item(tr("connect-scope"), c.scope, { where = true }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) } }
        Spacer(Modifier.size(18.dp))
        Card { Item(tr("connect-remove"), onClick = { leaving = true }, danger = true, lead = { Lead("trash-2") }) }
        Spacer(Modifier.size(30.dp))
    }
    if (c == null) return
    if (keying) desk.links?.kinds?.firstOrNull { it.id == c.kind }?.let { k -> KeySheet(phone, k, null, { keying = false }, id) { keying = false } }
    if (where) Sheet({ where = false }) {
        SheetTitle(tr("connect-scope"))
        Item(tr("connect-scope-all"), onClick = { where = false; set { chanPage(id, null) } }) { if (c.page == null) Glyph("check", null, size = 18.dp, tint = colors.accent) }
        Item(tr("connect-panel-choose") + "…", c.scope.takeIf { c.page != null }, { where = false; picking = true }) { if (c.page != null) Glyph("check", null, size = 18.dp, tint = colors.accent) }
    }
    if (picking) PagePick(phone, tr("connect-scope"), null, { picking = false }) { p -> picking = false; set { chanPage(id, p.id) } }
    if (leaving) Sheet({ leaving = false }) {
        Sure(trOf("connect-quit", "name" to c.name), "", tr("connect-remove"), { leaving = false }) { leaving = false; scope.launch { desk.far({ phone.notice = it }) { remove(id) }; desk.read(); phone.goBack() } }
    }
}

// -- in a board

/** Where the tasks come from and when they last came: touched, they come now. */
@Composable
fun LinkPillRow(phone: Phone, page: String, board: String, onOpen: () -> Unit) {
    val desk = phone.desk
    LaunchedEffect(page, board, desk.turn, desk.links, phone.edits) { desk.pill(page, board) }
    val p = desk.pills[board]
    AnimatedVisibility(p != null) {
        val s = p ?: return@AnimatedVisibility
        Row(Modifier.padding(16.dp, 2.dp, 16.dp, 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            val ink = if (s.bad) colors.danger else colors.accentText
            val turn = if (s.running && !still()) rememberInfiniteTransition(label = "links").animateFloat(0f, 360f, infiniteRepeatable(tween(1100, easing = LinearEasing), RepeatMode.Restart), label = "turn").value else 0f
            Row(
                Modifier.clip(RoundedCornerShape(50)).background(if (s.bad) colors.danger.copy(alpha = .14f) else colors.accentSoft).clickable(enabled = s.mine && !s.running, role = Role.Button) { desk.sync(page, board) }.heightIn(min = 34.dp).padding(horizontal = 12.dp),
                Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
            ) {
                Glyph(if (s.bad) "circle-alert" else "refresh-cw", null, Modifier.rotate(turn), 14.dp, ink)
                Text(s.text, color = ink, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
            }
            s.note?.let { Text(it, Modifier.weight(1f).clickable(onClick = onOpen), colors.muted, maxLines = 2, style = MaterialTheme.typography.bodySmall) }
        }
    }
}

/** The issue of a card, and what to do when both sides changed the same. */
@Composable
internal fun CardLink(phone: Phone, c: KanbanCard, e: KanbanExt, page: String, board: String, writes: Boolean) = Column(Modifier.padding(top = 6.dp).animateContentSize()) {
    Row(Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button) { open(phone, e.url) }.heightIn(min = 32.dp).padding(end = 6.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        Glyph("external-link", null, size = 13.dp, tint = colors.faint)
        Text(e.key, color = colors.faint, maxLines = 1, style = MaterialTheme.typography.bodySmall)
    }
    val x = e.clash ?: return@Column
    val scope = rememberCoroutineScope()
    fun keep(here: Boolean) { scope.launch { phone.desk.far({ phone.notice = it }) { settle(page, board, c.block, here) }; phone.look(); phone.page?.reload(); phone.desk.turn++ } }
    Text(tr("connect-clash"), color = colors.danger, style = MaterialTheme.typography.labelMedium)
    Text(trWith("connect-clash-here", "text", x.here), Modifier.padding(top = 3.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
    Text(trOf("connect-clash-there", "name" to e.service, "text" to x.there), Modifier.padding(top = 2.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
    if (writes) Row(Modifier.padding(top = 7.dp), Arrangement.spacedBy(7.dp)) {
        Chip(tr("connect-clash-keep-here")) { keep(true) }
        Chip(e.service) { keep(false) }
    }
}

private sealed interface Load<out T> {
    data object Asking : Load<Nothing>
    data class Got<T>(val all: T) : Load<T>
    data class No(val why: String) : Load<Nothing>
}

/** «Traer tareas de…» */
@Composable
fun BringSheet(phone: Phone, page: String, board: String, onClose: () -> Unit) {
    val desk = phone.desk
    val scope = rememberCoroutineScope()
    var b by remember { mutableStateOf<LinkBoard?>(null) }
    var conn by remember { mutableStateOf<String?>(null) }
    var places by remember { mutableStateOf<Load<List<LinkSpot>>>(Load.Asking) }
    var place by remember { mutableStateOf<LinkSpot?>(null) }
    var states by remember { mutableStateOf<Load<List<LinkSpot>>>(Load.Asking) }
    var map by remember { mutableStateOf(emptyList<LinkPair>()) }
    var pulls by remember { mutableStateOf(false) }
    var create by remember { mutableStateOf(false) }
    var count by remember { mutableStateOf<UInt?>(null) }
    var round by remember { mutableStateOf(0) }
    var picking by remember { mutableStateOf(false) }
    var column by remember { mutableStateOf<LinkSpot?>(null) }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        val x = desk.far({ phone.notice = it; onClose() }) { board(page, board) } ?: return@LaunchedEffect
        x.now?.let { map = it.map; pulls = it.pulls; create = it.create; place = it.place }
        conn = x.now?.conn?.takeIf { c -> x.conns.any { it.id == c } } ?: x.conns.firstOrNull()?.id
        b = x
    }
    LaunchedEffect(conn, round) {
        val c = conn ?: return@LaunchedEffect
        if (b?.notYours == true) return@LaunchedEffect
        places = Load.Asking
        var why = ""
        val all = desk.far({ why = it }) { places(c) }
        places = if (all == null) Load.No(why) else Load.Got(all)
        if (place == null) place = all?.singleOrNull()
    }
    LaunchedEffect(conn, place, round) {
        val c = conn ?: return@LaunchedEffect
        val p = place ?: return@LaunchedEffect
        states = Load.Asking
        var why = ""
        val r = desk.far({ why = it }) { states(page, board, c, p.id, map) }
        if (r != null) map = r.map
        states = if (r == null) Load.No(why) else Load.Got(r.states)
    }
    fun setup() = place?.let { p -> conn?.let { LinkSetup(it, p, map, pulls, create) } }
    LaunchedEffect(states, map, pulls) {
        count = null
        if (states !is Load.Got || b?.now != null) return@LaunchedEffect
        setup()?.let { s -> count = desk.far({}) { count(s) } }
    }
    fun save(to: LinkSetup?) {
        busy = true
        failed = null
        scope.launch {
            val ok = desk.far({ failed = it }) { link(page, board, to); true }
            busy = false
            if (ok != true) return@launch
            onClose()
            phone.look()
            phone.page?.reload()
            desk.turn++
            if (to != null) desk.sync(page, board)
        }
    }
    val x = b
    val who = x?.conns?.firstOrNull { it.id == conn }
    Sheet(onClose) {
        SheetTitle(if (who == null) tr("connect-panel-title-none") else trOf("connect-panel-title", "name" to who.service))
        if (x == null) return@Sheet
        if (x.notYours || x.conns.isEmpty()) {
            Text(tr(if (x.notYours) "connect-panel-not-yours" else "connect-panel-connect-first"), color = colors.second, style = MaterialTheme.typography.bodyMedium)
            if (!x.notYours) Btn(tr("connect-panel-connect"), Modifier.padding(top = 16.dp).fillMaxWidth()) { onClose(); phone.go(Place.Links) }
            return@Sheet
        }
        Column(Modifier.weight(1f, false).verticalScroll(rememberScrollState()).animateContentSize()) {
            if (x.conns.size > 1) {
                Label(tr("connect-panel-conn"))
                PickOne(x.conns.map { it.name }, x.conns.indexOfFirst { it.id == conn }) { i -> if (x.conns[i].id != conn) { place = null; map = emptyList(); conn = x.conns[i].id } }
            }
            Label(who?.placeWord.orEmpty())
            when (val p = places) {
                Load.Asking -> Asking()
                is Load.No -> No(p.why) { round++ }
                is Load.Got -> if (p.all.isEmpty()) Text(tr("connect-panel-no-places"), color = colors.muted, style = MaterialTheme.typography.bodyMedium)
                else Card { Item(place?.name ?: tr("connect-panel-choose"), onClick = { picking = true }) { Glyph("chevron-down", null, size = 16.dp, tint = colors.faint) } }
            }
            if (place != null) when (val s = states) {
                Load.Asking -> Asking()
                is Load.No -> if (places !is Load.No) No(s.why) { round++ }
                is Load.Got -> {
                    Label(trOf("connect-panel-columns", "name" to who?.service.orEmpty()))
                    Card {
                        x.columns.forEachIndexed { i, c ->
                            if (i > 0) Divide(14.dp)
                            val to = map.firstOrNull { it.column == c.id }?.state
                            Item(c.name, onClick = { column = c }) {
                                Text(s.all.firstOrNull { it.id == to }?.name ?: tr("connect-panel-nothing"), Modifier.padding(end = 6.dp), if (to == null) colors.faint else colors.accentText, style = MaterialTheme.typography.bodyMedium)
                                Glyph("chevron-down", null, size = 16.dp, tint = colors.faint)
                            }
                        }
                    }
                    Spacer(Modifier.size(12.dp))
                    Card {
                        who?.pullsWord?.let { Switch(it, null, pulls) { on -> pulls = on }; Divide(14.dp) }
                        Switch(tr("connect-panel-create"), null, create) { create = it }
                    }
                }
            }
            if (x.now != null) { Spacer(Modifier.size(12.dp)); Card { Item(tr("connect-panel-off"), onClick = { save(null) }, lead = { Lead("unlink") }) } }
            Failed(failed)
        }
        val n = count
        Btn(
            if (x.now != null) tr("common-save") else if (n != null) trOf("connect-panel-bring-n", "n" to n.toInt()) else tr("connect-panel-bring"),
            Modifier.padding(top = 14.dp).fillMaxWidth(), busy = busy, enabled = place != null && states is Load.Got,
        ) { setup()?.let(::save) }
    }
    if (picking) PlaceSheet(who?.placeWord.orEmpty(), (places as? Load.Got)?.all.orEmpty(), place, { picking = false }) { picking = false; if (it.id != place?.id) { map = emptyList(); place = it } }
    column?.let { c ->
        Sheet({ column = null }) {
            SheetTitle(c.name)
            val now = map.firstOrNull { it.column == c.id }?.state
            fun set(to: String?) { map = map.filter { it.column != c.id } + listOfNotNull(to?.let { LinkPair(c.id, it) }); column = null }
            LazyColumn(Modifier.weight(1f, false)) {
                item { Item(tr("connect-panel-nothing"), onClick = { set(null) }) { if (now == null) Glyph("check", null, size = 18.dp, tint = colors.accent) } }
                items((states as? Load.Got)?.all.orEmpty(), { it.id }) { s -> Item(s.name, onClick = { set(s.id) }) { if (now == s.id) Glyph("check", null, size = 18.dp, tint = colors.accent) } }
            }
        }
    }
}

@Composable
private fun Asking() = Text(tr("connect-panel-asking"), Modifier.padding(vertical = 14.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)

@Composable
private fun No(why: String, onAgain: () -> Unit) = Row(verticalAlignment = Alignment.CenterVertically) {
    Text(why, Modifier.weight(1f), colors.danger, style = MaterialTheme.typography.bodyMedium)
    TextBtn(tr("connect-retry"), onClick = onAgain)
}

@Composable
private fun PlaceSheet(title: String, all: List<LinkSpot>, now: LinkSpot?, onClose: () -> Unit, onPick: (LinkSpot) -> Unit) = Sheet(onClose) {
    var q by remember { mutableStateOf("") }
    SheetTitle(title)
    if (all.size > 8) { Seek(q, tr("connect-panel-search")) { q = it }; Spacer(Modifier.size(8.dp)) }
    val shown = all.filter { q.isBlank() || it.name.contains(q.trim(), true) }
    LazyColumn(Modifier.weight(1f, false)) {
        if (shown.isEmpty()) item { Text(tr("connect-panel-none-found"), Modifier.padding(14.dp), colors.faint, style = MaterialTheme.typography.bodyMedium) }
        items(shown, { it.id }) { p -> Item(p.name, onClick = { onPick(p) }) { if (p.id == now?.id) Glyph("check", null, size = 18.dp, tint = colors.accent) } }
    }
}
