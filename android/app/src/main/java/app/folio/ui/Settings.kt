package app.folio.ui

import android.content.Intent
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import app.folio.Phone
import app.folio.Place
import app.folio.certificate
import app.folio.core.Leaving
import app.folio.core.Trashed
import app.folio.core.tr
import app.folio.core.trOf
import app.folio.said

@Composable
fun SettingsScreen(phone: Phone) {
    var importing by remember { mutableStateOf(false) }
    if (importing) ImportSheet(phone) { importing = false }
    var exporting by remember { mutableStateOf(false) }
    if (exporting) ExportSheet(phone, null) { exporting = false }
    var leaving by remember { mutableStateOf(false) }
    if (leaving) Leave(phone) { leaving = false }
    val likes = phone.likes
    val more: @Composable () -> Unit = { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) }
    val parts = listOf<Triple<String, String, @Composable () -> Unit>>(
        Triple("user", tr("mobile-account"), {
            Heading(tr("mobile-account"))
            Card {
                val who = phone.email
                if (who == null) Item(tr("mobile-welcome-in"), onClick = { phone.go(Place.SignIn) }, lead = { Lead("log-in") })
                else {
                    Item(who, phone.sync.text.ifEmpty { null }, { phone.go(Place.Cloud) }, lead = { Lead("user") }) { more() }
                    for (x in phone.clashes) { Divide(); Item(x.title, x.pageTitle, { phone.seek = x.block; phone.go(Place.Page(x.page)) }, lead = { Lead("triangle-alert") }) { more() } }
                    var code by remember { mutableStateOf<String?>(null) }
                    code?.let { MyCode(it) { code = null } }
                    Divide()
                    Item(tr("cloud-share-code"), tr("cloud-share-code-sub"), { phone.call(f = { myCode() }, then = { code = it }) }, lead = { Lead("shield-check") }) { more() }
                    Divide()
                    Item(tr("cloud-team-page"), onClick = { phone.go(Place.Crews) }, lead = { Lead("users") }) { more() }
                    Divide()
                    Item(tr("cloud-pub-title"), onClick = { phone.go(Place.Published) }, lead = { Lead("globe") }) { more() }
                    Divide()
                    LaunchedEffect(who) { phone.synced.load() }
                    val s = phone.synced.now
                    Item(tr("mobile-synced"), when { s == null -> null; !s.on -> tr("mobile-synced-off"); s.clashes.isNotEmpty() -> tr("cloud-prefs-clash-title"); else -> s.text }, { phone.go(Place.Synced) }, lead = { Lead("sliders-horizontal") }) { more() }
                    Divide()
                    var keys by remember { mutableStateOf(false) }
                    if (keys) PasskeysSheet(phone) { keys = false }
                    val c = LocalContext.current
                    LaunchedEffect(who) { certificate(c)?.let { mark -> phone.call({}, { passkeysWork(null, c.packageName, mark) }) { phone.passkeys = it } } }
                    if (phone.passkeys) { Item(tr("mobile-passkeys"), tr("mobile-passkeys-sub"), { keys = true }, lead = { Lead("fingerprint") }) { more() }; Divide() }
                    Item(tr("mobile-sign-out"), tr("mobile-sign-out-sub"), { phone.signOut() }, lead = { Lead("log-out") })
                    Divide()
                    Item(tr("mobile-delete-account"), tr("cloud-yours-delete-row-sub"), { leaving = true }, true, { Lead("trash-2") })
                }
            }
        }),
        Triple("palette", tr("mobile-look"), {
            Heading(tr("mobile-look"))
            Card {
                Column(Modifier.padding(14.dp, 0.dp, 14.dp, 16.dp)) {
                    val themes = listOf("auto", "light", "dark", "oled")
                    Label(tr("mobile-theme"))
                    Choose(themes.map { tr("mobile-theme-$it") }, themes.indexOf(likes.theme)) { likes.theme(themes[it]) }
                    Label(tr("mobile-accent"))
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        val dark = colors.content.red < .5f
                        @Composable fun dot(on: Boolean, c: Color, say: String, icon: String? = null, f: () -> Unit) =
                            Box(Modifier.size(40.dp).clip(CircleShape).border(2.dp, if (on) c else c.copy(alpha = 0f), CircleShape).clickable(role = Role.RadioButton, onClick = f).semantics { contentDescription = say }, Alignment.Center) {
                                Box(Modifier.size(28.dp).clip(CircleShape).background(c), Alignment.Center) { if (icon != null) Glyph(icon, null, size = 15.dp, tint = colors.onAccent) }
                            }
                        for ((id, c) in Colors.accents(dark)) dot(likes.accent == id, c, tr("data-prefs-accent-$id")) { likes.accent(id) }
                        phoneAccent(LocalContext.current)?.let { c -> dot(likes.accent == "system", Colors.readable(c, dark), tr("data-prefs-accent-system"), "smartphone") { likes.accent("system") } }
                        var own by remember { mutableStateOf(false) }
                        val mine = likes.accent.startsWith("#")
                        dot(mine, if (mine) colors.accent else colors.muted, tr("data-prefs-accent-own"), "palette") { own = true }
                        if (own) ColorSheet(if (mine) likes.accent else "#A9C06A", emptyList(), { own = false }) { likes.accent(it.take(7).lowercase()) }
                    }
                    val screen = LocalActivity.current
                    Label(tr("shell-settings-density"))
                    Choose(SIZES.map { tr("data-prefs-density-$it") }, SIZES.indexOf(likes.size)) { if (SIZES[it] != likes.size) { likes.size(SIZES[it]); screen?.recreate() } }
                    Label(tr("mobile-titles"))
                    Choose(listOf(tr("mobile-titles-serif"), tr("mobile-titles-sans")), if (likes.serif) 0 else 1) { likes.serif(it == 0) }
                    val tongues = listOf("") + LANGUAGES.map { it.first }
                    Label(tr("mobile-language"))
                    PickOne(listOf(tr("mobile-language-phone")) + LANGUAGES.map { it.second }, tongues.indexOf(likes.language)) { phone.language(tongues[it]) }
                }
            }
        }),
        Triple("sliders-horizontal", tr("mobile-use"), {
            Heading(tr("mobile-use"))
            Card {
                Item(tr("shell-home-arrange"), onClick = { phone.go(Place.Arrange) }, lead = { Lead("house") }) { more() }
                Divide()
                Item(tr("mobile-bars"), onClick = { phone.go(Place.Bars) }, lead = { Lead("sliders-horizontal") }) { more() }
                Divide()
                Item(tr("mobile-quill"), phone.quill.now?.let { it.place } ?: tr("mobile-quill-none"), { phone.go(Place.Quill) }, lead = { Lead("quill") }) { more() }
                Divide()
                if (phone.notebook != null) { Item(tr("cal-connect-connect-title"), "iCloud · CalDAV · Microsoft · ICS", { phone.go(Place.CalLinks) }, lead = { Lead("calendar") }) { more() }; Divide() }
                if (phone.notebook != null) { Item(tr("cal-integ-title"), "Jira · GitHub · GitLab · Trello · Slack", { phone.go(Place.Links) }, lead = { Lead("link") }) { more() }; Divide() }
                Item(tr("mobile-meetings"), tr("mobile-ears-sub"), { phone.go(Place.Ears) }, lead = { Lead("mic") }) { more() }
                Divide()
                var asPage by remember { mutableStateOf(false) }
                if (asPage) FolioPageSheet(phone) { asPage = false }
                Item(tr("mobile-folio-page"), tr("mobile-folio-page-sub"), { asPage = true }, lead = { Lead("smartphone") }) { more() }
                Divide()
                val app = LocalContext.current
                val on = remember(phone.noticesLooked) { phone.noticesAllowed }
                Item(tr("mobile-notices"), tr(if (on) "mobile-notices-on" else "mobile-notices-off"), {
                    app.startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, app.packageName))
                }, lead = { Lead("bell") }) { more() }
            }
        }),
        Triple("book-open", tr("mobile-notebook"), {
            Heading(tr("mobile-notebook"))
            Card {
                Item(phone.notebook?.name() ?: tr("mobile-notebooks"), onClick = { phone.go(Place.Notebooks) }, lead = { Lead("book-open") }) { more() }
                if (phone.notebook != null && phone.email != null) {
                    Divide()
                    if (phone.out) Item(tr("mobile-share-up"), tr("mobile-share-up-sub"), { phone.putUp() }, lead = { Lead("cloud") })
                    else Item(tr("cloud-share-menu"), onClick = { phone.people.show() }, lead = { Lead("users") }) { more() }
                }
                if (phone.notebook != null) {
                    Divide()
                    Item(tr("mobile-notebook-password"), if (phone.secret) null else tr("mobile-lock-none"), { phone.go(Place.Lockup) }, lead = { Lead("lock") }) { more() }
                }
                Divide()
                Item(tr("data-backup-section"), onClick = { phone.go(Place.Copies) }, lead = { Lead("history") }) { more() }
                Divide()
                Item(tr("data-impex-import-title-plain"), onClick = { importing = true }, lead = { Lead("download") }) { more() }
                if (phone.notebook != null) {
                    Divide()
                    Item(tr("data-impex-export-title"), onClick = { exporting = true }, lead = { Lead("upload") }) { more() }
                    Divide()
                    Item(tr("mobile-trash"), onClick = { phone.go(Place.Trash) }, lead = { Lead("trash-2") }) { more() }
                }
            }
        }),
        Triple("info", tr("shell-about-back-about"), {
            FolioVersion(phone.renew)
            Heading(tr("shell-about-back-about"))
            Card { Item(tr("shell-about-title"), onClick = { phone.go(Place.About) }, lead = { Lead("info") }) { more() } }
        }),
    )
    if (LocalShape.current == Shape.Phone) return Screen(tr("mobile-settings"), phone::goBack) { for ((_, _, part) in parts) part() }
    val at = phone.settingsAt.coerceIn(parts.indices)
    val still = still()
    Row(Modifier.middle(1040.dp).fillMaxHeight().statusBarsPadding()) {
        Column(Modifier.width(232.dp).fillMaxHeight().verticalScroll(rememberScrollState()).padding(horizontal = 10.dp).navigationBarsPadding()) {
            Row(Modifier.height(54.dp), verticalAlignment = Alignment.CenterVertically) {
                IconBtn("chevron-left", tr("mobile-back"), onClick = phone::goBack)
                Text(tr("mobile-settings"), Modifier.padding(start = 4.dp), colors.strong, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleLarge)
            }
            parts.forEachIndexed { i, (icon, name, _) ->
                val back by animateColorAsState(if (i == at) colors.accentSoft else colors.accentSoft.copy(alpha = 0f), label = "part")
                Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(back).clickable(role = Role.Tab) { phone.settingsAt = i }.semantics { selected = i == at }.heightIn(min = 42.dp).padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Glyph(icon, null, size = 18.dp, tint = if (i == at) colors.accent else colors.muted)
                    Text(name, Modifier.padding(start = 12.dp), if (i == at) colors.strong else colors.second, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelLarge)
                }
            }
        }
        VerticalDivider(color = colors.line)
        AnimatedContent(at, Modifier.weight(1f).fillMaxHeight(), transitionSpec = { fadeIn(if (still) snap() else tween(180)) togetherWith fadeOut(if (still) snap() else tween(100)) }, label = "settings") { i ->
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).navigationBarsPadding().padding(bottom = 24.dp)) { parts[i].third() }
        }
    }
}

/** Deleting the account: what is lost, what stays, and the password. */
@Composable
private fun Leave(phone: Phone, onClose: () -> Unit) {
    var what by remember { mutableStateOf<Leaving?>(null) }
    var secret by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { phone.call({ failed = it.said }, { leaving() }) { what = it } }
    fun go() {
        if (busy || secret.isEmpty()) return
        busy = true
        failed = null
        phone.deleteAccount(secret, { failed = it; busy = false }, onClose)
    }
    Sheet(onClose) {
        val w = what
        Text(tr(if (w?.shared.isNullOrEmpty()) "cloud-yours-delete-title" else "cloud-yours-shared-title"), Modifier.padding(bottom = 12.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        if (w == null) { if (failed == null) Text(tr("cloud-yours-looking"), color = colors.faint) }
        else if (w.shared.isNotEmpty()) {
            Text(tr("cloud-yours-shared-sub"), Modifier.padding(bottom = 12.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
            Card { w.shared.forEachIndexed { i, n -> if (i > 0) Divide(14.dp); Item(n) } }
        } else {
            @Composable fun point(text: String, lost: Boolean) = Row(Modifier.padding(bottom = 10.dp)) {
                Glyph(if (lost) "x" else "check", null, Modifier.padding(top = 2.dp), 17.dp, if (lost) colors.danger else colors.accent)
                Text(text, Modifier.padding(start = 10.dp), colors.text, style = MaterialTheme.typography.bodyMedium)
            }
            point(trOf("cloud-yours-delete-lost", "count" to w.own.toInt()), true)
            point(tr("cloud-yours-delete-out"), true)
            point(tr("cloud-yours-delete-stay"), false)
            if (w.away.isNotEmpty()) point(trOf("mobile-delete-away", "names" to w.away.joinToString(", ") { "«$it»" }), true)
            Field(secret, tr("mobile-password"), Modifier.padding(top = 6.dp), secret = true, error = failed != null, onDone = ::go) { secret = it; failed = null }
        }
        Failed(failed)
        if (w != null && w.shared.isEmpty()) Btn(tr("mobile-delete-account"), Modifier.fillMaxWidth().padding(top = 16.dp), "trash-2", busy = busy, enabled = secret.isNotEmpty(), onClick = ::go)
    }
}

/** The password, before a finger opens the notebook in its place. */
@Composable
fun Prove(phone: Phone, onClose: () -> Unit) {
    val screen = LocalActivity.current
    val n = phone.notebook
    if (screen == null || n == null) return onClose()
    var password by remember { mutableStateOf("") }
    var failed by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun go() {
        busy = true
        phone.fingerOn(screen, n, password, { failed = it; busy = false }, onClose)
    }
    Sheet(onClose) {
        Text(tr("mobile-finger"), Modifier.padding(bottom = 14.dp), colors.strong, style = MaterialTheme.typography.titleLarge)
        Field(password, tr("mobile-notebook-password"), secret = true, focus = true, error = failed != null, onDone = ::go) { password = it; failed = null }
        Failed(failed)
        Spacer(Modifier.height(18.dp))
        Btn(tr("mobile-quill-continue"), Modifier.fillMaxWidth(), busy = busy, enabled = password.isNotEmpty(), onClick = ::go)
    }
}

/** What is there and what is not, in an order that is changed by dragging. */
@Composable
fun <T : Any> Orders(all: List<Pair<T, Boolean>>, icon: (T) -> String, name: @Composable (T) -> String, onChange: (List<Pair<T, Boolean>>) -> Unit) {
    val feel = LocalHapticFeedback.current
    val now by rememberUpdatedState(all)
    var held by remember { mutableStateOf<T?>(null) }
    var by by remember { mutableFloatStateOf(0f) }
    fun move(t: T, d: Int): Boolean {
        val i = now.indexOfFirst { it.first == t }
        if (i + d !in now.indices) return false
        onChange(now.toMutableList().also { it.add(i + d, it.removeAt(i)) })
        return true
    }
    for ((t, on) in all) key(t) {
        val say = name(t)
        val (up, down) = tr("mobile-block-up") to tr("mobile-block-down")
        Row(
            Modifier.zIndex(if (held == t) 1f else 0f).graphicsLayer { translationY = if (held == t) by else 0f }.fillMaxWidth().height(54.dp).background(if (held == t) colors.raised else colors.surface).padding(end = 14.dp)
                .semantics { customActions = listOf(CustomAccessibilityAction(up) { move(t, -1) }, CustomAccessibilityAction(down) { move(t, 1) }) },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.size(42.dp, 54.dp).pointerInput(t) {
                val row = 54.dp.toPx()
                detectVerticalDragGestures({ held = t; by = 0f; feel.performHapticFeedback(HapticFeedbackType.LongPress) }, { held = null }, { held = null }) { c, y ->
                    c.consume()
                    by += y
                    if (by > row / 2 && move(t, 1)) by -= row else if (by < -row / 2 && move(t, -1)) by += row
                }
            }, Alignment.Center) { Glyph("grip-vertical", null, size = 18.dp, tint = colors.faint) }
            Glyph(icon(t), null, size = 19.dp, tint = colors.second)
            Text(say, Modifier.weight(1f).padding(start = 13.dp), colors.text, style = MaterialTheme.typography.bodyMedium)
            Toggle(on, say) { v -> onChange(now.map { if (it.first == t) t to v else it }) }
        }
    }
}

/** What the bar has, in which order, and what sliding does. */
@Composable
fun BarsScreen(phone: Phone) {
    val likes = phone.likes
    Screen(tr("mobile-bars"), phone::goBack) {
        Heading(tr("mobile-bars-look"))
        Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(18.dp)).border(1.dp, colors.lineStrong, RoundedCornerShape(18.dp))) { Bar(phone, false, true) {} }
        Heading(tr("mobile-bars-below"))
        Card {
            Orders(likes.tools, { it.icon }, { tr(it.label) }, likes::tools)
        }
        Heading(tr("mobile-gestures"))
        Card {
            Gesture("arrow-down", "mobile-gesture-pull", "mobile-gesture-pull-sub", likes.pull, likes::pull)
            Divide()
            Gesture("square-stack", "mobile-gesture-bar", "mobile-gesture-bar-sub", likes.slideBar, likes::slideBar)
            Divide()
            Gesture("move", "mobile-gesture-block", "mobile-gesture-block-sub", likes.slideBlock, likes::slideBlock)
        }
        Spacer(Modifier.height(30.dp))
    }
}

@Composable
private fun Gesture(icon: String, name: String, sub: String, on: Boolean, onChange: (Boolean) -> Unit) =
    Item(tr(name), tr(sub), { onChange(!on) }, lead = { Lead(icon) }) { Toggle(on, tr(name), onChange) }

@Composable
fun TrashScreen(phone: Phone) {
    var list by remember { mutableStateOf<List<Trashed>?>(null) }
    var asked by remember { mutableStateOf<Trashed?>(null) }
    var all by remember { mutableStateOf(false) }
    val nb = phone.notebook
    fun read() { if (nb != null) phone.call(f = { nb.trash() }, then = { list = it }) }
    fun act(f: () -> Unit) { phone.call(f = { f() }, then = { read(); phone.look() }) }
    LaunchedEffect(Unit) { read() }
    Screen(tr("mobile-trash"), phone::goBack) {
        val l = list ?: return@Screen
        Spacer(Modifier.height(12.dp))
        if (l.isEmpty()) Text(tr("mobile-trash-none"), Modifier.padding(top = 20.dp), colors.faint)
        else {
            Card {
                l.forEachIndexed { i, t ->
                    if (i > 0) Divide()
                    Item(t.title.ifBlank { tr("mobile-untitled") }, t.atMs?.let(::ago), { asked = t }, lead = { PageIcon(t.icon); Spacer(Modifier.width(10.dp)) }) { IconBtn("undo-2", tr("mobile-trash-back")) { act { nb!!.untrash(t.page) } } }
                }
            }
            Spacer(Modifier.height(16.dp))
            TextBtn(tr("mobile-trash-empty")) { all = true }
        }
    }
    asked?.let { t ->
        Sheet({ asked = null }) {
            Text(t.title.ifBlank { tr("mobile-untitled") }, Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            Item(tr("mobile-trash-back"), onClick = { asked = null; act { nb!!.untrash(t.page) } }, lead = { Lead("undo-2") })
            Item(tr("mobile-trash-purge"), tr("mobile-trash-purge-sub"), { asked = null; act { nb!!.purge(t.page) } }, true, { Lead("trash-2") })
        }
    }
    if (all) Sheet({ all = false }) {
        Text(tr("mobile-trash-empty-ask"), Modifier.padding(bottom = 4.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
        Text(tr("mobile-trash-purge-sub"), Modifier.padding(bottom = 18.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Btn(tr("mobile-cancel"), Modifier.weight(1f), primary = false) { all = false }
            Btn(tr("mobile-trash-empty"), Modifier.weight(1f)) { all = false; act { nb!!.emptyTrash() } }
        }
    }
}
