package app.folio.ui

import app.folio.core.tr
import app.folio.core.trWith
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.util.Locale

/** The language Folio is in, for the names of days and months. */
fun tongue(): Locale = Locale.forLanguageTag(tr("mobile-language-code"))

fun trOf(id: String, vararg a: Pair<String, Any>): String = app.folio.core.trOf(id, a.associate { (k, v) -> k to "$v" })

fun dateOf(day: String?): LocalDate? = day?.let { runCatching { LocalDate.parse(it.take(10)) }.getOrNull() }

/** «Hoy», «Mañana», «viernes» or «12 ene». */
fun dayText(day: String): String {
    val d = dateOf(day) ?: return day
    val now = LocalDate.now()
    val far = d.toEpochDay() - now.toEpochDay()
    return when {
        far == 0L -> tr("mobile-task-today")
        far == 1L -> tr("mobile-task-tomorrow")
        far == -1L -> tr("mobile-yesterday")
        far in 2..6 -> d.dayOfWeek.getDisplayName(TextStyle.FULL, tongue()).replaceFirstChar(Char::uppercase)
        d.year == now.year -> d.format(DateTimeFormatter.ofPattern("d MMM", tongue()))
        else -> d.format(DateTimeFormatter.ofPattern("d MMM yyyy", tongue()))
    }
}

/** «24 dic». */
fun dayShort(d: LocalDate): String = d.format(DateTimeFormatter.ofPattern("d MMM", tongue()))

/** «Jueves, 24 de diciembre». */
fun longDay(d: LocalDate): String = d.format(DateTimeFormatter.ofPattern(if (tr("common-weekday-1") == "lunes") "EEEE, d 'de' MMMM" else "EEEE, d MMMM", tongue())).replaceFirstChar(Char::uppercase)

fun timeText(minute: UInt): String = "%d:%02d".format(minute.toInt() / 60, minute.toInt() % 60)

/** «hace 2 h». */
fun ago(ms: Long): String {
    val m = ((System.currentTimeMillis() - ms) / 60000).coerceAtLeast(0)
    return when {
        m < 1 -> tr("mobile-ago-now")
        m < 60 -> trWith("mobile-ago-minutes", "n", "$m")
        m < 24 * 60 -> trWith("mobile-ago-hours", "n", "${m / 60}")
        else -> dayText(Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).toLocalDate().toString()).let { t -> if (t == tr("mobile-yesterday")) t.lowercase() else t }
    }
}
