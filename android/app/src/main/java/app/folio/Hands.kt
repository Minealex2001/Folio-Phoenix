package app.folio

import android.app.NotificationManager
import android.app.SearchManager
import android.content.Context
import android.content.Intent
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.AlarmClock
import android.provider.ContactsContract.CommonDataKinds.Phone as Number
import android.provider.MediaStore
import android.provider.Settings
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.telephony.PhoneNumberUtils
import android.view.KeyEvent
import app.folio.core.MediaKey
import java.text.Normalizer
import java.util.Locale

class Person(val name: String, val kind: String?, val number: String)

/** What the assistant does with the phone. Each says whether it could. */
class Hands(private val c: Context, private val start: (Intent) -> Boolean) {
    private val audio = c.getSystemService(AudioManager::class.java)

    fun torch(on: Boolean): Boolean = runCatching {
        val m = c.getSystemService(CameraManager::class.java)
        val id = m.cameraIdList.first { m.getCameraCharacteristics(it).get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true }
        m.setTorchMode(id, on)
    }.isSuccess

    /** `false`: Android wants the person's leave, which is given in its settings. */
    fun silent(on: Boolean): Boolean {
        if (!c.getSystemService(NotificationManager::class.java).isNotificationPolicyAccessGranted) return false
        return runCatching { audio.ringerMode = if (on) AudioManager.RINGER_MODE_SILENT else AudioManager.RINGER_MODE_NORMAL }.isSuccess
    }

    fun vibrate() { runCatching { audio.ringerMode = AudioManager.RINGER_MODE_VIBRATE } }

    fun volume(steps: Int) {
        val s = AudioManager.STREAM_MUSIC
        val to = when (steps) { 100 -> audio.getStreamMaxVolume(s); -100 -> 0; else -> (audio.getStreamVolume(s) + steps * audio.getStreamMaxVolume(s) / 15).coerceIn(0, audio.getStreamMaxVolume(s)) }
        runCatching { audio.setStreamVolume(s, to, AudioManager.FLAG_SHOW_UI) }
    }

    fun media(what: MediaKey) {
        val k = when (what) {
            MediaKey.PLAY -> KeyEvent.KEYCODE_MEDIA_PLAY
            MediaKey.PAUSE -> KeyEvent.KEYCODE_MEDIA_PAUSE
            MediaKey.NEXT -> KeyEvent.KEYCODE_MEDIA_NEXT
            MediaKey.PREVIOUS -> KeyEvent.KEYCODE_MEDIA_PREVIOUS
        }
        for (a in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) audio.dispatchMediaKeyEvent(KeyEvent(a, k))
    }

    fun listen(what: String) = start(Intent(MediaStore.INTENT_ACTION_MEDIA_PLAY_FROM_SEARCH).putExtra(MediaStore.EXTRA_MEDIA_FOCUS, "vnd.android.cursor.item/*").putExtra(SearchManager.QUERY, what))

    /** Without a length, the clock asks for it. */
    fun timer(seconds: Int) = start(Intent(AlarmClock.ACTION_SET_TIMER).apply { if (seconds > 0) putExtra(AlarmClock.EXTRA_LENGTH, seconds).putExtra(AlarmClock.EXTRA_SKIP_UI, true) })
    fun alarm(hour: Int, minute: Int) = start(Intent(AlarmClock.ACTION_SET_ALARM).putExtra(AlarmClock.EXTRA_HOUR, hour).putExtra(AlarmClock.EXTRA_MINUTES, minute).putExtra(AlarmClock.EXTRA_SKIP_UI, true))
    fun timers() = start(Intent(AlarmClock.ACTION_SHOW_TIMERS))
    fun alarms() = start(Intent(AlarmClock.ACTION_SHOW_ALARMS))

    /** Who has that name, with each of their numbers. */
    fun people(who: String): List<Person> = runCatching {
        val out = ArrayList<Person>()
        c.contentResolver.query(Uri.withAppendedPath(Number.CONTENT_FILTER_URI, Uri.encode(who)), arrayOf(Number.DISPLAY_NAME, Number.NUMBER, Number.TYPE, Number.LABEL), null, null, null)?.use {
            while (it.moveToNext()) out += Person(it.getString(0) ?: continue, Number.getTypeLabel(c.resources, it.getInt(2), it.getString(3)).toString(), it.getString(1) ?: continue)
        }
        // The same number from two accounts is one.
        val all = out.distinctBy { it.name to it.number.filter(Char::isDigit) }
        (all.filter { plain(it.name) == plain(who) }.ifEmpty { all }).take(6)
    }.getOrDefault(emptyList())

    /** Without leave to call, the number is left in the phone's own keypad. */
    fun call(number: String, may: Boolean) = start(Intent(if (may) Intent.ACTION_CALL else Intent.ACTION_DIAL, Uri.fromParts("tel", number, null)))

    /** It is left written: the person sends it. */
    fun write(number: String, text: String, whatsapp: Boolean): Boolean {
        val whole = PhoneNumberUtils.formatNumberToE164(number, Locale.getDefault().country)
        if (whatsapp && whole != null) return start(Intent(Intent.ACTION_VIEW, Uri.parse("https://wa.me/${whole.drop(1)}?text=${Uri.encode(text)}")))
        return start(Intent(Intent.ACTION_SENDTO, Uri.fromParts("smsto", number, null)).putExtra("sms_body", text))
    }

    /** The app with that name. */
    fun app(name: String): Intent? {
        val all = c.packageManager.queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0).map { plain(it.loadLabel(c.packageManager).toString()) to it.activityInfo.packageName }
        val n = plain(name)
        val at = all.firstOrNull { it.first == n } ?: all.firstOrNull { it.first.startsWith(n) } ?: all.firstOrNull { n.length > 3 && it.first.contains(n) } ?: return null
        return c.packageManager.getLaunchIntentForPackage(at.second)
    }

    fun go(place: String) = start(Intent(Intent.ACTION_VIEW, Uri.parse("geo:0,0?q=${Uri.encode(place)}")))
    fun net() = start(Intent(if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) Settings.Panel.ACTION_INTERNET_CONNECTIVITY else Settings.ACTION_WIFI_SETTINGS))
    fun bluetooth() = start(Intent(Settings.ACTION_BLUETOOTH_SETTINGS))
    fun web(text: String) = start(Intent(Intent.ACTION_VIEW, Uri.parse("https://www.google.com/search?q=${Uri.encode(text)}")))

    /** Google's assistant with the question, if it is here and takes it. */
    fun gemini(text: String): Intent? = Intent(Intent.ACTION_SEND).setType("text/plain").setPackage("com.google.android.apps.bard").putExtra(Intent.EXTRA_TEXT, text).takeIf { it.resolveActivity(c.packageManager) != null }

    private fun plain(s: String) = Normalizer.normalize(s.trim().lowercase(), Normalizer.Form.NFD).replace(Regex("\\p{M}+"), "")
}

/** What the microphone gives. */
interface Heard {
    fun part(text: String)
    fun loud(level: Float)
    fun said(text: String)
    /** Nobody spoke, or it was not understood. */
    fun nothing()
    fun failed()
}

/**
 * Voice to text, by the phone: inside it where it can, otherwise by the service of voice the person has. Folio keeps no
 * audio. On the main thread.
 * https://developer.android.com/reference/android/speech/SpeechRecognizer
 */
class Voice(private val c: Context, private val tongue: String, private val ears: Heard) : RecognitionListener {
    private var r: SpeechRecognizer? = null
    private var within = within(c)

    fun start() {
        stop()
        if (!within && !SpeechRecognizer.isRecognitionAvailable(c)) return ears.failed()
        r = runCatching { if (within && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) SpeechRecognizer.createOnDeviceSpeechRecognizer(c) else SpeechRecognizer.createSpeechRecognizer(c) }.getOrNull()?.also {
            it.setRecognitionListener(this)
            it.startListening(
                Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                    .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                    .putExtra(RecognizerIntent.EXTRA_LANGUAGE, tongue)
                    .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
                    .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true),
            )
        }
        if (r == null) ears.failed()
    }

    /** No more is said: what there is, now. */
    fun finish() { r?.stopListening() }

    fun stop() {
        r?.run { setRecognitionListener(null); cancel(); destroy() }
        r = null
    }

    private fun best(b: Bundle?) = b?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty()

    override fun onPartialResults(b: Bundle?) { best(b).let { if (it.isNotEmpty()) ears.part(it) } }
    override fun onResults(b: Bundle?) { best(b).let { if (it.isBlank()) ears.nothing() else ears.said(it) } }
    override fun onRmsChanged(db: Float) = ears.loud(((db + 2f) / 12f).coerceIn(0f, 1f))
    override fun onError(code: Int) {
        // The phone has not that language inside: the service of voice may.
        if (within && (code == LANGUAGE_NO || code == LANGUAGE_NOT_YET)) { within = false; return start() }
        if (code == SpeechRecognizer.ERROR_NO_MATCH || code == SpeechRecognizer.ERROR_SPEECH_TIMEOUT) ears.nothing() else ears.failed()
    }
    override fun onReadyForSpeech(b: Bundle?) {}
    override fun onBeginningOfSpeech() {}
    override fun onBufferReceived(b: ByteArray?) {}
    override fun onEndOfSpeech() {}
    override fun onEvent(type: Int, b: Bundle?) {}

    companion object {
        private const val LANGUAGE_NO = 12
        private const val LANGUAGE_NOT_YET = 13
        fun within(c: Context) = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && SpeechRecognizer.isOnDeviceRecognitionAvailable(c)
    }
}
