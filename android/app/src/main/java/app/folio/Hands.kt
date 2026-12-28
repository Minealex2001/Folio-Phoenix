package app.folio

import android.annotation.SuppressLint
import android.app.Activity
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.SearchManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.location.Location
import android.location.LocationManager
import android.media.AudioFormat
import android.media.AudioManager
import android.media.MediaRecorder
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.provider.AlarmClock
import android.provider.ContactsContract.CommonDataKinds.Phone as Number
import android.provider.MediaStore
import android.provider.Settings
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.system.Os
import android.telephony.PhoneNumberUtils
import android.telephony.SmsManager
import android.telephony.SubscriptionManager
import android.telephony.TelephonyManager
import android.view.KeyEvent
import app.folio.core.MediaKey
import app.folio.core.Via
import java.text.Normalizer
import java.util.Locale
import kotlin.concurrent.thread
import kotlin.math.log10
import kotlin.math.sqrt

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

    /** Those that are here, in the order they are offered. Any other, by what Android shares with. */
    fun ways(): List<Via> = listOfNotNull(Via.WHATS_APP.takeIf { here(WHATSAPP) != null }, Via.SMS.takeIf { sms() }, Via.TELEGRAM.takeIf { here(TELEGRAM) != null }, Via.SHARE)

    private fun here(names: List<String>) = names.firstOrNull { runCatching { c.packageManager.getPackageInfo(it, 0) }.isSuccess }
    private fun sms() = c.packageManager.hasSystemFeature(if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) PackageManager.FEATURE_TELEPHONY_MESSAGING else PackageManager.FEATURE_TELEPHONY)

    /** The number as the whole world writes it. `null`: it cannot be known. */
    private fun whole(number: String?) = number?.let { PhoneNumberUtils.formatNumberToE164(it, c.getSystemService(TelephonyManager::class.java)?.simCountryIso?.uppercase()?.ifEmpty { null } ?: Locale.getDefault().country) }

    /**
     * It is left written in the other app: the person sends it. Without a number, WhatsApp asks to whom.
     * https://faq.whatsapp.com/5913398998672934 and https://core.telegram.org/api/links
     */
    fun write(number: String?, text: String, via: Via): Boolean {
        val n = whole(number)?.drop(1)
        val t = Uri.encode(text)
        fun link(u: String, to: String?) = start(Intent(Intent.ACTION_VIEW, Uri.parse(u)).setPackage(to))
        return when (via) {
            Via.WHATS_APP -> link("https://wa.me/${n.orEmpty()}?text=$t", here(WHATSAPP))
            Via.TELEGRAM -> if (n != null) link("tg://resolve?phone=$n&text=$t", here(TELEGRAM)) else share(text, here(TELEGRAM))
            Via.SMS -> start(Intent(Intent.ACTION_SENDTO, Uri.fromParts("smsto", number.orEmpty(), null)).putExtra("sms_body", text))
            Via.SHARE -> share(text, null)
        }
    }

    private fun share(text: String, to: String?): Boolean {
        val i = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
        return start(if (to != null) i.setPackage(to) else Intent.createChooser(i, null))
    }

    /** By the card the phone sends its messages with. */
    @Suppress("DEPRECATION")
    fun texts(): SmsManager {
        val by = SubscriptionManager.getDefaultSmsSubscriptionId()
        val any = by == SubscriptionManager.INVALID_SUBSCRIPTION_ID
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) return c.getSystemService(SmsManager::class.java).let { if (any) it else it.createForSubscriptionId(by) }
        return if (any) SmsManager.getDefault() else SmsManager.getSmsManagerForSubscriptionId(by)
    }

    /** Sent by Folio. [then]: whether the phone says that it went, in the main thread. */
    @SuppressLint("UnspecifiedRegisterReceiverFlag")
    fun send(number: String, text: String, then: (Boolean) -> Unit) {
        val name = "app.folio.SENT.${System.nanoTime()}"
        val (m, parts) = runCatching { texts().let { it to it.divideMessage(text) } }.getOrNull() ?: return then(false)
        var left = parts.size
        var went = true
        val ears = object : BroadcastReceiver() {
            override fun onReceive(x: Context, i: Intent) {
                went = went && resultCode == Activity.RESULT_OK
                if (--left == 0) { runCatching { c.unregisterReceiver(this) }; then(went) }
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) c.registerReceiver(ears, IntentFilter(name), Context.RECEIVER_NOT_EXPORTED) else c.registerReceiver(ears, IntentFilter(name))
        val told = ArrayList(parts.indices.map { PendingIntent.getBroadcast(c, it, Intent(name).setPackage(c.packageName), PendingIntent.FLAG_ONE_SHOT or PendingIntent.FLAG_IMMUTABLE) })
        runCatching { m.sendMultipartTextMessage(number, null, parts, told, null) }.onFailure { runCatching { c.unregisterReceiver(ears) }; then(false) }
    }

    /** Where the phone is, more or less, once. Only the name of the city goes on from here (`cityNear`). */
    @SuppressLint("MissingPermission")
    fun where(then: (Location?) -> Unit) {
        val m = c.getSystemService(LocationManager::class.java)
        val from = listOf("fused", LocationManager.NETWORK_PROVIDER, LocationManager.PASSIVE_PROVIDER, LocationManager.GPS_PROVIDER).filter { it in m.allProviders }
        val last = from.mapNotNull { runCatching { m.getLastKnownLocation(it) }.getOrNull() }.maxByOrNull { it.time }
        if (last != null && System.currentTimeMillis() - last.time < 30 * 60_000) return then(last)
        val by = from.firstOrNull { it != LocationManager.PASSIVE_PROVIDER && runCatching { m.isProviderEnabled(it) }.getOrDefault(false) }
        if (by == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return then(last)
        val enough = CancellationSignal()
        var said = false
        fun say(l: Location?) { if (!said) { said = true; then(l) } }
        Handler(Looper.getMainLooper()).postDelayed({ if (!said) { enough.cancel(); say(last) } }, 6000)
        runCatching { m.getCurrentLocation(by, enough, c.mainExecutor) { say(it ?: last) } }.onFailure { say(last) }
    }

    /** The app with that name. */
    fun app(name: String): Intent? {
        val all = c.packageManager.queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0).map { plain(it.loadLabel(c.packageManager).toString()) to it.activityInfo.packageName }
        val n = plain(name)
        val at = all.firstOrNull { it.first == n } ?: all.firstOrNull { it.first.startsWith(n) } ?: all.firstOrNull { n.length > 3 && it.first.contains(n) } ?: return null
        return c.packageManager.getLaunchIntentForPackage(at.second)
    }

    /** Whether that is the app of the photographs. */
    fun camera(i: Intent) = Intent(MediaStore.INTENT_ACTION_STILL_IMAGE_CAMERA).resolveActivity(c.packageManager)?.packageName.let { it != null && it == (i.`package` ?: i.component?.packageName) }

    fun go(place: String) = start(Intent(Intent.ACTION_VIEW, Uri.parse("geo:0,0?q=${Uri.encode(place)}")))
    fun net() = start(Intent(if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) Settings.Panel.ACTION_INTERNET_CONNECTIVITY else Settings.ACTION_WIFI_SETTINGS))
    fun bluetooth() = start(Intent(Settings.ACTION_BLUETOOTH_SETTINGS))
    fun web(text: String) = start(Intent(Intent.ACTION_VIEW, Uri.parse("https://www.google.com/search?q=${Uri.encode(text)}")))

    /** Google's assistant with the question, if it is here and takes it. */
    fun gemini(text: String): Intent? = Intent(Intent.ACTION_SEND).setType("text/plain").setPackage("com.google.android.apps.bard").putExtra(Intent.EXTRA_TEXT, text).takeIf { it.resolveActivity(c.packageManager) != null }

    companion object {
        private val WHATSAPP = listOf("com.whatsapp", "com.whatsapp.w4b")
        private val TELEGRAM = listOf("org.telegram.messenger", "org.telegram.messenger.web")
    }
}

/** To compare what is said with what is written: no capitals, no accents. */
fun plain(s: String) = Normalizer.normalize(s.trim().lowercase(), Normalizer.Form.NFD).replace(Regex("\\p{M}+"), "")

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
 *
 * [mine]: from Android 13 on, Folio opens the microphone and hands the sound over (`EXTRA_AUDIO_SOURCE`), so that nothing
 * beeps but its own sounds. Not all the recognisers take it: where it is not read, it goes back to the usual way and
 * says so in [gaveUp].
 *
 * [first]: what was already being said when it was opened («Oye Quill, pon…»), with what goes on being said. [clean] takes off what is
 * not of the order: while nothing is left, nothing has been said. [waits]: how long it is waited for.
 */
class Voice(private val c: Context, private val tongue: String, private val ears: Heard, mine: Boolean = false, private val gaveUp: () -> Unit = {}, private var first: Sound? = null, private val waits: Long = 8000, private val clean: (String) -> String = { it }) : RecognitionListener {
    private var r: SpeechRecognizer? = null
    private var within = within(c)
    private var own = mine && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
    private var mic: Mic? = null
    private val main = Handler(Looper.getMainLooper())
    private var last = ""
    /** Something was said near the microphone. */
    private var noise = false
    /** It was given what had been said before. */
    private var given = false

    fun start() {
        stop()
        last = ""
        noise = false
        val said = first
        first = null
        // The recogniser will want the microphone for itself.
        if (!own) said?.end()
        given = own && said != null
        if (!within && !SpeechRecognizer.isRecognitionAvailable(c)) return ears.failed()
        r = runCatching { if (within && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) SpeechRecognizer.createOnDeviceSpeechRecognizer(c) else SpeechRecognizer.createSpeechRecognizer(c) }.getOrNull()?.also {
            it.setRecognitionListener(this)
            val i = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE, tongue)
                .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
                .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
            if (own && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) mic = Mic.open(said) { l -> main.post { if (mic != null) { if (l > .45f) noise = true; ears.loud(l) } } }?.also { m ->
                i.putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE, m.out)
                    .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_CHANNEL_COUNT, 1)
                    .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_ENCODING, AudioFormat.ENCODING_PCM_16BIT)
                    .putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_SAMPLING_RATE, Mic.RATE)
            }
            it.startListening(i)
        }
        if (r == null) ears.failed()
        // Whatever it does, a silence this long is the end.
        else if (mic != null) main.postDelayed(silence, waits)
    }

    /** No more is said: what there is, now. */
    fun finish() { main.removeCallbacks(silence); if (mic != null) shutMic() else r?.stopListening() }

    fun stop() {
        first?.end()
        first = null
        main.removeCallbacks(silence)
        main.removeCallbacks(unread)
        shutMic()
        r?.run { setRecognitionListener(null); cancel(); destroy() }
        r = null
    }

    private fun shutMic() { mic?.end(); mic = null }

    private val silence = Runnable { finish() }
    private val unread = Runnable { if (mic?.read == false) usual() }

    /** The recogniser opens the microphone itself, now and from now on. */
    private fun usual() { own = false; gaveUp(); start() }

    private fun best(b: Bundle?) = b?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull().orEmpty()

    override fun onPartialResults(b: Bundle?) {
        val t = clean(best(b))
        if (t.isEmpty() || t == last) return
        last = t
        ears.part(t)
        if (mic != null) { main.removeCallbacks(silence); main.postDelayed(silence, 1400) }
    }
    override fun onResults(b: Bundle?) { main.removeCallbacks(silence); shutMic(); clean(best(b)).ifBlank { last }.let { if (it.isBlank()) ears.nothing() else ears.said(it) } }
    override fun onRmsChanged(db: Float) { if (mic == null) ears.loud(((db + 2f) / 12f).coerceIn(0f, 1f)) }
    override fun onError(code: Int) {
        val gave = own
        shutMic()
        main.removeCallbacks(silence)
        main.removeCallbacks(unread)
        // The phone has not that language inside: the service of voice may.
        if (within && (code == LANGUAGE_NO || code == LANGUAGE_NOT_YET)) { within = false; return start() }
        if (gave && (code == SpeechRecognizer.ERROR_AUDIO || code == SpeechRecognizer.ERROR_CLIENT)) return usual()
        if (code == SpeechRecognizer.ERROR_NO_MATCH || code == SpeechRecognizer.ERROR_SPEECH_TIMEOUT) {
            if (last.isNotBlank()) return ears.said(last)
            // It was spoken and not a word came: perhaps it does not listen to what it is handed. Another time, the usual way.
            if (gave && noise && !given) { own = false; gaveUp() }
            ears.nothing()
        } else ears.failed()
    }
    override fun onReadyForSpeech(b: Bundle?) { if (mic != null) main.postDelayed(unread, 800) }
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

/** The microphone, poured into a pipe. Nothing of it stays. */
class Mic private constructor(private val a: Sound, val out: ParcelFileDescriptor, private val into: ParcelFileDescriptor, private val loud: (Float) -> Unit) {
    @Volatile private var on = true
    @Volatile private var given = 0L
    /** Whether somebody takes what is given: if not, it stops when the pipe is full. */
    val read get() = given > ROOM + 2 * PIECE

    private fun pour() {
        runCatching {
            ParcelFileDescriptor.AutoCloseOutputStream(into).use { o ->
                val b = ByteArray(PIECE)
                while (on) {
                    val n = a.read(b)
                    if (n <= 0) break
                    var sum = 0.0
                    for (i in 0 until n - 1 step 2) { val s = ((b[i + 1].toInt() shl 8) or (b[i].toInt() and 0xFF)).toDouble(); sum += s * s }
                    // From a quiet room to somebody speaking near.
                    loud(((20 * log10(sqrt(sum / (n / 2)).coerceAtLeast(1.0) / 32768) + 52) / 34).toFloat().coerceIn(0f, 1f))
                    o.write(b, 0, n)
                    given += n
                }
            }
        }
        a.end()
    }

    fun end() {
        on = false
        // The recogniser has its own copy; without readers, a write that waited fails and the thread ends.
        runCatching { out.close() }
    }

    companion object {
        const val RATE = 16000
        private const val PIECE = 1280
        private const val ROOM = 8192
        private const val F_SETPIPE_SZ = 1031

        /** [from]: instead of the microphone. */
        fun open(from: Sound? = null, loud: (Float) -> Unit): Mic? = runCatching {
            val a = from ?: AudioSound.open(MediaRecorder.AudioSource.VOICE_RECOGNITION, PIECE * 8)?.also { it.start() } ?: return null
            val (out, into) = ParcelFileDescriptor.createPipe()
            // Small, to know soon whether it is read.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) runCatching { Os.fcntlInt(into.fileDescriptor, F_SETPIPE_SZ, ROOM) }
            Mic(a, out, into, loud).also { thread(name = "folio-mic") { it.pour() } }
        }.getOrNull()
    }
}
