package app.folio

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioRecordingConfiguration
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.PlaybackParams
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.Process
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.MeetingAudio
import app.folio.core.RecordLook
import app.folio.core.RecordNow
import app.folio.core.Recording
import app.folio.core.Turn
import app.folio.core.tr
import app.folio.core.trWith
import kotlin.concurrent.thread

val RecordLook.live get() = this == RecordLook.RECORDING || this == RecordLook.PAUSED
val RecordLook.over get() = this == RecordLook.DONE || this == RecordLook.FAILED || this == RecordLook.DROPPED || this == RecordLook.KEPT

/** «1:02:07». */
fun clock(ms: Long): String = (ms / 1000).let { s -> if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60) }

/** The recording that goes on, one at a time, with the screens there or not. */
class Meets(private val app: FolioPhone) {
    var going: Recording? = null
        private set
    var now: RecordNow? by mutableStateOf(null)
        private set
    val lines = mutableStateListOf<Turn>()
    /** How loud it was, the last [BARS] times it was looked at. */
    var levels: List<Float> by mutableStateOf(List(BARS) { 0f })
        private set
    /** Another app has the microphone: Android gives silence. */
    var deaf by mutableStateOf(false)
    private val main = Handler(Looper.getMainLooper())
    private val look = Runnable { look() }

    /** From the interface's thread. */
    fun follow(r: Recording) {
        going = r
        now = r.now()
        lines.clear()
        levels = List(BARS) { 0f }
        deaf = false
        app.oye.hold("meeting", true)
        app.startForegroundService(Intent(app, Recorder::class.java))
        main.removeCallbacks(look)
        look()
    }

    private fun look() {
        val r = going ?: return
        val n = r.now()
        if (n.heard.toInt() > lines.size) lines.addAll(r.lines(lines.size.toUInt()))
        if (n.look.live) levels = levels.drop(1) + if (n.look == RecordLook.RECORDING) kotlin.math.sqrt(n.level.coerceIn(0f, 1f)) else 0f
        now = n
        if (!n.look.live) app.oye.hold("meeting", false)
        if (!n.look.over) main.postDelayed(look, 90)
    }

    fun pause(yes: Boolean) { going?.pause(yes); soon() }
    fun stop() { going?.stop(); soon() }
    fun refresh() = soon()
    /** No more of it goes to Quill Cloud. */
    fun stopHearing() { going?.stopHearing() }
    fun mark(kind: String, label: String = "") { going?.mark(kind, label); soon() }
    private fun soon() { now = going?.now() }

    /** What it came to was seen. */
    fun seen() {
        if (now?.look?.over != true) return
        app.folio.recordingSeen()
        going = null
        now = null
    }

    companion object { const val BARS = 32 }
}

/**
 * Keeps the microphone while Folio is not in front, and Folio awake until what was said is written.
 *
 * https://developer.android.com/develop/background-work/services/fgs/service-types#microphone
 */
class Recorder : Service() {
    private val meets get() = (application as FolioPhone).meets
    private val notices by lazy { getSystemService(NotificationManager::class.java) }
    private val awake by lazy { getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "folio:meeting") }
    private val main = Handler(Looper.getMainLooper())
    private var with: Recording? = null
    private var told: String? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        when (intent?.action) {
            PAUSE -> meets.pause(true)
            RESUME -> meets.pause(false)
            STOP -> meets.stop()
        }
        val r = meets.going
        val n = meets.now
        if (r == null || n == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (with !== r) {
            with = r
            told = null
            notices.createNotificationChannel(NotificationChannel(CHANNEL, tr("mobile-meetings"), NotificationManager.IMPORTANCE_LOW))
            val kind = if (Build.VERSION.SDK_INT < 30) 0 else if (n.look.live) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            if (Build.VERSION.SDK_INT >= 30) startForeground(ID, notice(n), kind) else startForeground(ID, notice(n))
            @Suppress("WakelockTimeout") if (!awake.isHeld) awake.acquire()
            if (n.look.live) thread(name = "microphone") { listen(r) }
            main.removeCallbacksAndMessages(null)
            tell()
        }
        return START_NOT_STICKY
    }

    /** Once a second: the notice, and the end. */
    private fun tell() {
        val n = with?.now() ?: return
        if (n.look.over) {
            ended(n)
            with = null
            if (Build.VERSION.SDK_INT >= 24) stopForeground(STOP_FOREGROUND_REMOVE)
            return stopSelf()
        }
        // The time runs by itself in it.
        val key = "${n.look} ${(n.done * 100).toInt()}"
        if (key != told) {
            told = key
            notices.notify(ID, notice(n))
        }
        main.postDelayed(::tell, 500)
    }

    private fun open() = PendingIntent.getActivity(this, 1, Intent(MainActivity.MEETING).setClass(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP), PendingIntent.FLAG_IMMUTABLE)

    private fun act(what: String, name: String, icon: Int) = Notification.Action.Builder(
        android.graphics.drawable.Icon.createWithResource(this, icon), tr(name),
        PendingIntent.getService(this, 0, Intent(this, Recorder::class.java).setAction(what), PendingIntent.FLAG_IMMUTABLE),
    ).build()

    /** Never what the meeting is called: anybody can read it. */
    private fun notice(n: RecordNow): Notification = Notification.Builder(this, CHANNEL)
        .setSmallIcon(R.drawable.n_mic)
        .setOngoing(true)
        .setOnlyAlertOnce(true)
        .setCategory(if (n.look.live) Notification.CATEGORY_CALL else Notification.CATEGORY_PROGRESS)
        .setVisibility(Notification.VISIBILITY_PUBLIC)
        .setContentIntent(open())
        .apply {
            when (n.look) {
                RecordLook.RECORDING -> {
                    setContentTitle(tr("mobile-recording"))
                    setUsesChronometer(true)
                    setWhen(System.currentTimeMillis() - n.elapsedMs)
                }
                RecordLook.PAUSED -> {
                    setContentTitle(tr("mobile-record-paused"))
                    setContentText(clock(n.elapsedMs))
                }
                else -> {
                    setContentTitle(tr(if (n.hears) "mobile-transcribing" else "mobile-meet-keeping"))
                    setProgress(100, (n.done * 100).toInt(), n.done <= 0f)
                }
            }
            if (n.look.live) {
                addAction(if (n.look == RecordLook.PAUSED) act(RESUME, "mobile-record-resume", R.drawable.n_mic) else act(PAUSE, "mobile-record-pause", R.drawable.n_pause))
                addAction(act(STOP, "mobile-record-stop", R.drawable.n_stop))
            }
            if (Build.VERSION.SDK_INT >= 31) setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        }
        .build()

    /** For whoever is looking at something else. */
    private fun ended(n: RecordNow) {
        val app = application as FolioPhone
        if (app.front || !app.reminders.allowed()) return
        notices.notify(ID + 1, Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.notice)
            .setContentTitle(tr(if (n.look == RecordLook.DONE) "mobile-meet-ready" else "mobile-meet-failed"))
            .setAutoCancel(true).setContentIntent(open()).build())
    }

    // -- the microphone

    private fun listen(r: Recording) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val buf = ByteArray(RATE / 10 * 2)
        var mic: AudioRecord? = null
        while (true) when (r.now().look) {
            RecordLook.RECORDING -> {
                val m = mic ?: microphone().also { mic = it }
                val n = m?.read(buf, 0, buf.size) ?: -1
                if (n > 0) r.feed(if (n == buf.size) buf else buf.copyOf(n))
                else {
                    // Somebody took it: it is asked for again.
                    mic?.release()
                    mic = null
                    meets.deaf = true
                    Thread.sleep(400)
                }
            }
            RecordLook.PAUSED -> {
                // Android's green light goes off.
                mic?.release()
                mic = null
                Thread.sleep(60)
            }
            else -> {
                mic?.release()
                return
            }
        }
    }

    private fun microphone(): AudioRecord? {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) return null
        val size = maxOf(AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT), RATE * 2)
        val m = try { AudioRecord(MediaRecorder.AudioSource.MIC, RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, size) } catch (_: Exception) { return null }
        if (m.state != AudioRecord.STATE_INITIALIZED) return null.also { m.release() }
        if (Build.VERSION.SDK_INT >= 29) m.registerAudioRecordingCallback(mainExecutor, object : AudioManager.AudioRecordingCallback() {
            override fun onRecordingConfigChanged(configs: List<AudioRecordingConfiguration>) {
                configs.firstOrNull { it.clientAudioSessionId == m.audioSessionId }?.let { meets.deaf = it.isClientSilenced }
            }
        })
        try { m.startRecording() } catch (_: IllegalStateException) { return null.also { m.release() } }
        if (m.recordingState != AudioRecord.RECORDSTATE_RECORDING) return null.also { m.release() }
        meets.deaf = false
        return m
    }

    /** Android lets a service like this one run some hours a day. */
    override fun onTimeout(startId: Int, fgsType: Int) = stopSelf()

    override fun onDestroy() {
        main.removeCallbacksAndMessages(null)
        if (awake.isHeld) awake.release()
        super.onDestroy()
    }

    companion object {
        const val RATE = 16_000
        private const val CHANNEL = "meetings"
        private const val ID = 7
        private const val PAUSE = "pause"
        private const val RESUME = "resume"
        private const val STOP = "stop"
    }
}

/** What was recorded, heard a piece at a time: an encrypted one is never whole anywhere. */
class Player(c: Context, private val audio: MeetingAudio, skip: Boolean = false) {
    /** Where nobody speaks for a while is not heard. */
    var skip by mutableStateOf(skip)
    private val main = Handler(Looper.getMainLooper())
    val length = audio.lengthMs()
    var playing by mutableStateOf(false)
        private set
    var at by mutableLongStateOf(0L)
        private set
    var speed by mutableFloatStateOf(1f)
        private set
    private val rate = audio.rate().toInt()
    private val channels = audio.channels().toInt()
    private val sounds = c.getSystemService(AudioManager::class.java)
    private val looks = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN).setAudioAttributes(looks).setOnAudioFocusChangeListener { if (it < 0) pause() }.build()
    /** Which time of playing is the good one: the threads of those before end by themselves. */
    @Volatile private var turn = 0

    fun toggle() = if (playing) pause() else play()

    fun pause() {
        turn++
        playing = false
        sounds.abandonAudioFocusRequest(focus)
    }

    fun seek(ms: Long) {
        at = ms.coerceIn(0, length)
        if (playing) start()
    }

    fun faster() {
        speed = when (speed) { 1f -> 1.25f; 1.25f -> 1.5f; 1.5f -> 2f; else -> 1f }
        if (playing) start()
    }

    private fun play() {
        if (sounds.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return
        if (at >= length - 200) at = 0
        playing = true
        start()
    }

    private fun start() {
        val mine = ++turn
        val from = at
        val pace = speed
        thread(name = "player") {
            val shape = if (channels == 1) AudioFormat.CHANNEL_OUT_MONO else AudioFormat.CHANNEL_OUT_STEREO
            val piece = rate / 5
            val track = AudioTrack.Builder().setAudioAttributes(looks)
                .setAudioFormat(AudioFormat.Builder().setSampleRate(rate).setChannelMask(shape).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build())
                .setBufferSizeInBytes(maxOf(AudioTrack.getMinBufferSize(rate, shape, AudioFormat.ENCODING_PCM_16BIT), piece * 2 * channels * 2)).build()
            try {
                if (pace != 1f) track.playbackParams = PlaybackParams().setSpeed(pace)
                track.play()
                val first = from * rate / 1000
                var next = first
                fun look() { if (mine == turn) at = (from + track.playbackHeadPosition.toLong() * 1000 / rate).coerceAtMost(length) }
                while (mine == turn) {
                    val b = audio.read(next.toULong(), piece.toUInt())
                    if (b.isEmpty()) break
                    if (track.write(b, 0, b.size) < 0) break
                    next += b.size / 2 / channels
                    look()
                    val on = if (skip) audio.quiet(at)?.takeIf { it > at + 400 } else null
                    if (on != null) {
                        main.post { if (mine == turn && playing) seek(on) }
                        return@thread
                    }
                }
                track.stop()
                var last = -1
                while (mine == turn && track.playbackHeadPosition < next - first && track.playbackHeadPosition != last) {
                    last = track.playbackHeadPosition
                    look()
                    Thread.sleep(150)
                }
                if (mine == turn) { at = 0; pause() }
            } catch (_: Exception) {
                if (mine == turn) pause()
            } finally {
                track.release()
            }
        }
    }
}
