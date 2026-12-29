package app.folio.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.scale
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.folio.core.tr

fun Modifier.sizeOf(d: Dp) = size(d)

private val Bouncy = spring<Float>(dampingRatio = .55f, stiffness = Spring.StiffnessMediumLow)

/** What is touched shrinks a little while it is held. */
@Composable
internal fun pressed(s: MutableInteractionSource): Float {
    val held by s.collectIsPressedAsState()
    return animateFloatAsState(if (held) .94f else 1f, Bouncy, label = "held").value
}

@Composable
fun IconBtn(icon: String, label: String, modifier: Modifier = Modifier, on: Boolean = false, enabled: Boolean = true, size: Dp = 44.dp, onClick: () -> Unit) {
    val s = remember { MutableInteractionSource() }
    val bg by animateColorAsState(if (on) colors.accentSoft else colors.accentSoft.copy(alpha = 0f), label = "on")
    Box(
        modifier.size(size).scale(pressed(s)).clip(RoundedCornerShape(size / 2)).background(bg)
            .clickable(s, androidx.compose.foundation.LocalIndication.current, enabled, label, Role.Button, onClick),
        Alignment.Center,
    ) { Glyph(icon, label, tint = if (on) colors.accent else if (enabled) colors.second else colors.faint.copy(alpha = .5f)) }
}

@Composable
fun Btn(text: String, modifier: Modifier = Modifier, icon: String? = null, primary: Boolean = true, busy: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val s = remember { MutableInteractionSource() }
    val can = enabled && !busy
    val bg by animateColorAsState(if (!primary) colors.chip else if (can || busy) colors.accent else colors.chip, label = "bg")
    val fg = if (primary && (can || busy)) colors.onAccent else if (can) colors.text else colors.faint
    Row(
        modifier.scale(pressed(s)).heightIn(min = 48.dp).clip(RoundedCornerShape(24.dp)).background(bg)
            .clickable(s, androidx.compose.foundation.LocalIndication.current, can, null, Role.Button, onClick).padding(horizontal = 20.dp, vertical = 10.dp),
        androidx.compose.foundation.layout.Arrangement.Center, Alignment.CenterVertically,
    ) {
        if (busy) CircularProgressIndicator(Modifier.size(18.dp), fg, 2.dp) else icon?.let { Glyph(it, null, size = 18.dp, tint = fg) }
        if (busy || icon != null) Spacer(Modifier.width(8.dp))
        Text(text, color = fg, style = MaterialTheme.typography.labelLarge)
    }
}

@Composable
fun TextBtn(text: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Box(modifier.heightIn(min = 44.dp).clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 12.dp), Alignment.Center) {
        Text(text, color = colors.accent, style = MaterialTheme.typography.labelMedium)
    }
}

@Composable
fun Field(
    value: String, label: String, modifier: Modifier = Modifier, hint: String = "", secret: Boolean = false, email: Boolean = false, code: Boolean = false, url: Boolean = false,
    focus: Boolean = false, error: Boolean = false, last: Boolean = true, lines: Int = 1, onDone: () -> Unit = {}, onChange: (String) -> Unit,
) {
    var focused by remember { mutableStateOf(false) }
    var shown by remember { mutableStateOf(false) }
    val r = remember { FocusRequester() }
    if (focus) LaunchedEffect(Unit) { r.requestFocus() }
    val line by animateColorAsState(if (error) colors.danger else if (focused) colors.accent else colors.lineStrong, label = "line")
    val style = (if (code) MaterialTheme.typography.titleLarge else MaterialTheme.typography.bodyLarge).copy(color = colors.strong)
    Column(modifier.fillMaxWidth()) {
        Text(label, color = colors.muted, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(start = 2.dp, bottom = 5.dp))
        BasicTextField(
            value, onChange,
            Modifier.fillMaxWidth().focusRequester(r).onFocusChanged { focused = it.isFocused }.semantics { contentDescription = label },
            textStyle = style, singleLine = lines == 1, minLines = lines, maxLines = maxOf(lines, 1) * 2, cursorBrush = SolidColor(colors.accent),
            visualTransformation = if (secret && !shown) PasswordVisualTransformation() else VisualTransformation.None,
            keyboardOptions = KeyboardOptions(
                autoCorrectEnabled = if (secret || email || code || url) false else null,
                keyboardType = if (secret) KeyboardType.Password else if (email) KeyboardType.Email else if (code) KeyboardType.Number else if (url) KeyboardType.Uri else KeyboardType.Text,
                imeAction = if (lines > 1) ImeAction.Default else if (last) ImeAction.Done else ImeAction.Next,
            ),
            keyboardActions = KeyboardActions(onDone = { onDone() }),
        ) { inner ->
            Row(Modifier.heightIn(min = 50.dp).clip(RoundedCornerShape(12.dp)).background(colors.sunken).border(1.dp, line, RoundedCornerShape(12.dp)).padding(start = 14.dp, end = if (secret) 4.dp else 14.dp).padding(vertical = if (lines > 1) 11.dp else 0.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) {
                    if (value.isEmpty() && hint.isNotEmpty()) Text(hint, color = colors.faint, style = style.copy(color = colors.faint))
                    inner()
                }
                if (secret) IconBtn(if (shown) "eye-off" else "eye", tr("mobile-show"), size = 42.dp) { shown = !shown }
            }
        }
    }
}

/** What is looked for in what is on the screen. */
@Composable
fun Seek(text: String, hint: String, modifier: Modifier = Modifier, focus: Boolean = false, onChange: (String) -> Unit) {
    val r = remember { FocusRequester() }
    if (focus) LaunchedEffect(Unit) { r.requestFocus() }
    val style = MaterialTheme.typography.bodyMedium.copy(color = colors.strong)
    Row(modifier.fillMaxWidth().height(44.dp).clip(RoundedCornerShape(12.dp)).background(colors.sunken).padding(start = 12.dp, end = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Glyph("search", null, size = 17.dp, tint = colors.faint)
        BasicTextField(
            text, onChange, Modifier.weight(1f).padding(horizontal = 10.dp).focusRequester(r).semantics { contentDescription = hint }, textStyle = style, singleLine = true, cursorBrush = SolidColor(colors.accent),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        ) { inner -> Box { if (text.isEmpty()) Text(hint, color = colors.faint, maxLines = 1, style = style.copy(color = colors.faint)); inner() } }
        if (text.isNotEmpty()) IconBtn("x", tr("mobile-clear"), size = 40.dp) { onChange("") }
    }
}

/** A tick that is drawn when it is set. `round`: a task; square: a box in a page. */
@Composable
fun Tick(done: Boolean, label: String, modifier: Modifier = Modifier, round: Boolean = true, enabled: Boolean = true, onClick: () -> Unit) {
    val s = remember { MutableInteractionSource() }
    val drawn by animateFloatAsState(if (done) 1f else 0f, spring(stiffness = Spring.StiffnessMediumLow), label = "tick")
    val fill by animateColorAsState(if (done) colors.accent else colors.accent.copy(alpha = 0f), label = "fill")
    val line by animateColorAsState(if (done) colors.accent else colors.faint, label = "line")
    val pen = colors.onAccent
    val shape: Shape = RoundedCornerShape(if (round) 11.dp else 6.dp)
    Box(
        modifier.size(40.dp).clip(RoundedCornerShape(20.dp)).toggleable(done, s, null, enabled, Role.Checkbox) { onClick() }
            .semantics { contentDescription = label },
        Alignment.Center,
    ) {
        Box(Modifier.size(22.dp).scale(pressed(s)).clip(shape).background(fill).border(1.75.dp, line, shape).drawBehind {
            if (drawn > 0f) {
                val whole = Path().apply { moveTo(size.width * .27f, size.height * .52f); lineTo(size.width * .44f, size.height * .68f); lineTo(size.width * .74f, size.height * .35f) }
                val m = PathMeasure().apply { setPath(whole, false) }
                val part = Path().also { m.getSegment(0f, m.length * drawn.coerceIn(0f, 1f), it) }
                drawPath(part, pen, style = Stroke(2.2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
            }
        })
    }
}

@Composable
fun Card(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val shape = RoundedCornerShape(18.dp)
    Column(modifier.fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.line, shape), content = content)
}

@Composable
fun Divide(start: Dp = 48.dp) = HorizontalDivider(Modifier.padding(start = start), 1.dp, colors.line)

/** The right button of a mouse, for what a finger does by holding. */
fun Modifier.rightClick(on: Boolean = true, f: () -> Unit): Modifier = composed {
    val now by rememberUpdatedState(f)
    if (!on) Modifier else Modifier.pointerInput(Unit) {
        awaitPointerEventScope {
            while (true) {
                // Before what is inside, which would take it as a touch.
                val e = awaitPointerEvent(PointerEventPass.Initial)
                if (e.type == PointerEventType.Press && e.buttons.isSecondaryPressed && e.changes.all { it.type == PointerType.Mouse }) { e.changes.forEach { it.consume() }; now() }
            }
        }
    }
}

@Composable
fun Item(title: String, sub: String? = null, onClick: (() -> Unit)? = null, danger: Boolean = false, lead: @Composable () -> Unit = {}, end: @Composable RowScope.() -> Unit = {}) {
    Row(
        Modifier.fillMaxWidth().then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier).heightIn(min = 54.dp).padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        lead()
        Column(Modifier.weight(1f)) {
            Text(title, color = if (danger) colors.danger else colors.text, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
            sub?.let { Text(it, color = colors.faint, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall) }
        }
        end()
    }
}

@Composable
fun Heading(text: String, end: String? = null) {
    Row(Modifier.fillMaxWidth().padding(top = 22.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text, Modifier.weight(1f), colors.strong, style = MaterialTheme.typography.titleSmall)
        end?.let { Text(it, color = colors.accent, style = MaterialTheme.typography.labelMedium) }
    }
}

/** The icon of a page: its emoji, or a sheet. */
@Composable
fun PageIcon(icon: String?, size: Dp = 20.dp, folder: Boolean = false) {
    Box(Modifier.width(size + 6.dp), Alignment.Center) {
        if (!iconLook(icon, size) { Text(it, style = MaterialTheme.typography.bodyLarge, maxLines = 1) }) Glyph(if (folder) "folder" else "file-text", null, size = size - 2.dp, tint = colors.faint)
    }
}

@Composable
fun Failed(text: String?) {
    androidx.compose.animation.AnimatedVisibility(text != null) {
        var last by remember { mutableStateOf(text.orEmpty()) }
        if (text != null) last = text
        Row(Modifier.padding(top = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph("circle-alert", null, size = 16.dp, tint = colors.danger)
            Spacer(Modifier.width(7.dp))
            Text(last, color = colors.danger, style = MaterialTheme.typography.labelMedium)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Sheet(onClose: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    ModalBottomSheet(onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = colors.raised, contentColor = colors.text) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 18.dp).navigationBarsPadding().padding(bottom = 14.dp), content = content)
    }
}

/** A small one: what is known of something, or a choice. */
@Composable
fun Chip(text: String, icon: String? = null, on: Boolean = false, onClick: (() -> Unit)? = null) {
    val bg by animateColorAsState(if (on) colors.accentSoft else colors.chip, label = "chip")
    val fg by animateColorAsState(if (on) colors.accentText else colors.second, label = "words")
    Row(Modifier.clip(RoundedCornerShape(14.dp)).background(bg).then(if (onClick != null) Modifier.clickable(role = Role.Button, onClick = onClick).heightIn(min = 34.dp) else Modifier.heightIn(min = 26.dp)).padding(horizontal = 11.dp), verticalAlignment = Alignment.CenterVertically) {
        icon?.let { Glyph(it, null, size = 14.dp, tint = fg); Spacer(Modifier.width(6.dp)) }
        Text(text, color = fg, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelSmall)
    }
}

/** What goes over some choices in a sheet. */
@Composable
fun Label(text: String) = Text(text, Modifier.padding(top = 18.dp, bottom = 7.dp, start = 2.dp), colors.muted, style = MaterialTheme.typography.labelSmall)

@Composable
fun Toggle(on: Boolean, label: String, onChange: (Boolean) -> Unit) = androidx.compose.material3.Switch(
    on, onChange, Modifier.semantics { contentDescription = label },
    colors = androidx.compose.material3.SwitchDefaults.colors(
        checkedTrackColor = colors.accent, checkedThumbColor = androidx.compose.ui.graphics.Color.White, checkedBorderColor = colors.accent,
        uncheckedTrackColor = colors.chip, uncheckedThumbColor = colors.muted, uncheckedBorderColor = colors.lineStrong,
    ),
)

/** As wide as the screen, inside something with [by] at each side. */
fun Modifier.bleed(by: androidx.compose.ui.unit.Dp) = layout { m, c ->
    val more = by.roundToPx()
    val p = m.measure(c.copy(minWidth = c.minWidth + if (c.minWidth > 0) more * 2 else 0, maxWidth = c.maxWidth + more * 2))
    layout((p.width - more * 2).coerceAtLeast(0), p.height) { p.place(-more, 0) }
}
