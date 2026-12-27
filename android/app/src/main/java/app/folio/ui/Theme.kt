package app.folio.ui

import android.app.Activity
import android.content.res.AssetManager
import android.os.Build
import android.util.Xml
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import app.folio.Likes
import org.xmlpull.v1.XmlPullParser
import java.util.concurrent.ConcurrentHashMap

/** The colours of Folio (`crates/ui/src/tokens.rs`). */
@Immutable
class Colors(
    val chrome: Color, val content: Color, val sunken: Color, val surface: Color, val raised: Color, val chip: Color,
    val line: Color, val lineStrong: Color,
    val strong: Color, val text: Color, val second: Color, val muted: Color, val faint: Color,
    val accent: Color, val onAccent: Color, val accentText: Color, val danger: Color, val warning: Color, val info: Color,
) {
    val accentSoft = accent.copy(alpha = .16f)

    /** With the accent `name`: one of Folio's, one's own («#rrggbb») or the phone's (`system`, null where it has none). */
    fun with(name: String, dark: Boolean, phone: Color?): Colors {
        val own = name.takeIf { it.startsWith("#") && it.length == 7 }?.drop(1)?.toLongOrNull(16)?.let { Color(0xFF000000 or it) }
        val a = accents(dark)[name] ?: (own ?: phone.takeIf { name == "system" })?.let { readable(it, dark) } ?: return this
        return if (a == accent) this else copy(accent = a, accentText = lerp(if (dark) Color.White else Color.Black, a, if (dark) .45f else .86f))
    }

    /** The dark one with its background off. */
    fun oled() = copy(chrome = Color.Black, content = Color.Black, sunken = Color(0xFF0A0A09), surface = Color(0xFF0E0E0D), raised = Color(0xFF151614), chip = Color(0xFF1E1F1C))

    private fun copy(chrome: Color = this.chrome, content: Color = this.content, sunken: Color = this.sunken, surface: Color = this.surface, raised: Color = this.raised, chip: Color = this.chip, accent: Color = this.accent, accentText: Color = this.accentText) =
        Colors(chrome, content, sunken, surface, raised, chip, line, lineStrong, strong, text, second, muted, faint, accent, onAccent, accentText, danger, warning, info)

    companion object {
        /** `Tokens::readable`: lightened over dark and darkened over light until what is written with it can be read. */
        fun readable(c: Color, dark: Boolean): Color {
            var now = if (dark) lerp(Color.White, c, .58f) else c
            val over = if (dark) Color(0xFF181917) else Color(0xFFFBFAF6)
            fun apart(x: Color): Float { val (l, m) = x.luminance() to over.luminance(); return (maxOf(l, m) + .05f) / (minOf(l, m) + .05f) }
            repeat(60) { if (apart(now) < 4.5f) now = lerp(now, if (dark) Color.White else Color.Black, .03f) }
            return now
        }

        /** Those of the desktop (`Accent` in `crates/app/src/prefs.rs`), in its order. */
        fun accents(dark: Boolean): Map<String, Color> = (if (dark) Dark else Light).let {
            fun of(rgb: Long) = readable(Color(0xFF000000 or rgb), dark)
            linkedMapOf(
                "green" to it.accent, "forest" to of(0x2F6B4F), "sea" to of(0x1F7A80), "blue" to it.info, "indigo" to of(0x4A5BB0),
                "violet" to if (dark) Color(0xFFB9A5E6) else Color(0xFF6B53B5), "plum" to of(0x93437F), "rose" to of(0xB8476A), "brick" to of(0xB0492F),
                "amber" to it.warning, "graphite" to of(0x55574F),
            )
        }
    }
}

private val Moss = Color(0xFFA9C06A)

private val Dark = Colors(
    Color(0xFF141513), Color(0xFF181917), Color(0xFF1B1C19), Color(0xFF1E1F1C), Color(0xFF232421), Color(0xFF262724),
    Color(0xFF222320), Color(0xFF33342F),
    Color(0xFFF4F3ED), Color(0xFFECEBE5), Color(0xFFB4B5AB), Color(0xFFA3A49B), Color(0xFF8A8B82),
    Moss, Color(0xFF161A0C), lerp(Color.White, Moss, .45f), Color(0xFFE5735F), Color(0xFFE0B25C), Color(0xFF8FB6D9),
)

private val Light = Colors(
    Color(0xFFF1F0EA), Color(0xFFFBFAF6), Color(0xFFF3F2EC), Color.White, Color.White, Color(0xFFE9E8E0),
    Color(0xFFE2E1D9), Color(0xFFC4C3B9),
    Color(0xFF191A16), Color(0xFF23241F), Color(0xFF4B4C45), Color(0xFF5C5D55), Color(0xFF6C6D64),
    lerp(Color.Black, Moss, .58f), Color.White, lerp(Color.Black, Moss, .5f), Color(0xFFB4412E), Color(0xFF8A6417), Color(0xFF3A6A94),
)

private val LocalColors = staticCompositionLocalOf { Dark }
private val LocalSerif = staticCompositionLocalOf<FontFamily> { FontFamily.Serif }
private val LocalMono = staticCompositionLocalOf<FontFamily> { FontFamily.Monospace }

val colors: Colors @Composable get() = LocalColors.current
val serif: FontFamily @Composable get() = LocalSerif.current
val mono: FontFamily @Composable get() = LocalMono.current

@OptIn(ExperimentalTextApi::class)
private fun family(a: AssetManager, upright: String, slanted: String?): FontFamily {
    val weights = listOf(FontWeight.Normal, FontWeight.Medium, FontWeight.SemiBold, FontWeight.Bold)
    fun of(file: String, style: FontStyle) = weights.map { Font("fonts/$file.ttf", a, it, style, FontVariation.Settings(it, style)) }
    return FontFamily(of(upright, FontStyle.Normal) + slanted?.let { of(it, FontStyle.Italic) }.orEmpty())
}

/** The colour of the phone, where there is one. */
fun phoneAccent(c: android.content.Context): Color? = if (Build.VERSION.SDK_INT >= 31) Color(c.getColor(android.R.color.system_accent1_600)) else null

@Composable
fun FolioTheme(likes: Likes, content: @Composable () -> Unit) {
    val dark = when (likes.theme) { "dark", "oled" -> true; "light" -> false; else -> isSystemInDarkTheme() }
    val app = LocalContext.current
    val phone = phoneAccent(app)
    val c = remember(dark, likes.theme, likes.accent, phone) { (if (!dark) Light else if (likes.theme == "oled") Dark.oled() else Dark).with(likes.accent, dark, phone) }
    // The clock and the battery, dark or light with the page.
    val view = LocalView.current
    LaunchedEffect(dark) { (view.context as? Activity)?.window?.let { w -> WindowCompat.getInsetsController(w, view).run { isAppearanceLightStatusBars = !dark; isAppearanceLightNavigationBars = !dark } } }
    // On DeX the bar of the window is that of the tabs.
    if (Build.VERSION.SDK_INT >= 35) LaunchedEffect(dark) {
        val see = android.view.WindowInsetsController.APPEARANCE_TRANSPARENT_CAPTION_BAR_BACKGROUND
        val light = android.view.WindowInsetsController.APPEARANCE_LIGHT_CAPTION_BARS
        view.windowInsetsController?.setSystemBarsAppearance(see or if (dark) 0 else light, see or light)
    }
    val assets = LocalContext.current.assets
    val sans = remember { family(assets, "InterVariable", "InterVariable-Italic") }
    val serif = remember { family(assets, "SourceSerif4Variable-Roman", "SourceSerif4Variable-Italic") }
    val mono = remember { FontFamily(Font("fonts/JetBrainsMono-Regular.ttf", assets)) }
    CompositionLocalProvider(LocalColors provides c, LocalSerif provides (if (likes.serif) serif else sans), LocalMono provides mono) {
        MaterialTheme(colorScheme = scheme(c, dark), typography = type(sans)) {
            CompositionLocalProvider(LocalContentColor provides c.text, content = content)
        }
    }
}

private fun scheme(c: Colors, dark: Boolean): ColorScheme = (if (dark) darkColorScheme() else lightColorScheme()).copy(
    primary = c.accent, onPrimary = c.onAccent, primaryContainer = c.accentSoft, onPrimaryContainer = c.accentText,
    secondary = c.accent, onSecondary = c.onAccent, secondaryContainer = c.accentSoft, onSecondaryContainer = c.accentText,
    background = c.content, onBackground = c.text, surface = c.content, onSurface = c.text, onSurfaceVariant = c.second,
    surfaceContainerLowest = c.content, surfaceContainerLow = c.raised, surfaceContainer = c.raised, surfaceContainerHigh = c.raised, surfaceContainerHighest = c.chip,
    outline = c.lineStrong, outlineVariant = c.line, error = c.danger, onError = c.onAccent,
)

private fun type(f: FontFamily): Typography {
    val t = Typography()
    fun TextStyle.of(size: Float, line: Float, w: FontWeight = FontWeight.Normal) = copy(fontFamily = f, fontSize = size.sp, lineHeight = line.sp, fontWeight = w, letterSpacing = 0.sp)
    return Typography(
        headlineMedium = t.headlineMedium.of(26f, 32f, FontWeight.SemiBold),
        titleLarge = t.titleLarge.of(19f, 25f, FontWeight.SemiBold),
        titleMedium = t.titleMedium.of(16f, 22f, FontWeight.SemiBold),
        titleSmall = t.titleSmall.of(15f, 20f, FontWeight.SemiBold),
        bodyLarge = t.bodyLarge.of(16f, 24.8f),
        bodyMedium = t.bodyMedium.of(15f, 21f),
        bodySmall = t.bodySmall.of(12.5f, 17f),
        labelLarge = t.labelLarge.of(15f, 20f, FontWeight.SemiBold),
        labelMedium = t.labelMedium.of(13f, 18f, FontWeight.Medium),
        labelSmall = t.labelSmall.of(12f, 16f, FontWeight.Medium),
    )
}

private val icons = ConcurrentHashMap<String, ImageVector>()

/** An icon of the desktop (`crates/ui/assets/icons`), drawn the same. */
@Composable
fun Glyph(name: String, label: String?, modifier: Modifier = Modifier, size: Dp = 21.dp, tint: Color = LocalContentColor.current) {
    val assets = LocalContext.current.assets
    Icon(remember(name) { icons.getOrPut(name) { glyph(assets, name) } }, label, modifier.then(Modifier.sizeOf(size)), tint)
}

/** Lucide's SVG: paths, circles, rectangles and lines, 24 by 24, drawn with a round pen. */
private fun glyph(assets: AssetManager, name: String): ImageVector {
    val out = ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f)
    assets.open("icons/$name.svg").use { file ->
        var pen = 1.75f
        var full = false
        val x = Xml.newPullParser().apply { setInput(file, null) }
        fun n(k: String) = x.getAttributeValue(null, k)?.toFloatOrNull() ?: 0f
        while (x.next() != XmlPullParser.END_DOCUMENT) {
            if (x.eventType != XmlPullParser.START_TAG) continue
            if (x.name == "svg") full = x.getAttributeValue(null, "fill") == "currentColor"
            val d = when (x.name) {
                "path" -> x.getAttributeValue(null, "d")
                "circle" -> n("r").let { r -> "M${n("cx") - r} ${n("cy")}a$r $r 0 1 0 ${2 * r} 0a$r $r 0 1 0 ${-2 * r} 0z" }
                "line" -> "M${n("x1")} ${n("y1")}L${n("x2")} ${n("y2")}"
                "rect" -> {
                    val (w, h) = n("width") to n("height")
                    val r = maxOf(n("rx"), n("ry"))
                    "M${n("x") + r} ${n("y")}h${w - 2 * r}a$r $r 0 0 1 $r ${r}v${h - 2 * r}a$r $r 0 0 1 ${-r} ${r}h${-(w - 2 * r)}a$r $r 0 0 1 ${-r} ${-r}v${-(h - 2 * r)}a$r $r 0 0 1 $r ${-r}z"
                }
                "polyline" -> "M" + x.getAttributeValue(null, "points")
                // Folio's own (quill.svg): one group, moved and scaled about a point.
                "g" -> {
                    val (tx, ty, k, px, py) = Regex("-?[0-9.]+").findAll(x.getAttributeValue(null, "transform")).map { it.value.toFloat() }.toList()
                    out.addGroup("g", 0f, -px, -py, k, k, tx + px, ty + py)
                    pen = n("stroke-width")
                    null
                }
                "ellipse" -> {
                    val (rx, ry) = n("rx") to n("ry")
                    out.addGroup("e", 18f, n("cx"), n("cy"))
                    out.addPath(PathParser().parsePathString("M${n("cx") - rx} ${n("cy")}a$rx $ry 0 1 0 ${2 * rx} 0a$rx $ry 0 1 0 ${-2 * rx} 0z").toNodes(), fill = SolidColor(Color.Black))
                    out.clearGroup()
                    null
                }
                else -> null
            } ?: continue
            out.addPath(PathParser().parsePathString(d).toNodes(), fill = if (full) SolidColor(Color.Black) else null, stroke = SolidColor(Color.Black), strokeLineWidth = pen, strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round)
        }
    }
    return out.build()
}
