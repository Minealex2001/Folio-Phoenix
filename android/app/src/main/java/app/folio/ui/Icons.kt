package app.folio.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.folio.Phone
import app.folio.core.EmojiTab
import app.folio.core.Problem
import app.folio.core.emojiFind
import app.folio.core.emojiTabs
import app.folio.core.tr
import app.folio.said
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream

/** Whoever draws an icon that is a picture of the notebook. */
val LocalPhone = staticCompositionLocalOf<Phone?> { null }

/** The name of the attachment, when the icon is a picture (`attachments/<hash>.png`). */
private fun hashOf(icon: String) = if (icon.startsWith("attachments/")) icon.removePrefix("attachments/").substringBefore('.') else null

/** An icon the person chose: an emoji, a letter or a picture of the notebook. `false`: it is none of these, and nothing is drawn. */
@Composable
fun iconLook(icon: String?, size: Dp, emoji: @Composable (String) -> Unit): Boolean {
    val i = icon?.trim()?.ifEmpty { null } ?: return false
    val hash = hashOf(i)
    if (hash == null) {
        // Anything else in small letters is a name of the desktop's own.
        if (i.any { it in 'a'..'z' }) return false
        emoji(i)
        return true
    }
    val b = LocalPhone.current?.let { pictureOf(it, hash) } ?: return false
    Image(b, null, Modifier.size(size), contentScale = ContentScale.Fit)
    return true
}

/** Every emoji by groups, a search, the ones used last, and a picture of one's own. */
@Composable
fun IconChoice(phone: Phone, now: String?, onPick: (String?) -> Unit) {
    var ask by remember { mutableStateOf("") }
    var tab by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    val tabs by produceState(emptyList<EmojiTab>()) { value = withContext(Dispatchers.Default) { emojiTabs() } }
    val found by produceState(emptyList<String>(), ask) { value = if (ask.isBlank()) emptyList() else withContext(Dispatchers.Default) { emojiFind(ask) } }
    val own by produceState(emptyList<String>()) { value = withContext(phone.calls) { runCatching { phone.notebook?.pictureIcons() }.getOrNull() }.orEmpty() }
    fun pick(i: String) { if (hashOf(i) == null) phone.likes.iconUsed(i); onPick(i) }
    val none = tr("mobile-picture-none")
    val picture = photo { bytes, _ ->
        scope.launch {
            try {
                val small = withContext(Dispatchers.Default) { small(bytes) } ?: return@launch run { phone.notice = none }
                withContext(phone.calls) { phone.notebook?.keepIcon(small) }?.let(onPick)
            } catch (e: Problem) { phone.notice = e.said }
        }
    }
    Field(ask, tr("mobile-page-icon"), hint = tr("mobile-search")) { ask = it }
    if (ask.isBlank()) Row(Modifier.fillMaxWidth().padding(top = 8.dp).horizontalScroll(rememberScrollState())) {
        tabs.forEachIndexed { i, t ->
            Box(Modifier.size(44.dp).clip(RoundedCornerShape(12.dp)).background(if (i == tab) colors.accentSoft else colors.raised).clickable(role = Role.Tab) { tab = i }.semantics { contentDescription = t.name }, Alignment.Center) { Text(t.glyph, fontSize = 20.sp) }
        }
    }
    val first = tab == 0 && ask.isBlank()
    val seen = if (ask.isNotBlank()) found else if (first) (own + phone.likes.icons + tabs.firstOrNull()?.all.orEmpty()).distinct() else tabs.getOrNull(tab)?.all.orEmpty()
    if (ask.isNotBlank() && found.isEmpty()) Text(tr("ui-emoji-no-results"), Modifier.padding(8.dp, 16.dp), colors.faint, style = MaterialTheme.typography.bodyMedium)
    LazyVerticalGrid(GridCells.Adaptive(46.dp), Modifier.fillMaxWidth().padding(top = 8.dp).height(300.dp), horizontalArrangement = Arrangement.SpaceBetween) {
        if (first) item {
            Box(Modifier.size(46.dp).clip(RoundedCornerShape(10.dp)).background(colors.chip).clickable(role = Role.Button, onClick = picture), Alignment.Center) { Glyph("image", tr("mobile-page-photo"), size = 19.dp, tint = colors.second) }
        }
        items(seen) { e ->
            Box(Modifier.size(46.dp).clip(RoundedCornerShape(10.dp)).background(if (e == now) colors.accentSoft else colors.raised).clickable(role = Role.Button) { pick(e) }, Alignment.Center) { iconLook(e, 26.dp) { Text(it, fontSize = 25.sp) } }
        }
    }
    if (now != null) TextBtn(tr("mobile-remove")) { onPick(null) }
}

/** A photograph, as small as an icon has to be. */
private fun small(bytes: ByteArray): ByteArray? {
    val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, o)
    if (o.outWidth <= 0) return null
    var by = 1
    while (maxOf(o.outWidth, o.outHeight) / (by * 2) >= 256) by *= 2
    val b = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = by }) ?: return null
    val k = 256f / maxOf(b.width, b.height)
    val s = if (k < 1f) Bitmap.createScaledBitmap(b, (b.width * k).toInt().coerceAtLeast(1), (b.height * k).toInt().coerceAtLeast(1), true) else b
    return ByteArrayOutputStream().also { s.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
}
