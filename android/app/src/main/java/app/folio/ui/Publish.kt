package app.folio.ui

import android.content.Intent
import android.net.Uri
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.folio.Phone
import app.folio.core.PageOut
import app.folio.core.PageWant
import app.folio.core.addressOf
import app.folio.core.isAddress
import app.folio.core.tr
import app.folio.core.trWith

@Composable
fun PagesSheets(phone: Phone) {
    val pages = phone.pages
    pages.open?.let { (id, title) -> Sheet(pages::close) { Publish(phone, id, title) } }
    pages.seen?.let { p ->
        Sheet({ pages.seen = null }) {
            Row(Modifier.padding(bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                PageIcon(p.icon, 30.dp)
                Column(Modifier.padding(start = 12.dp)) {
                    Text(p.title, color = colors.strong, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleLarge)
                    Text(listOfNotNull(p.author, trOf("cloud-pub-dup-pages", "count" to p.pages.toInt())).joinToString(" · "), color = colors.muted, style = MaterialTheme.typography.bodySmall)
                }
            }
            val name = phone.notebook?.name()
            Text(if (!p.copy) tr("cloud-pub-err-not-copied") else if (name == null) tr("cloud-pub-dup-no-notebook") else trWith("cloud-pub-dup-sub", "name", name), color = colors.second, style = MaterialTheme.typography.bodyMedium)
            Failed(pages.failed)
            Spacer(Modifier.height(18.dp))
            Btn(tr("cloud-pub-dup-go"), Modifier.fillMaxWidth(), "copy", busy = pages.busy, enabled = p.copy && name != null, onClick = pages::copy)
        }
    }
}

@Composable
private fun Publish(phone: Phone, id: String, title: String) = Column(Modifier.fillMaxWidth().imePadding().verticalScroll(rememberScrollState())) {
    val pages = phone.pages
    val all = pages.all
    val p = pages.of(id)
    SheetTitle(tr("cloud-pub-go"), title.ifBlank { tr("mobile-untitled") })
    AnimatedContent(if (all == null) 0 else if (p != null) 1 else 2, label = "publish") { at ->
        Column(Modifier.fillMaxWidth()) {
            when {
                at == 0 || all == null -> {
                    val failed = pages.failed
                    if (failed == null) return@AnimatedContent Box(Modifier.fillMaxWidth().height(140.dp), Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), colors.accent, 2.dp) }
                    Failed(failed)
                    Spacer(Modifier.height(14.dp))
                    Btn(tr("common-retry"), Modifier.fillMaxWidth(), "refresh-cw", primary = false) { pages.failed = null; pages.load() }
                }
                at == 1 && p != null -> There(phone, id, p)
                !all.allowed -> Card { Item(tr("cloud-pub-no-plan"), lead = { Lead("globe") }) }
                !all.may -> Card { Item(tr("cloud-pub-err-may-not"), lead = { Lead("globe") }) }
                else -> New(phone, id, title, all.base, all.pages.firstNotNullOfOrNull { it.want.author })
            }
        }
    }
}

/** One that is not published yet. */
@Composable
private fun New(phone: Phone, id: String, title: String, base: String, name: String?) {
    val pages = phone.pages
    var want by remember { mutableStateOf(PageWant(false, addressOf(title), false, true, true, null, false)) }
    var sure by remember { mutableStateOf(false) }
    val kids = pages.kids
    fun set(w: PageWant) { want = w; sure = false; pages.failed = null }
    @Composable fun way(open: Boolean, icon: String, name: String, sub: String) =
        Card(if (want.open == open) Modifier.border(1.5.dp, colors.accent, RoundedCornerShape(18.dp)) else Modifier) { Item(tr(name), tr(sub), { set(want.copy(open = open)) }, lead = { Lead(icon) }) { if (want.open == open) Glyph("check", null, size = 18.dp, tint = colors.accent) } }
    way(false, "link", "cloud-pub-link", "cloud-pub-link-sub")
    Spacer(Modifier.height(10.dp))
    way(true, "globe", "cloud-pub-anyone", "cloud-pub-anyone-sub")
    AnimatedVisibility(want.open) {
        Field(want.slug, base, Modifier.padding(top = 14.dp), url = true, error = !isAddress(want.slug)) { t -> set(want.copy(slug = t.lowercase().replace(' ', '-'))) }
    }
    Spacer(Modifier.height(14.dp))
    Card(Modifier.animateContentSize()) {
        if (kids > 0) { Switch(trOf("cloud-pub-kids", "count" to kids), null, want.subpages) { set(want.copy(subpages = it)) }; Divide(14.dp) }
        Common(want, name) { set(it) }
        if (want.open) { Divide(14.dp); Switch(tr("cloud-pub-find"), null, want.find) { set(want.copy(find = it)) } }
    }
    AnimatedVisibility(sure) {
        Column(Modifier.padding(top = 16.dp)) {
            Text(tr("cloud-pub-open-ask"), color = colors.strong, style = MaterialTheme.typography.titleSmall)
            Text(trOf("cloud-pub-open-ask-sub", "count" to if (want.subpages) kids + 1 else 1), color = colors.second, style = MaterialTheme.typography.bodyMedium)
        }
    }
    Failed(pages.failed)
    Spacer(Modifier.height(16.dp))
    Btn(tr("cloud-pub-go"), Modifier.fillMaxWidth(), "globe", busy = pages.busy, enabled = !want.open || isAddress(want.slug)) {
        // To everybody, only after saying so.
        if (want.open && !sure) sure = true else pages.publish(id, null, want)
    }
}

/** What both have: whether it can be copied, and the name of who publishes it. */
@Composable
private fun Common(want: PageWant, name: String?, onSet: (PageWant) -> Unit) {
    Switch(tr("cloud-pub-copy"), tr("cloud-pub-copy-sub"), want.copy) { onSet(want.copy(copy = it)) }
    Divide(14.dp)
    var shown by remember { mutableStateOf(want.author != null) }
    var typed by remember { mutableStateOf(want.author ?: name.orEmpty()) }
    fun tell() = onSet(want.copy(author = typed.trim().takeIf { shown && it.isNotEmpty() }))
    Switch(tr("cloud-pub-name"), null, shown) { shown = it; tell() }
    if (shown) Field(typed, tr("cloud-pub-name-hint"), Modifier.padding(start = 14.dp, end = 14.dp, bottom = 14.dp), onDone = ::tell) { typed = it.take(60); tell() }
}

@Composable
internal fun Switch(name: String, sub: String?, on: Boolean, onChange: (Boolean) -> Unit) = Item(name, sub, { onChange(!on) }) { Toggle(on, name, onChange) }

/** One that is. */
@Composable
private fun There(phone: Phone, id: String, p: PageOut) {
    val pages = phone.pages
    val c = LocalContext.current
    val copy = copier()
    var stopping by remember { mutableStateOf(false) }
    if (p.withdrawn) Text(tr("cloud-pub-withdrawn"), Modifier.padding(bottom = 12.dp), colors.danger, style = MaterialTheme.typography.bodyMedium)
    else {
        Card { Item(p.link.orEmpty().substringAfter("://"), lead = { Lead(if (p.want.open) "globe" else "link") }) }
        Row(Modifier.padding(vertical = 12.dp), Arrangement.spacedBy(10.dp)) {
            Btn(tr("cloud-pub-copy-link"), Modifier.weight(1.3f), "copy") { p.link?.let(copy); phone.notice = tr("cloud-share-link-copied") }
            Btn(tr("mobile-open"), Modifier.weight(1f), "external-link", primary = false) { p.link?.let { runCatching { c.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(it))) } } }
        }
        // What is chosen waits for «Actualizar»: it is a new version for whoever reads.
        var want by remember(p.want) { mutableStateOf(p.want) }
        val dirty = want.copy(auto = p.want.auto) != p.want
        Card(Modifier.animateContentSize()) {
            Switch(tr("cloud-pub-auto"), tr("cloud-pub-auto-sub"), p.want.auto) { pages.byItself(p, it) }
            Divide(14.dp)
            if (pages.kids > 0) { Switch(trOf("cloud-pub-kids", "count" to pages.kids), null, want.subpages) { want = want.copy(subpages = it) }; Divide(14.dp) }
            Common(want, null) { want = it }
            if (p.want.open) { Divide(14.dp); Switch(tr("cloud-pub-find"), null, want.find) { want = want.copy(find = it) } }
        }
        Failed(pages.failed)
        val behind = dirty || pages.same == false
        Row(Modifier.padding(top = 14.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(tr(if (behind) "cloud-pub-dirty" else if (pages.same == true) "cloud-pub-same" else "cloud-pub-live"), color = colors.strong, style = MaterialTheme.typography.bodyMedium)
                Text(ago(p.atMs).replaceFirstChar(Char::uppercase), color = colors.muted, style = MaterialTheme.typography.bodySmall)
            }
            Btn(tr("cloud-pub-update"), Modifier.width(150.dp), primary = behind, busy = pages.busy, enabled = behind) { pages.publish(id, p, want.copy(auto = p.want.auto)) }
        }
    }
    Spacer(Modifier.height(12.dp))
    AnimatedContent(stopping, label = "stop") { s ->
        if (!s) Item(tr("cloud-pub-stop"), onClick = { stopping = true }, danger = true, lead = { Lead("x") })
        else Column(Modifier.fillMaxWidth()) {
            Text(tr("cloud-pub-stop-ask"), color = colors.strong, style = MaterialTheme.typography.titleSmall)
            Text(tr("cloud-pub-stop-ask-sub"), Modifier.padding(bottom = 12.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false) { stopping = false }
                Btn(tr("cloud-pub-stop"), Modifier.weight(1f), busy = pages.busy) { pages.stop(p) }
            }
        }
    }
}

/** Everything this account has published. */
@Composable
fun PagesScreen(phone: Phone) {
    val pages = phone.pages
    var one by remember { mutableStateOf<PageOut?>(null) }
    var stopping by remember { mutableStateOf(false) }
    val copy = copier()
    LaunchedEffect(Unit) { pages.failed = null; pages.load() }
    fun name(p: PageOut) = if (p.title == null) tr("cloud-pub-somebodys") else p.title!!.ifBlank { tr("mobile-untitled") }
    one?.let { p ->
        Sheet({ one = null; stopping = false }) {
            SheetTitle(if (stopping) trWith("cloud-pub-stop-ask-name", "name", name(p)) else name(p), if (stopping) tr("cloud-pub-stop-ask-short") else p.by?.let { trWith("cloud-pub-by", "who", it) })
            if (stopping) Btn(tr("cloud-pub-stop"), Modifier.fillMaxWidth()) { pages.stop(p); one = null; stopping = false }
            else {
                p.link?.takeIf { !p.withdrawn }?.let { l -> Item(tr("cloud-pub-copy-link"), onClick = { copy(l); one = null; phone.notice = tr("cloud-share-link-copied") }, lead = { Lead("copy") }) }
                if (p.here && p.page != null) Item(tr("mobile-open"), onClick = { one = null; phone.go(app.folio.Place.Page(p.page!!)) }, lead = { Lead("file-text") })
                Item(tr("cloud-pub-stop"), onClick = { stopping = true }, danger = true, lead = { Lead("x") })
            }
        }
    }
    Screen(tr("cloud-pub-title"), phone::goBack) {
        val all = pages.all
        Failed(pages.failed)
        Spacer(Modifier.height(16.dp))
        if (all == null) return@Screen if (pages.failed == null) Box(Modifier.fillMaxWidth().height(180.dp), Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), colors.accent, 2.dp) } else Btn(tr("common-retry"), Modifier.fillMaxWidth(), "refresh-cw", primary = false) { pages.failed = null; pages.load() }
        if (all.pages.isEmpty()) return@Screen Card { Item(tr(if (all.allowed) "cloud-pub-nothing" else "cloud-pub-no-plan"), if (all.allowed) tr("cloud-pub-nothing-sub") else null, lead = { Lead("globe") }) }
        Card(Modifier.animateContentSize()) {
            all.pages.forEachIndexed { i, p ->
                if (i > 0) Divide()
                Item(name(p), listOfNotNull(tr(if (p.withdrawn) "cloud-pub-withdrawn-short" else if (p.want.open) "cloud-pub-anyone" else "cloud-pub-link"), p.by?.let { trWith("cloud-pub-by", "who", it) }).joinToString(" · "), { one = p }, lead = { Lead(if (p.want.open) "globe" else "link") }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
            }
        }
    }
}
