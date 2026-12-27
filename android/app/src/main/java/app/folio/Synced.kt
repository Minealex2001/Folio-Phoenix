package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.Setting
import app.folio.core.SettingClash
import app.folio.core.SettingsNow
import app.folio.core.Whose

/** The settings this phone shares with the other devices of the account («Ajustes sincronizados»). */
class Synced(private val phone: Phone) {
    /** `null`: there is no account, or it is not known yet. */
    var now by mutableStateOf<SettingsNow?>(null)

    fun load() = phone.call({}, { settingsNow() }) { now = it }

    private fun act(f: app.folio.core.Folio.() -> Unit) = phone.call(f = { f(); settingsNow() }) { now = it }

    fun share(on: Boolean) = act { settingsShare(on) }
    fun share(group: String, on: Boolean) = act { settingsShareGroup(group, on) }
    fun first(whose: Whose) = act { settingsFirst(whose) }
    fun choose(c: SettingClash, other: Boolean) = act { settingsChoose(c.key, other) }
}

/** As the core and the desktop say them: JSON, or nothing for what is as Folio comes. */
fun Likes.said(): List<Setting> {
    fun word(v: String, plain: String) = if (v == plain) "" else "\"$v\""
    fun flag(v: Boolean) = if (v) "" else "false"
    return listOf(
        Setting("app/appearance", word(theme, "auto")),
        Setting("app/accent", word(accent, "green")),
        Setting("app/titleFont", word(if (serif) "serif" else "sans", "serif")),
        Setting("app/language", word(language, "")),
        Setting("meet/retention", word(keepSound, "always")),
        Setting("meet/skipSilence", if (skipSilence) "true" else ""),
        Setting("meet/speakers", flag(splitVoices)),
        Setting("meet/voicesRecognise", flag(knowVoices)),
        Setting("meet/voicesRemember", flag(keepVoices)),
        Setting("meet/voicesAttendeesFirst", flag(guestsFirst)),
        Setting("app/homeHeader/scene", word(scene, "hills")),
        Setting("app/homeHeader/tint", word(tint, "accent")),
        Setting("app/homeHeader/motion", flag(moving)),
        Setting("app/homeLook", clock),
        Setting("app/homeWeather", weather),
        Setting("phone/homeParts", word(partsSaid, "")),
        Setting("phone/tools", word(toolsSaid(), "")),
        Setting("phone/pull", flag(pull)),
        Setting("phone/slideBar", flag(slideBar)),
        Setting("phone/slideBlock", flag(slideBlock)),
    )
}

/** Put what another device changed. Whether the language is another. */
fun Likes.take(came: List<Setting>): Boolean {
    val before = language
    quietly {
        for (s in came) {
            val word = s.value.removeSurrounding("\"")
            when (s.key) {
                "app/appearance" -> theme(word.takeIf { it in listOf("light", "dark", "oled") } ?: "auto")
                "app/accent" -> accent(word.ifEmpty { "green" })
                "app/titleFont" -> serif(word != "sans")
                "app/language" -> language(word.takeIf { l -> app.folio.ui.LANGUAGES.any { it.first == l } } ?: "")
                "meet/retention" -> keepSound(word.takeIf { k -> app.folio.ui.KEPT.any { it.first == k } } ?: "always")
                "meet/skipSilence" -> skipSilence(word == "true")
                "meet/speakers" -> splitVoices(word != "false")
                "meet/voicesRecognise" -> knowVoices(word != "false")
                "meet/voicesRemember" -> keepVoices(word != "false")
                "meet/voicesAttendeesFirst" -> guestsFirst(word != "false")
                "app/homeHeader/scene" -> scene(word.takeIf { it in app.folio.ui.SCENES } ?: "hills")
                "app/homeHeader/tint" -> tint(word.takeIf { it in app.folio.ui.TINTS } ?: "accent")
                "app/homeHeader/motion" -> moving(word != "false")
                "app/homeLook" -> clock(s.value)
                "app/homeWeather" -> weather(s.value)
                "phone/homeParts" -> takeParts(word)
                "phone/tools" -> takeTools(word)
                "phone/pull" -> pull(word != "false")
                "phone/slideBar" -> slideBar(word != "false")
                "phone/slideBlock" -> slideBlock(word != "false")
            }
        }
    }
    return language != before
}
