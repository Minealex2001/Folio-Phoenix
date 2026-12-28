package app.folio

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import kotlin.math.PI
import kotlin.math.asin
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.pow
import kotlin.math.sin

enum class Chime { Listen, Done, Fail }

/** One of the two notes: its pitch, when it starts, how long it is and how loud (`SND` in crates/ui/mockup/asistente/index.html). */
private class Note(val f: Float, val at: Float, val lasts: Float, val loud: Float)

/** What the assistant sounds like: two notes, as of wood. Made here, at the volume of the assistant, and silent on a silent phone. */
class Chimes(private val c: Context, private val likes: Likes) {
    private val out = arrayOfNulls<AudioTrack>(Chime.entries.size)

    fun play(what: Chime) {
        if (!likes.sounds || c.getSystemService(AudioManager::class.java).ringerMode != AudioManager.RINGER_MODE_NORMAL) return
        runCatching {
            val t = out[what.ordinal] ?: track(made(what)).also { out[what.ordinal] = it }
            t.stop()
            t.reloadStaticData()
            t.play()
        }
    }

    fun end() { out.forEach { t -> runCatching { t?.release() } }; out.fill(null) }

    private fun track(s: ShortArray): AudioTrack {
        val t = AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANT).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build())
            .setAudioFormat(AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
            .setTransferMode(AudioTrack.MODE_STATIC).setBufferSizeInBytes(s.size * 2).build()
        t.write(s, 0, s.size)
        return t
    }

    companion object {
        const val RATE = 44100
        private fun tones(what: Chime) = when (what) {
            Chime.Listen -> listOf(Note(523.25f, 0f, .2f, .16f), Note(783.99f, .075f, .34f, .15f))
            Chime.Done -> listOf(Note(783.99f, 0f, .16f, .12f), Note(1046.5f, .07f, .4f, .15f))
            Chime.Fail -> listOf(Note(392f, 0f, .2f, .15f), Note(311.13f, .11f, .36f, .14f))
        }

        /** A sine and, over it and softer, a triangle an octave up; what is sharp is taken off at 2,400 Hz. */
        fun made(what: Chime): ShortArray {
            val all = tones(what)
            val sum = FloatArray((RATE * (all.maxOf { it.at + it.lasts } + .02f)).toInt())
            for (n in all) {
                // The low pass of Web Audio: https://www.w3.org/TR/webaudio-1.1/#filters-characteristics
                val w = 2 * PI * 2400 / RATE
                val alpha = sin(w) / 2 / 10.0.pow(1 / 20.0)
                val a0 = 1 + alpha
                val b = (1 - cos(w)) / 2 / a0
                val a1 = -2 * cos(w) / a0
                val a2 = (1 - alpha) / a0
                var x1 = .0; var x2 = .0; var y1 = .0; var y2 = .0
                val from = (n.at * RATE).toInt()
                for (i in 0 until (n.lasts * RATE).toInt()) {
                    val t = i.toDouble() / RATE
                    val gain = if (t < .008) n.loud * t / .008 else n.loud * (.0001 / n.loud).pow((t - .008) / (n.lasts - .008))
                    val x = gain * (sin(2 * PI * n.f * t) + .18 * 2 / PI * asin(sin(2 * PI * n.f * 2.01 * t)))
                    val y = b * x + 2 * b * x1 + b * x2 - a1 * y1 - a2 * y2
                    x2 = x1; x1 = x; y2 = y1; y1 = y
                    sum[from + i] += y.toFloat()
                }
            }
            // The mockup plays them at a fifth of what there is: here the volume of the phone says the rest.
            val top = max(.001f, sum.maxOf { kotlin.math.abs(it) })
            val k = minOf(2.2f, .6f / top) * 32767
            return ShortArray(sum.size) { (sum[it] * k).toInt().toShort() }
        }
    }
}
