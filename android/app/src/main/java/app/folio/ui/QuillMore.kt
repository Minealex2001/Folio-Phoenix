package app.folio.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import app.folio.CHAT
import app.folio.Assistant
import app.folio.Phone
import app.folio.Place
import app.folio.QuillState
import app.folio.core.MemoryGroup
import app.folio.core.PlanLook
import app.folio.core.QuillEngine
import app.folio.core.QuillFact
import app.folio.core.QuillFlow
import app.folio.core.QuillLearns
import app.folio.core.quillLearnLimits
import app.folio.core.QuillNow
import app.folio.core.quillLearntFrom
import app.folio.MEMORY
import app.folio.core.QuillMemoryLook
import app.folio.core.QuillReach
import app.folio.core.Via
import app.folio.core.QuillOption
import app.folio.core.QuillPlan
import app.folio.core.QuillTask
import app.folio.core.QuillUsage
import app.folio.core.QuillWeb
import app.folio.core.TaskPick
import app.folio.core.quillFlowFilled
import app.folio.core.thousands
import app.folio.core.tr
import app.folio.said

// What Quill has besides the conversation: plans, flows, what it remembers and the web.

/** The steps it would take: they are changed, and done, from here. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun PlanCard(q: QuillState, p: QuillPlan, at: Int, last: Boolean) {
    val shape = RoundedCornerShape(16.dp)
    val offered = p.look == PlanLook.OFFERED
    val n = p.steps.size
    val done = p.done.toInt()
    var editing by remember(p.steps) { mutableStateOf(-1) }
    var change by remember { mutableStateOf("") }
    Column(Modifier.padding(vertical = 8.dp).fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, if (offered) colors.accent else colors.line, shape).animateContentSize()) {
        Row(Modifier.padding(14.dp, 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph("list-ordered", null, size = 17.dp, tint = colors.accent)
            Text(tr(when (p.look) { PlanLook.DONE -> "quillui-chat-plan-done"; PlanLook.DROPPED -> "quillui-chat-plan-dropped"; PlanLook.HALTED -> "quillui-chat-plan-halted"; else -> "quillui-chat-plan" }), Modifier.weight(1f).padding(start = 9.dp), colors.strong, style = MaterialTheme.typography.titleSmall)
            val count = when (p.look) {
                PlanLook.OFFERED -> trOf("quillui-chat-plan-steps", "count" to n)
                PlanLook.RUNNING, PlanLook.HALTED -> trOf("quillui-chat-plan-at", "at" to (done + if (p.look == PlanLook.RUNNING) 1 else 0).coerceAtMost(n), "count" to n)
                else -> ""
            }
            Text(count, color = colors.muted, style = MaterialTheme.typography.labelMedium)
        }
        p.steps.forEachIndexed { i, step ->
            Divide(0.dp)
            Row(Modifier.fillMaxWidth().then(if (offered && editing != i) Modifier.clickable { editing = i } else Modifier).padding(start = 14.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                val fill by animateColorAsState(if (i < done) colors.accent else colors.surface, label = "step")
                Box(Modifier.size(22.dp).clip(CircleShape).background(fill).border(1.dp, if (i < done) colors.accent else colors.lineStrong, CircleShape), Alignment.Center) {
                    if (i < done) Glyph("check", tr("quillui-chat-plan-done"), size = 13.dp, tint = colors.onAccent)
                    else if (p.look == PlanLook.RUNNING && i == done) Beat()
                    else Text("${i + 1}", color = colors.muted, style = MaterialTheme.typography.labelSmall)
                }
                if (editing == i) {
                    var text by remember { mutableStateOf(step) }
                    Box(Modifier.weight(1f).padding(10.dp, 8.dp)) { Field(text, tr("quillui-chat-plan"), focus = true, lines = 3, onDone = { editing = -1; if (text.isNotBlank() && text != step) q.planSteps(at, p.steps.toMutableList().also { it[i] = text }) }) { text = it } }
                    IconBtn("check", tr("mobile-done"), size = 42.dp) { editing = -1; if (text.isNotBlank() && text != step) q.planSteps(at, p.steps.toMutableList().also { it[i] = text }) }
                } else {
                    Text(step, Modifier.weight(1f).padding(start = 11.dp, top = 11.dp, bottom = 11.dp, end = 10.dp), if (p.look == PlanLook.DROPPED) colors.faint else colors.text, style = MaterialTheme.typography.bodyMedium)
                    if (offered && n > 1) IconBtn("x", tr("common-remove"), size = 42.dp) { q.planSteps(at, p.steps.filterIndexed { j, _ -> j != i }) }
                }
            }
        }
        val busy = q.talk.busy
        when {
            offered -> Column(Modifier.padding(14.dp)) {
                if (last) Field(change, tr("quillui-chat-plan-change"), Modifier.padding(bottom = 12.dp), onDone = { if (change.isNotBlank() && !busy) { q.planChange(at, change); change = "" } }) { change = it }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Btn(tr("quillui-chat-plan-go"), enabled = !busy) { q.planGo(at) }
                    Btn(tr("quillui-chat-plan-drop"), primary = false) { q.planDrop(at, false) }
                }
            }
            p.look == PlanLook.HALTED && done < n -> Box(Modifier.padding(14.dp)) { Btn(tr("quillui-chat-plan-resume"), enabled = !busy) { q.planGo(at) } }
            p.look == PlanLook.DROPPED -> TextBtn(tr("quillui-chat-plan-back")) { q.planDrop(at, true) }
        }
    }
}

// -- flows

/** Requests kept to be made again. */
@Composable
internal fun FlowsView(phone: Phone, q: QuillState, onChat: () -> Unit) {
    val n = phone.notebook ?: return
    var all by remember { mutableStateOf<List<QuillFlow>?>(null) }
    var writing by remember { mutableStateOf<QuillFlow?>(null) }
    var asking by remember { mutableStateOf<QuillFlow?>(null) }
    var gone by remember { mutableStateOf<QuillFlow?>(null) }
    fun keep(id: String?, name: String, prompt: String, plan: Boolean) = phone.call(f = { n.setQuillFlow(id, name, prompt, plan); n.quillFlows() }, then = { all = it })
    fun launch(f: QuillFlow, prompt: String) { onChat(); q.launch(prompt, f.plan) }
    LaunchedEffect(n) { phone.call(f = { n.quillFlows() }, then = { all = it }) }
    LazyColumn(Modifier.fillMaxSize()) {
        val list = all.orEmpty()
        val mine = list.any { it.id != null }
        if (all != null && !mine) item { Text(tr("quillui-chat-flows-none"), Modifier.padding(4.dp, 10.dp), colors.muted, style = MaterialTheme.typography.bodyMedium) }
        gone?.let { g -> item("gone") {
            Row(Modifier.animateItem().fillMaxWidth().padding(vertical = 6.dp).clip(RoundedCornerShape(14.dp)).background(colors.surface).padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(trOf("quillui-chat-flow-deleted", "name" to g.title), Modifier.weight(1f), colors.second, style = MaterialTheme.typography.labelMedium)
                TextBtn(tr("mobile-undo")) { gone = null; keep(g.id, g.name, g.prompt, g.plan) }
            }
        } }
        items(list, { it.id ?: it.name }) { f ->
            Item(f.title, f.prompt.lineSequence().first().take(90), { if (f.id == null) keep(null, f.name, f.prompt, f.plan) else if (f.words.isEmpty()) launch(f, f.prompt) else asking = f }, lead = { Lead("zap") }) {
                if (f.id == null) Glyph("plus", tr("quillui-chat-flow-add"), size = 18.dp, tint = colors.accent)
                else IconBtn("pencil", tr("quillui-chat-flow-edit")) { writing = f }
            }
        }
        item { TextBtn(tr("quillui-chat-flow-new")) { writing = QuillFlow(null, "", "", "", true, emptyList()) } }
    }
    writing?.let { f ->
        var name by remember { mutableStateOf(f.name) }
        var prompt by remember { mutableStateOf(f.prompt) }
        var plan by remember { mutableStateOf(f.plan) }
        Sheet({ writing = null }) {
            Field(name, tr("quillui-chat-flow-name"), last = false) { name = it }
            Spacer(Modifier.size(12.dp))
            Field(prompt, tr("quillui-chat-flow-prompt"), lines = 5) { prompt = it }
            Switch(tr("quillui-chat-flow-plan"), null, plan) { plan = it }
            Row(Modifier.padding(top = 10.dp), Arrangement.spacedBy(10.dp)) {
                if (f.id != null) Btn(tr("mobile-delete"), Modifier.weight(1f), "trash-2", primary = false) { writing = null; gone = f; phone.call(f = { n.deleteQuillFlow(f.id!!); n.quillFlows() }, then = { all = it }) }
                Btn(tr("mobile-done"), Modifier.weight(1f), enabled = prompt.isNotBlank()) { writing = null; keep(f.id, name, prompt, plan) }
            }
        }
    }
    asking?.let { f ->
        val said = remember { mutableStateListOf(*Array(f.words.size) { "" }) }
        fun start() { if (said.none { it.isBlank() }) { asking = null; launch(f, quillFlowFilled(f.prompt, f.words, said.toList())) } }
        Sheet({ asking = null }) {
            Text(f.title, Modifier.padding(bottom = 10.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            f.words.forEachIndexed { i, w ->
                Field(said[i], w.replaceFirstChar { it.titlecase() }, Modifier.padding(bottom = 12.dp), focus = i == 0, last = i == f.words.lastIndex, onDone = ::start) { said[i] = it }
            }
            Btn(tr("quillui-chat-flow-start"), Modifier.fillMaxWidth(), enabled = said.none { it.isBlank() }, onClick = ::start)
        }
    }
}

// -- the memory

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MemoryScreen(phone: Phone) {
    val n = phone.notebook ?: return
    var look by remember { mutableStateOf<QuillMemoryLook?>(null) }
    var learns by remember { mutableStateOf<QuillLearns?>(null) }
    var ask by remember { mutableStateOf("") }
    var kind by remember { mutableStateOf<String?>(null) }
    var fact by remember { mutableStateOf<QuillFact?>(null) }
    var adding by remember { mutableStateOf(false) }
    var gone by remember { mutableStateOf<Long?>(null) }
    var turn by remember { mutableIntStateOf(0) }
    LaunchedEffect(ask, kind, turn, phone.quill.talk.busy, phone.quill.learnt) { phone.call(f = { n.quillMemory(ask, kind) }, then = { look = it; if (kind != null && it.kinds.none { k -> k.id == kind }) kind = null }) }
    LaunchedEffect(phone.synced.now, phone.quill.learnt) { phone.call(f = { n.quillLearns() }, then = { learns = it }) }
    /** Switched on, and not said yes to yet. */
    var sends by remember { mutableStateOf<QuillLearns?>(null) }
    fun act(f: () -> Unit) = phone.call(f = { f() }, then = { turn++ })
    // How each one is written to: it was asked once, and here it is changed.
    var people by remember { mutableStateOf<List<QuillReach>>(emptyList()) }
    var reach by remember { mutableStateOf<QuillReach?>(null) }
    LaunchedEffect(phone.synced.now) { phone.call(f = { quillReach() }, then = { people = it }) }
    fun reached(f: app.folio.core.Folio.() -> Unit) { reach = null; phone.call(f = { f(); quillReach() }, then = { people = it }) }
    fun learn(l: QuillLearns, sure: Boolean = false) {
        val was = learns ?: return
        val more = (l.chats && !was.chats) || (l.pages && !was.pages) || (l.meetings && !was.meetings)
        if (more && !sure && l.by?.local == false) { sends = l; return }
        sends = null
        learns = l.copy(trouble = null)
        phone.call(f = { n.setQuillLearns(l.chats, l.pages, l.meetings) })
    }
    sends?.let { l ->
        val was = learns
        l.by?.let { by -> LearnSheet(by, l.chats && was?.chats != true, l.pages && was?.pages != true, l.meetings && was?.meetings != true, { sends = null }) { learn(l, true) } }
    }
    Screen(tr("quillui-memory-title"), phone::goBack, scroll = false) {
        LazyColumn(Modifier.fillMaxSize()) {
            val l = look
            item("top") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Seek(ask, tr("quillui-memory-ph-search"), Modifier.weight(1f)) { ask = it }
                    if (phone.writes) IconBtn("plus", tr("quillui-memory-add-title")) { adding = true }
                }
                if (l != null && l.kinds.size > 1) FlowRow(Modifier.padding(top = 10.dp), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp)) {
                    Chip("${tr("quillui-memory-f-all")}  ${l.total}", on = kind == null) { kind = null }
                    for (k in l.kinds) Chip("${k.name}  ${k.count}", on = kind == k.id) { kind = if (kind == k.id) null else k.id }
                }
            }
            gone?.let { id -> item("gone") {
                Row(Modifier.animateItem().fillMaxWidth().padding(top = 12.dp).clip(RoundedCornerShape(14.dp)).background(colors.surface).padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(tr("quillui-memory-deleted"), Modifier.weight(1f), colors.second, style = MaterialTheme.typography.labelMedium)
                    TextBtn(tr("mobile-undo")) { gone = null; act { n.quillMemoryDelete(id, true) } }
                }
            } }
            if (l != null && l.facts.isEmpty()) item("none") {
                Text(if (ask.isBlank()) tr("mobile-quill-memory-none") else trOf("quillui-memory-empty-search", "query" to ask.trim()), Modifier.padding(4.dp, 26.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
            }
            for ((g, name) in listOf(MemoryGroup.PINNED to "quillui-memory-g-pinned", MemoryGroup.RECENT to "quillui-memory-g-recent", MemoryGroup.OLDER to "quillui-memory-g-older")) {
                val some = l?.facts.orEmpty().filter { it.group == g }
                if (some.isEmpty()) continue
                item(name) { Box(Modifier.animateItem()) { Heading(tr(name)) } }
                items(some, { it.id }) { f ->
                    Column(Modifier.animateItem().fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable { fact = f }.padding(6.dp, 9.dp)) {
                        Text(f.text, color = colors.text, style = MaterialTheme.typography.bodyMedium)
                        Row(Modifier.padding(top = 3.dp), verticalAlignment = Alignment.CenterVertically) {
                            if (f.pinned) Glyph("pin", tr("quillui-memory-g-pinned"), size = 12.dp, tint = colors.accent)
                            Text(listOfNotNull(f.origin, ago(f.atMs), if (f.edited) tr("quillui-memory-edited-by-you") else null).joinToString(" · "), Modifier.padding(start = if (f.pinned) 5.dp else 0.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
            if (people.isNotEmpty()) {
                item("reach") { Box(Modifier.animateItem()) { Heading(tr("quillui-memory-reach")) } }
                items(people, { "reach-" + it.name }) { p ->
                    Box(Modifier.animateItem()) { Item(p.name, listOfNotNull(Assistant.nameOf(p.via), p.number?.takeIf { n -> n.filter(Char::isDigit) != p.name.filter(Char::isDigit) }).joinToString(" · "), { reach = p }, lead = { Lead(Assistant.iconOf(p.via)) }) { Glyph("chevron-right", null, size = 16.dp, tint = colors.faint) } }
                }
            }
            item("learns") {
                val w = learns ?: return@item
                Heading(tr("quillui-memory-card-learns"))
                Card {
                    Switch(tr("quillui-memory-f-chat"), null, w.chats) { learn(w.copy(chats = it)) }
                    Divide(14.dp)
                    Switch(tr("quillui-memory-f-page"), null, w.pages) { learn(w.copy(pages = it)) }
                    Divide(14.dp)
                    Switch(tr("quillui-memory-f-meeting"), null, w.meetings) { learn(w.copy(meetings = it)) }
                }
                if (w.by?.local == false) {
                    Heading(tr("quillset-memset-limit"))
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalArrangement = Arrangement.spacedBy(7.dp)) {
                        for (d in quillLearnLimits()) Chip(if (d == 0u) tr("quillset-memset-limit-none") else d.toString(), on = w.perDay == d) {
                            learns = w.copy(perDay = d)
                            phone.call(f = { n.setQuillLearnLimit(d) })
                        }
                    }
                    Text(tr("quillset-memset-limit-desc"), Modifier.padding(6.dp, 8.dp, 6.dp, 0.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                }
                w.trouble?.let { Text(trOf("quillui-memory-learn-trouble", "error" to it), Modifier.padding(6.dp, 8.dp, 6.dp, 0.dp), colors.warning, style = MaterialTheme.typography.bodySmall) }
                val by = w.by
                Text(if (by == null) tr("mobile-quill-learns-none") else if (!w.chats && !w.pages && !w.meetings) trOf("quillset-memset-not-allowed", "name" to by.name) else trOf("mobile-quill-learns-here", "name" to by.name), Modifier.padding(6.dp, 8.dp, 6.dp, 0.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
                TextBtn(tr("quillset-tasks-section"), Modifier.padding(bottom = 40.dp)) { phone.go(Place.QuillTasks) }
            }
        }
    }
    reach?.let { p -> Sheet({ reach = null }) {
        Text(p.name, Modifier.padding(bottom = 8.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
        for (v in Via.entries) Item(Assistant.nameOf(v), null, { reached { setQuillReach(p.copy(via = v)) } }, lead = { Lead(Assistant.iconOf(v)) }) { if (v == p.via) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent) }
        Divide()
        Item(tr("quillui-memory-reach-forget"), null, { reached { forgetQuillReach(p.name) } }, danger = true, lead = { Glyph("trash-2", null, size = 18.dp, tint = colors.danger); Spacer(Modifier.width(14.dp)) })
    } }
    if (adding) Sheet({ adding = false }) {
        var text by remember { mutableStateOf("") }
        Field(text, tr("quillui-memory-add-title"), hint = tr("quillui-memory-ph-add"), focus = true, lines = 3) { text = it }
        Btn(tr("mobile-done"), Modifier.padding(top = 14.dp).fillMaxWidth(), enabled = text.isNotBlank()) { adding = false; act { n.quillMemoryAdd(text) } }
    }
    fact?.let { f ->
        Sheet({ fact = null }) {
            var text by remember { mutableStateOf(f.text) }
            if (phone.writes) {
                Field(text, tr("quillui-memory-correct"), lines = 4) { text = it }
                AnimatedVisibility(text.isNotBlank() && text.trim() != f.text) { Btn(tr("mobile-done"), Modifier.padding(top = 12.dp).fillMaxWidth()) { fact = null; act { n.quillMemoryEdit(f.id, text) } } }
                Spacer(Modifier.size(8.dp))
                Item(tr(if (f.pinned) "quillui-memory-unpin" else "quillui-memory-pin"), null, { fact = null; act { n.quillMemoryPin(f.id, !f.pinned) } }, lead = { Lead("pin") })
            } else Text(f.text, Modifier.padding(bottom = 10.dp), colors.text, style = MaterialTheme.typography.bodyLarge)
            f.page?.let { p -> Item(tr("quillui-memory-open-origin"), f.origin, { fact = null; phone.go(Place.Page(p)) }, lead = { Lead("file-text") }) }
            f.chat?.let { c -> Item(tr("quillui-memory-open-origin"), f.origin, { fact = null; phone.quill.read(c); phone.quill.show() }, lead = { Lead("message-square") }) }
            if (phone.writes) Item(tr("mobile-delete"), null, { fact = null; gone = f.id; act { n.quillMemoryDelete(f.id, false) } }, danger = true, lead = { Glyph("trash-2", null, size = 18.dp, tint = colors.danger); Spacer(Modifier.width(14.dp)) })
        }
    }
}

// -- the web

@Composable
fun QuillWebScreen(phone: Phone) {
    var web by remember { mutableStateOf<QuillWeb?>(null) }
    var picking by remember { mutableStateOf(false) }
    var key by remember { mutableStateOf("") }
    var url by remember { mutableStateOf("") }
    var trying by remember { mutableStateOf(false) }
    var went by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(phone.synced.now) { phone.call(f = { quillWeb() }, then = { web = it; url = it.url }) }
    fun put(on: Boolean, engine: String?, k: String? = null, then: () -> Unit = {}) {
        went = null; failed = null
        phone.call(failed = { failed = it.said }, f = { setQuillWeb(on, engine, url, k); quillWeb() }, then = { web = it; key = ""; then() })
    }
    Screen(tr("quillui-misc-page-web"), phone::goBack) {
        val w = web ?: return@Screen
        Card { Switch(tr("quillset-webset-enable"), null, w.on) { put(it, w.engine) } }
        Text(tr("quillset-webset-enable-desc"), Modifier.padding(6.dp, 8.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        AnimatedVisibility(w.on) { Column {
            Heading(tr("quillset-webset-search-with"))
            val now = w.engines.firstOrNull { it.id == w.engine } ?: w.engines.first()
            Card {
                Item(now.name, now.about.ifEmpty { null }, { picking = true }, lead = { Lead(if (now.id == null) "link" else "search") }) { Glyph("chevron-down", null, size = 16.dp, tint = colors.faint) }
                if (now.needsKey || now.needsUrl || now.group != null) {
                    Divide(14.dp)
                    Column(Modifier.padding(14.dp)) {
                        if (now.needsUrl) Field(url, tr("quillset-webset-searxng-hint"), url = true, onDone = { put(true, now.id) }) { url = it }
                        if (now.needsKey) Field(key, trOf("quillset-webset-key-hint", "name" to now.name), hint = if (now.ready) tr("mobile-quill-key-kept") else tr("quillset-webset-paste-key"), secret = true, onDone = { if (key.isNotBlank()) put(true, now.id, key) }) { key = it }
                        Row(Modifier.padding(top = if (now.needsKey || now.needsUrl) 12.dp else 0.dp), Arrangement.spacedBy(8.dp)) {
                            Btn(tr("quillset-webset-test"), busy = trying, enabled = !now.needsKey || now.ready || key.isNotBlank()) {
                                put(true, now.id, key.ifBlank { null }) {
                                    trying = true
                                    phone.call(failed = { trying = false; failed = it.said }, f = { quillWebTry() }, then = { trying = false; went = trOf("quillset-webset-works", "count" to it.toInt()) })
                                }
                            }
                            now.site?.let { s -> TextBtn(tr(if (now.needsUrl) "quillset-webset-how-enable" else "quillset-webset-get-key")) { open(phone, s) } }
                        }
                        Failed(failed)
                        AnimatedVisibility(went != null) { Text(went.orEmpty(), Modifier.padding(top = 10.dp), colors.accentText, style = MaterialTheme.typography.labelMedium) }
                    }
                }
            }
            Text(tr("quillset-webset-injection-note"), Modifier.padding(6.dp, 10.dp, 6.dp, 30.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
        } }
    }
    if (picking) Sheet({ picking = false }) {
        val w = web ?: return@Sheet
        LazyColumn(Modifier.heightIn(max = 560.dp)) {
            var group: String? = null
            for (e in w.engines) {
                if (e.group != group) { group = e.group; val g = e.group.orEmpty(); item("g-$g") { Heading(g) } }
                item(e.id ?: "links") { EngineRow(e, e.id == w.engine) { picking = false; put(true, e.id) } }
            }
        }
    }
}

@Composable
private fun EngineRow(e: QuillEngine, on: Boolean, onPick: () -> Unit) = Box(Modifier.alpha(if (e.usable) 1f else .5f)) {
    Item(e.name, e.about.ifEmpty { null }, if (e.usable) onPick else null) { if (on) Glyph("check", null, size = 18.dp, tint = colors.accent) }
}

/** What Quill would send by itself, and to whom, before it learns with [by]. */
@Composable
private fun LearnSheet(by: QuillNow, chats: Boolean, pages: Boolean, meetings: Boolean, onClose: () -> Unit, onYes: () -> Unit) = Sheet(onClose) {
    Text(trOf("quillset-consent-title-learn", "name" to by.name), color = colors.strong, style = MaterialTheme.typography.titleLarge)
    Text(trOf("quillset-cloud-sent-learn", "what" to quillLearntFrom(chats, pages, meetings)), Modifier.padding(top = 6.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
    if (by.who.isNotEmpty()) Text(tr("quillset-cloud-one-of"), Modifier.padding(top = 10.dp), colors.second, style = MaterialTheme.typography.bodyMedium)
    for (w in by.who) Column(Modifier.padding(vertical = 4.dp)) {
        Text(w.name, color = colors.strong, style = MaterialTheme.typography.labelLarge)
        Text(w.about, color = colors.muted, style = MaterialTheme.typography.bodySmall)
    }
    Btn(tr("quillset-consent-then-learn"), Modifier.padding(top = 16.dp).fillMaxWidth(), onClick = onYes)
}

// -- what each thing uses

@Composable
fun QuillTasksScreen(phone: Phone) {
    var list by remember { mutableStateOf<List<QuillTask>>(emptyList()) }
    var options by remember { mutableStateOf<List<QuillOption>>(emptyList()) }
    var picking by remember { mutableStateOf<QuillTask?>(null) }
    LaunchedEffect(phone.synced.now, phone.quill.now) { phone.call(f = { quillTasks() to quillOptions() }, then = { list = it.first; options = it.second }) }
    /** What would learn in this notebook, before it is chosen. */
    var learner by remember { mutableStateOf<Pair<TaskPick, QuillNow>?>(null) }
    var wants by remember { mutableStateOf(Triple(true, true, true)) }
    fun put(t: QuillTask, p: TaskPick, sure: Boolean = false) {
        val n = phone.notebook
        if (t.id == MEMORY && p is TaskPick.Use && n != null && !sure) {
            picking = null
            phone.call(f = { Triple(quillNowWith(p.provider, p.model), n.quillLearnWants(), n.quillLearnsWith(p.provider)) }, then = { (by, w, may) ->
                wants = Triple(w[0], w[1], w[2])
                // (already said, or with everything off nothing is sent: switching one on asks)
                if (by == null || by.local || may || w.none { it }) put(t, p, true) else learner = p to by
            })
            return
        }
        picking = null
        phone.call(f = { setQuillTask(t.id, p); quillTasks() }, then = { list = it; phone.quill.look() })
    }
    Screen(tr("quillset-tasks-section"), phone::goBack) {
        Card {
            list.filter { it.id != CHAT }.forEachIndexed { i, t ->
                if (i > 0) Divide(14.dp)
                Item(t.name, if (t.pick is TaskPick.Use) t.now else if (t.id == MEMORY) tr("mobile-quill-learns-not-here") else if (t.pick is TaskPick.Off) tr("quillset-tasks-dont-use") else tr("quillset-tasks-same-as-chat"), { picking = t }) { Glyph("chevron-down", null, size = 16.dp, tint = colors.faint) }
            }
        }
        Text(tr("quillset-tasks-section-desc"), Modifier.padding(6.dp, 8.dp, 6.dp, 30.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    }
    learner?.let { (p, by) ->
        LearnSheet(by, wants.first, wants.second, wants.third, { learner = null }) {
            learner = null
            val n = phone.notebook ?: return@LearnSheet
            list.firstOrNull { it.id == MEMORY }?.let { put(it, p, true) }
            phone.call(f = { n.setQuillLearns(wants.first, wants.second, wants.third) })
        }
    }
    picking?.let { t ->
        Sheet({ picking = null }) {
            Text(t.name, color = colors.strong, style = MaterialTheme.typography.titleMedium)
            Text(t.about, Modifier.padding(top = 2.dp, bottom = 6.dp), colors.muted, style = MaterialTheme.typography.labelMedium)
            val check = @Composable { on: Boolean -> if (on) Glyph("check", tr("mobile-quill-in-use"), size = 18.dp, tint = colors.accent) }
            val may = options.filter { t.id != MEMORY || !it.local }
            LazyColumn(Modifier.heightIn(max = 520.dp)) {
                item { if (t.id == MEMORY) Item(tr("mobile-quill-learns-not-here"), null, { put(t, TaskPick.Same) }) { check(t.pick !is TaskPick.Use) } else Item(tr("quillset-tasks-same-as-chat"), list.firstOrNull { it.id == CHAT }?.now, { put(t, TaskPick.Same) }) { check(t.pick is TaskPick.Same) } }
                items(may, { it.provider + "/" + it.model }) { o -> Item(o.name, o.place.ifEmpty { null }, { put(t, TaskPick.Use(o.provider, o.model)) }) { check((t.pick as? TaskPick.Use)?.let { it.provider == o.provider && it.model == o.model } == true) } }
                if (t.id != MEMORY) item { Item(tr("quillset-tasks-dont-use"), null, { put(t, TaskPick.Off) }) { check(t.pick is TaskPick.Off) } }
                else if (may.isEmpty()) item {
                    Text(tr("quillui-memory-learns-needs-far"), Modifier.padding(6.dp, 10.dp, 6.dp, 0.dp), colors.muted, style = MaterialTheme.typography.bodySmall)
                    TextBtn(tr("quillset-set-add-conn")) { picking = null; phone.go(Place.Quill) }
                }
            }
        }
    }
}

// -- what has been spent

private val LIMITS = listOf<ULong?>(null, 100_000uL, 500_000uL, 1_000_000uL, 5_000_000uL, 10_000_000uL)

@Composable
fun QuillUsageScreen(phone: Phone) {
    var list by remember { mutableStateOf<List<QuillUsage>?>(null) }
    var warning by remember { mutableStateOf<QuillUsage?>(null) }
    LaunchedEffect(phone.synced.now) { phone.call(f = { quillUsage() }, then = { list = it }) }
    Screen(tr("mobile-quill-usage"), phone::goBack) {
        val all = list ?: return@Screen
        if (all.none { it.month > 0uL }) Column(Modifier.padding(6.dp, 18.dp)) {
            Text(tr("quillset-usageset-empty"), color = colors.strong, style = MaterialTheme.typography.titleMedium)
            Text(tr("quillset-usageset-empty-desc"), Modifier.padding(top = 4.dp), colors.muted, style = MaterialTheme.typography.bodyMedium)
        }
        val most = all.maxOfOrNull { it.month }?.toFloat() ?: 0f
        for (u in all) {
            Heading(u.name)
            Card {
                Column(Modifier.padding(16.dp)) {
                    Spent(tr("quillset-usageset-today"), u.today, u.limit?.toFloat() ?: most, u.local)
                    Spent(tr("quillset-usageset-month"), u.month, u.limit?.toFloat() ?: most, u.local)
                    u.cost?.let { Text(it, Modifier.padding(top = 8.dp), colors.second, style = MaterialTheme.typography.labelMedium) }
                    u.note?.let { Text(it, Modifier.padding(top = 4.dp), colors.faint, style = MaterialTheme.typography.bodySmall) }
                }
                if (!u.local) {
                    Divide(14.dp)
                    Item(tr("quillset-usageset-alert-me"), limitName(u.limit), { warning = u }) { Glyph("chevron-down", null, size = 16.dp, tint = colors.faint) }
                    u.site?.let { s -> Divide(14.dp); Item(trOf("quillset-usageset-see-spend", "name" to u.name), null, { open(phone, s) }) { Glyph("external-link", null, size = 16.dp, tint = colors.faint) } }
                }
            }
        }
        Text(tr("mobile-quill-usage-note"), Modifier.padding(6.dp, 12.dp, 6.dp, 30.dp), colors.faint, style = MaterialTheme.typography.bodySmall)
    }
    warning?.let { u ->
        Sheet({ warning = null }) {
            Text(tr("quillset-usageset-alert-me"), Modifier.padding(bottom = 6.dp), colors.strong, style = MaterialTheme.typography.titleMedium)
            for (l in (LIMITS + u.limit).distinct().sortedBy { it ?: 0uL }) Item(limitName(l), onClick = { warning = null; phone.call(f = { setQuillLimit(u.id, l); quillUsage() }, then = { list = it }) }) { if (u.limit == l) Glyph("check", null, size = 18.dp, tint = colors.accent) }
        }
    }
}

@Composable
private fun limitName(l: ULong?) = if (l == null) tr("mobile-quill-limit-none") else thousands(l) + " " + tr("quillset-usageset-tokens-month")

@Composable
private fun Spent(name: String, tokens: ULong, scale: Float, free: Boolean) = Column(Modifier.padding(vertical = 5.dp)) {
    val part by animateFloatAsState(if (scale > 0f) (tokens.toFloat() / scale).coerceIn(0f, 1f) else 0f, label = "spent")
    Row {
        Text(name, Modifier.weight(1f), colors.second, style = MaterialTheme.typography.labelMedium)
        Text(trOf("quillset-usageset-tokens-line", "tokens" to thousands(tokens), "free" to if (free) tr("quillset-usageset-free-suffix") else ""), color = colors.strong, style = MaterialTheme.typography.labelMedium)
    }
    Box(Modifier.padding(top = 6.dp).fillMaxWidth().height(6.dp).clip(CircleShape).background(colors.chip)) { Box(Modifier.fillMaxWidth(part).fillMaxHeight().clip(CircleShape).background(colors.accent)) }
}
