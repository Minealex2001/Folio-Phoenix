package app.folio

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice as Tone
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.util.Locale

/**
 * Text to voice, by the phone: sentence by sentence, so that it starts before the answer is whole. It says how far it
 * has got, to light the words. On the main thread.
 * https://developer.android.com/reference/android/speech/tts/UtteranceProgressListener
 */
class Mouth(c: Context, private val likes: Likes, tongue: String) {
    /** Somebody is speaking, or is about to. */
    var on by mutableStateOf(false)
        private set
    /** The letters that are said already. */
    var said by mutableIntStateOf(0)
        private set
    /** This phone can say this language. `null`: it is not known yet. */
    var can: Boolean? by mutableStateOf(null)
        private set
    private val main = Handler(Looper.getMainLooper())
    private val focus = Focus(c)
    private var run = 0
    /** Up to where it was handed over, and whether no more will come. */
    private var given = 0
    private var whole = false
    private var then: (() -> Unit)? = null
    private val waiting = ArrayList<Pair<Int, String>>()
    private var left = 0
    private val locale = Locale.forLanguageTag(tongue)

    private val ears = object : UtteranceProgressListener() {
        @Volatile private var ranges = false
        private fun of(id: String?) = id.orEmpty().split(':').map { it.toIntOrNull() ?: -1 }.takeIf { it.size == 3 }
        private fun over(id: String?) { val (r, at, n) = of(id) ?: return; main.post { gone(r, at + n) } }
        override fun onStart(id: String?) {
            val (r, at, n) = of(id) ?: return
            ranges = false
            main.post { if (r == run) said = maxOf(said, at) }
            // Not every voice says by which word it goes: then, the sentence at once.
            main.postDelayed({ if (r == run && !ranges) said = maxOf(said, at + n) }, 700)
        }
        override fun onRangeStart(id: String?, start: Int, end: Int, frame: Int) {
            val (r, at) = of(id) ?: return
            ranges = true
            main.post { if (r == run) said = maxOf(said, at + end) }
        }
        override fun onDone(id: String?) = over(id)
        @Deprecated("Deprecated in Java") override fun onError(id: String?) = over(id)
        override fun onError(id: String?, code: Int) = over(id)
    }

    // Soon: it takes a second or two to be ready.
    private val t: TextToSpeech = TextToSpeech(c.applicationContext) { ok -> main.post { ready(ok == TextToSpeech.SUCCESS) } }

    private fun ready(ok: Boolean) {
        val has = ok && runCatching { t.setLanguage(locale) >= TextToSpeech.LANG_AVAILABLE }.getOrDefault(false)
        can = has
        if (!has) { val f = then; hush(); f?.invoke(); return }
        runCatching {
            t.setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            t.setOnUtteranceProgressListener(ears)
        }
        dress()
        waiting.toList().also { waiting.clear() }.forEach { (at, s) -> speak(at, s) }
    }

    /** The voice and the speed that were chosen. */
    fun dress() {
        if (can != true) return
        runCatching {
            voices().firstOrNull { it.name == likes.voice }?.let(t::setVoice)
            t.setSpeechRate(when (likes.pace) { "slow" -> .85f; "fast" -> 1.3f; else -> 1.05f })
        }
    }

    /** Those of the language that need no network and are there. */
    fun voices(): List<Tone> = runCatching {
        t.voices.orEmpty().filter { it.locale.language == locale.language && !it.isNetworkConnectionRequired && TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in it.features.orEmpty() }
            .sortedWith(compareByDescending<Tone> { it.locale == locale }.thenBy { it.name })
    }.getOrDefault(emptyList())

    /** Something else is said from now on. [then]: once it is over, unless it is hushed. */
    fun begin(then: () -> Unit = {}) {
        hush()
        if (can == false) return then()
        this.then = then
        said = 0
        given = 0
        whole = false
        left = 0
        on = true
    }

    /** What there is up to now of what is said. [over]: there is no more. */
    fun more(text: String, over: Boolean) {
        if (!on || whole) return
        var from = given
        while (from < text.length) {
            val to = end(text, from, over) ?: break
            val s = text.substring(from, to)
            if (s.isNotBlank()) { left++; if (can == true) speak(from, s) else waiting += from to s }
            from = to
        }
        given = from
        whole = over
        if (over && left == 0) done()
    }

    fun say(text: String, then: () -> Unit = {}) { begin(then); more(text, true) }

    /** The end of the sentence. While it is being written, only if something follows it. */
    private fun end(text: String, from: Int, over: Boolean): Int? {
        for (i in from until text.length) {
            if (i - from > 1200 && text[i] == ' ') return i
            if (text[i] == '\n' || (text[i] in ".!?…:" && i + 1 < text.length && text[i + 1].isWhitespace())) return i + 1
        }
        return if (over) text.length else null
    }

    private fun speak(at: Int, s: String) {
        if (!focus.has) focus.take(false)
        if (runCatching { t.speak(s, TextToSpeech.QUEUE_ADD, null, "$run:$at:${s.length}") }.getOrNull() != TextToSpeech.SUCCESS) gone(run, at + s.length)
    }

    private fun gone(of: Int, upTo: Int) {
        if (of != run || !on) return
        said = maxOf(said, upTo)
        if (--left == 0 && whole) done()
    }

    private fun done() {
        val mine = run
        main.postDelayed({ if (mine == run && on) { val f = then; hush(); f?.invoke() } }, 350)
    }

    /** Silence, now: all is as if it had been said. */
    fun hush() {
        run++
        runCatching { t.stop() }
        waiting.clear()
        then = null
        focus.drop()
        on = false
        said = Int.MAX_VALUE
    }

    fun end() { hush(); runCatching { t.shutdown() } }

    /** What plays elsewhere goes down while Quill speaks, and stops while he listens. */
    class Focus(c: Context) {
        private val m = c.getSystemService(AudioManager::class.java)
        private var now: AudioFocusRequest? = null
        val has get() = now != null

        fun take(alone: Boolean) {
            drop()
            val r = AudioFocusRequest.Builder(if (alone) AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE else AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
                .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()).build()
            if (m.requestAudioFocus(r) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) now = r
        }

        fun drop() { now?.let(m::abandonAudioFocusRequest); now = null }
    }
}
