package app.folio.ui

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.folio.PageState
import app.folio.Phone
import app.folio.core.ClashAnswer
import app.folio.core.tr

/**
 * What was changed here and on another device at once, to be settled: above its [block], or below the title when it is of
 * the page or its block is not seen.
 */
@Composable
fun Clashes(phone: Phone, page: PageState, block: String?) {
    val mine = phone.clashes.filter { c -> c.page == page.id && if (block != null) c.block == block else c.block == null || page.seen.none { it.id == c.block } }
    Column(Modifier.animateContentSize()) {
        for (c in mine) {
            val shape = RoundedCornerShape(12.dp)
            Column(Modifier.fillMaxWidth().padding(horizontal = if (block == null) 20.dp else 0.dp, vertical = 6.dp).clip(shape).background(colors.warning.copy(alpha = .12f)).border(1.dp, colors.warning.copy(alpha = .4f), shape).padding(14.dp, 10.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Glyph("triangle-alert", null, size = 18.dp, tint = colors.warning)
                    Text(c.text, color = colors.text, style = MaterialTheme.typography.bodyMedium)
                }
                if (!page.mayLock) continue
                if (c.choices.isEmpty()) Row(Modifier.padding(top = 4.dp)) {
                    TextBtn(tr("cloud-conflict-keep")) { phone.settle(c, ClashAnswer.Keep) }
                    TextBtn(tr("cloud-conflict-delete")) { phone.settle(c, ClashAnswer.Delete) }
                }
                c.choices.forEachIndexed { i, w ->
                    Row(Modifier.fillMaxWidth().padding(top = 7.dp).clip(RoundedCornerShape(10.dp)).background(colors.raised).clickable(role = Role.Button) { phone.settle(c, ClashAnswer.Take(i.toUInt(), w.label)) }.heightIn(min = 44.dp).padding(12.dp, 6.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                        Text(w.who, color = colors.strong, style = MaterialTheme.typography.labelMedium)
                        Text(w.label, Modifier.weight(1f), colors.muted, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }
        }
    }
}
