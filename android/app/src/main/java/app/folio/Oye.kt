package app.folio

import android.Manifest
import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioRecordingConfiguration
import android.media.MediaRecorder
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.Process
import android.provider.Settings
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.WakeModel
import app.folio.core.tr
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** Sound as it comes: 16 bits, 16 kHz, one channel. */
interface Sound {
    /** How many bytes were written in [b]; none or fewer: there is no more. */
    fun read(b: ByteArray): Int
    fun end()
}

/** What has been said since the phrase, and what goes on being said, until whoever takes it has enough. Only in memory. */
class Tail(head: ByteArray) : Sound {
    private val all = ArrayBlockingQueue<ByteArray>(MOST)
    private var now = head
    private var at = 0
    /** Nobody wants more. */
    @Volatile var over = false
        private set
    /** Somebody has it. */
    @Volatile var taken = false

    /** `false`: there is no room, because nobody takes it. */
    fun more(b: ByteArray): Boolean = all.offer(b)

    override fun read(b: ByteArray): Int {
        if (over) return -1
        while (at == now.size) {
            if (over) return -1
            now = all.poll(100, TimeUnit.MILLISECONDS) ?: continue
            at = 0
        }
        val n = minOf(b.size, now.size - at)
        now.copyInto(b, 0, at, at + n)
        at += n
        return n
    }

    override fun end() { over = true; all.clear() }

    /** Pieces of a tenth of a second. */
    companion object { const val MOST = 100 }
}

/**
 * Listens for the phrase, in a thread of its own, without knowing what a telephone is: [open] gives the microphone, [ear] says how many
 * samples ago the phrase was ending, [held] whether somebody else in Folio has the microphone, and [heard] is given what was said.
 */
class Listener(
    private val open: () -> Sound?,
    private val ear: (ByteArray) -> Int?,
    private val forget: () -> Unit,
    private val held: () -> Boolean,
    private val tell: (Oye.At) -> Unit,
    private val heard: (Tail) -> Unit,
    /** How long nobody has to take what was said for it to be let go. */
    private val waits: Long = 6000,
) {
    @Volatile var on = true
    private var mic: Sound? = null
    /** The last seconds: the phrase is said to have ended in them. */
    private val last = ArrayDeque<ByteArray>()

    private fun shut() { mic?.end(); mic = null; last.clear() }

    fun run() {
        try {
            while (on) {
                if (held()) {
                    if (mic != null) { shut(); forget() }
                    tell(Oye.At.Held)
                    Thread.sleep(50)
                    continue
                }
                val m = mic ?: open()?.also { mic = it; forget() }
                val b = ByteArray(PIECE)
                val n = m?.read(b) ?: -1
                if (n <= 0) {
                    // Somebody took it: it is asked for again.
                    shut()
                    tell(Oye.At.Deaf)
                    Thread.sleep(1000)
                    continue
                }
                tell(Oye.At.Listening)
                val piece = if (n == b.size) b else b.copyOf(n)
                last.addLast(piece)
                if (last.size > KEPT) last.removeFirst()
                val back = ear(piece) ?: continue
                val all = last.fold(ByteArray(0)) { a, x -> a + x }
                val t = Tail(all.copyOfRange((all.size - back * 2).coerceAtLeast(0), all.size))
                last.clear()
                heard(t)
                pour(m!!, t)
                shut()
                forget()
            }
        } finally { shut() }
    }

    private fun pour(m: Sound, t: Tail) {
        val until = System.nanoTime() + waits * 1_000_000
        while (on && !t.over) {
            if (!t.taken && System.nanoTime() > until) return t.end()
            val b = ByteArray(PIECE)
            val n = m.read(b)
            if (n <= 0 || !t.more(if (n == b.size) b else b.copyOf(n))) return t.end()
        }
    }

    companion object {
        /** A tenth of a second. */
        const val PIECE = 3200
        /** Four seconds: the phrase, and the two that may go by until it is heard. */
        private const val KEPT = 40
    }
}

/**
 * «Oye Quill»: whether it is wanted, what it lacks, and how it is going. Nothing of what is heard leaves the memory.
 */
class Oye(private val app: FolioPhone) {
    enum class At { Off, Listening, Held, Deaf }
    /** What is asked of the person, in the order it is asked. */
    enum class Lack { Android, Model, Mic, Role, Window }

    /** How it is going, for whoever looks. */
    var at by mutableStateOf(At.Off)
        private set
    var model: WakeModel? by mutableStateOf(null)
    private val main = Handler(Looper.getMainLooper())
    private val holds = HashSet<String>()
    /** The microphone is free of it. */
    @Volatile var free = true
    @Volatile private var said: Tail? = null
    /** Another, in the tests. */
    var mic: (() -> Sound?)? = null
    var reads: () -> WakeModel = { app.folio.wakeModel() }

    /** Android 9 gives the microphone to only one app: this one would have it always. */
    val can get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q

    private fun may(p: String) = app.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED

    /** The first thing that is not there. `null`: it can listen. */
    fun lacks(): Lack? = when {
        !can || model?.able == false -> Lack.Android
        !may(Manifest.permission.RECORD_AUDIO) -> Lack.Mic
        model?.ready != true -> Lack.Model
        Assistant.chosen(app) == false -> Lack.Role
        // To open the window from behind. From Android 12 on it comes with being the assistant.
        !Settings.canDrawOverlays(app) -> Lack.Window
        else -> null
    }

    fun letWindow(c: Context) = runCatching { c.startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:${app.packageName}")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }

    /** What there is of the model, away from the interface's thread. */
    fun look(): WakeModel = reads().also { m -> main.post { model = m } }

    /** Brings the model, and then it listens. */
    fun get() {
        thread {
            app.folio.wakeGet()
            while (look().going) Thread.sleep(400)
            main.post(::go)
        }
    }

    fun turn(on: Boolean) {
        app.likes.oye(on)
        if (on) return if (model?.ready == true) go() else get()
        at = At.Off
        app.stopService(Intent(app, OyeService::class.java))
        app.getSystemService(NotificationManager::class.java).cancel(OyeService.ID)
        thread { app.folio.wakeStop(); look() }
    }

    /** The model goes from the phone. */
    fun drop() { thread { runCatching { app.folio.wakeDrop() }; look() } }

    /** It listens, if it is wanted and lacks nothing. Only with Folio in front: Android gives no microphone to what starts behind. */
    fun go() {
        if (!app.likes.oye || at == At.Listening || at == At.Held || at == At.Deaf || lacks() != null) return
        runCatching { app.startForegroundService(Intent(app, OyeService::class.java)) }
    }

    /** Folio is in front. */
    fun front() {
        if (!app.likes.oye) return
        thread { val m = reads(); main.post { model = m; go() } }
    }

    /** The phone started again, or Folio is new: it cannot listen by itself, and a touch is enough. */
    fun remind() {
        if (!app.likes.oye || at != At.Off) return
        val m = reads()
        main.post { model = m; if (at == At.Off && lacks() == null) app.getSystemService(NotificationManager::class.java).notify(OyeService.ID, OyeService.asleep(app)) }
    }

    fun tell(now: At) { if (now != at) main.post { at = now } }

    // -- who has the microphone

    /** Somebody else in Folio has it, or not any more. */
    fun hold(who: String, yes: Boolean) = synchronized(holds) { if (yes) holds.add(who) else holds.remove(who); Unit }
    val held get() = synchronized(holds) { holds.isNotEmpty() }

    fun lent(m: Sound): Sound { free = false; return object : Sound by m { override fun end() { m.end(); free = true } } }

    /** Until it has let go of it. */
    suspend fun settle() { repeat(20) { if (free) return; delay(25) } }

    // -- it was said

    fun heard(t: Tail) {
        said = t
        app.startActivity(Intent(app, AssistActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** What was said, for the window that it opens. */
    fun take(): Tail? = said?.also { said = null }?.takeUnless { it.over }?.also { it.taken = true }
}

/**
 * The microphone, with Folio behind. It starts with Folio in front or by a touch on its notice: from Android 14 on nothing else may, and
 * after the phone starts neither (https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start#wiu-restrictions).
 */
class OyeService : Service() {
    private val app get() = application as FolioPhone
    private val notices by lazy { getSystemService(NotificationManager::class.java) }
    private val awake by lazy { getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "folio:oye") }
    private val main = Handler(Looper.getMainLooper())
    private var listener: Listener? = null
    private var begun = false
    private var told: Oye.At? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        if (intent?.action == STOP) { app.oye.turn(false); stopSelf(); return START_NOT_STICKY }
        try {
            channel(this)
            if (Build.VERSION.SDK_INT >= 30) startForeground(ID, notice(Oye.At.Listening), ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE) else startForeground(ID, notice(Oye.At.Listening))
        } catch (e: Exception) {
            // Android does not let it now: opening Folio does.
            if (e !is SecurityException && e !is IllegalStateException) throw e
            notices.notify(ID, asleep(this, true))
            stopSelf()
            return START_NOT_STICKY
        }
        // It may be asked to start twice at once: one listens, or the other would go on after «Parar».
        if (!begun) {
            begun = true
            @Suppress("WakelockTimeout") if (!awake.isHeld) awake.acquire()
            app.oye.tell(Oye.At.Listening)
            thread(name = "oye-quill") { listen() }
        }
        // Not started again by Android, which would give it no microphone.
        return START_NOT_STICKY
    }

    private fun listen() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_AUDIO)
        val ear = app.folio.wakeOpen()
        if (ear == null) { main.post { stopSelf() }; return }
        val oye = app.oye
        val l = Listener(
            open = { (oye.mic?.invoke() ?: microphone())?.let { oye.lent(it) } }, ear = { ear.feed(it)?.toInt() }, forget = { ear.reset() }, held = { oye.held },
            tell = ::tell, heard = { t -> main.post { runCatching { oye.heard(t) }.onFailure { t.end() } } },
        )
        main.post { if (gone) l.on = false else listener = l }
        l.run()
        ear.destroy()
    }
    private var gone = false

    @Volatile private var silenced = false

    private fun tell(at: Oye.At) {
        val now = if (at == Oye.At.Listening && silenced) Oye.At.Deaf else at
        app.oye.tell(now)
        if (now == told) return
        told = now
        main.post { if (!gone) notices.notify(ID, notice(now)) }
    }

    @SuppressLint("MissingPermission")
    private fun microphone(): Sound? {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) return null
        val a = AudioSound.open(RECOGNITION, Mic.RATE * 2) ?: return null
        if (Build.VERSION.SDK_INT >= 29) a.watch(mainExecutor) { silenced = it }
        return a.takeIf { it.start() } ?: null.also { a.end() }
    }

    private fun notice(at: Oye.At): Notification = made(this)
        .setContentTitle(tr(when (at) { Oye.At.Held -> "assist-oye-held"; Oye.At.Deaf -> "assist-oye-deaf"; else -> "assist-oye-listens" }))
        .setOngoing(true)
        .setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE))
        .addAction(Notification.Action.Builder(Icon.createWithResource(this, R.drawable.n_stop), tr("assist-stop"), PendingIntent.getService(this, 0, Intent(this, OyeService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE)).build())
        .apply { if (Build.VERSION.SDK_INT >= 31) setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE) }
        .build()

    override fun onDestroy() {
        gone = true
        listener?.on = false
        app.oye.tell(Oye.At.Off)
        if (awake.isHeld) awake.release()
        super.onDestroy()
    }

    companion object {
        const val ID = 11
        private const val CHANNEL = "oye"
        const val STOP = "stop"
        private const val RECOGNITION = MediaRecorder.AudioSource.VOICE_RECOGNITION

        private fun channel(c: Context) = c.getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel(CHANNEL, "Oye Quill", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) })

        private fun made(c: Context) = Notification.Builder(c, CHANNEL).setSmallIcon(R.drawable.n_mic).setOnlyAlertOnce(true).setCategory(Notification.CATEGORY_SERVICE).setVisibility(Notification.VISIBILITY_PUBLIC)

        /** It has to be touched for it to listen. [folio]: by opening Folio. */
        fun asleep(c: Context, folio: Boolean = false): Notification {
            channel(c)
            val touch = if (folio) PendingIntent.getActivity(c, 1, Intent(c, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE)
                else PendingIntent.getForegroundService(c, 1, Intent(c, OyeService::class.java), PendingIntent.FLAG_IMMUTABLE)
            return made(c).setContentTitle(tr("assist-oye-asleep")).setContentText(tr("assist-oye-asleep-sub")).setAutoCancel(true).setContentIntent(touch).build()
        }
    }
}

/** The microphone of the phone. */
class AudioSound private constructor(private val a: AudioRecord) : Sound {
    fun start(): Boolean = runCatching { a.startRecording(); a.recordingState == AudioRecord.RECORDSTATE_RECORDING }.getOrDefault(false)

    /** Whether Android gives it silence: a call, or another app that is in front. https://developer.android.com/media/platform/sharing-audio-input */
    fun watch(by: java.util.concurrent.Executor, silent: (Boolean) -> Unit) {
        if (Build.VERSION.SDK_INT < 29) return
        silent(false)
        a.registerAudioRecordingCallback(by, object : AudioManager.AudioRecordingCallback() {
            override fun onRecordingConfigChanged(configs: List<AudioRecordingConfiguration>) {
                configs.firstOrNull { it.clientAudioSessionId == a.audioSessionId }?.let { silent(it.isClientSilenced) }
            }
        })
    }

    override fun read(b: ByteArray) = a.read(b, 0, b.size)
    override fun end() { runCatching { a.stop() }; a.release() }

    companion object {
        /** [room]: bytes that wait for whoever reads. */
        @SuppressLint("MissingPermission")
        fun open(from: Int, room: Int): AudioSound? = runCatching {
            val size = maxOf(AudioRecord.getMinBufferSize(Mic.RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT), room)
            val a = AudioRecord(from, Mic.RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, size)
            if (a.state != AudioRecord.STATE_INITIALIZED) { a.release(); null } else AudioSound(a)
        }.getOrNull()
    }
}
