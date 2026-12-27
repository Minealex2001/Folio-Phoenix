package app.folio

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.SystemClock
import android.service.notification.NotificationListenerService
import android.util.LruCache
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.viewModelScope
import app.folio.core.MusicNow
import app.folio.core.MusicOrder
import app.folio.core.MusicRepeat
import app.folio.core.MusicShelf
import app.folio.core.MusicState
import app.folio.core.MusicTrack
import app.folio.core.MusicWords
import app.folio.core.Problem
import app.folio.core.Tunes
import app.folio.core.tr
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Android only says what sounds in other applications to who may see the notifications. Folio looks at none of them. */
class Hears : NotificationListenerService()

/** What sounds, whoever plays it. */
data class Sounds(
    /** Another application's, not the account's. */
    val other: Boolean,
    val title: String,
    val by: String,
    val track: MusicTrack?,
    val art: ImageBitmap?,
    val on: Boolean,
    val atMs: Long,
    /** 0: not known. */
    val ms: Long,
    val next: Boolean = true,
    val previous: Boolean = true,
    val seek: Boolean = ms > 0,
)

/**
 * Spotify, with the person's own application there, and what sounds in the other applications of the phone. It is of this
 * phone, not of a notebook. Spotify's rules: nothing of this goes to Quill nor to the assistant.
 */
class Music(private val phone: Phone, private val core: () -> Tunes) {
    private val tunes by lazy(core)
    private val scope: CoroutineScope get() = phone.viewModelScope
    private val context: Context get() = phone.getApplication<FolioPhone>()

    var state by mutableStateOf<MusicState?>(null)
        private set
    /** What the account plays, and when it was asked. */
    var far by mutableStateOf<MusicNow?>(null)
        private set
    private var farAt = 0L
    var now by mutableStateOf<Sounds?>(null)
        private set
    private var other: MediaController? = null
    private var art: Pair<Bitmap, ImageBitmap>? = null
    /** A song and whether the person likes it. */
    var liked by mutableStateOf<Pair<String, Boolean>?>(null)
        private set
    var words by mutableStateOf<Words?>(null)
        private set
    var queue by mutableStateOf<List<MusicTrack>?>(null)
        private set
    private var queueOf = ""
    /** The player, or its screen, is seen. */
    var seen = false
    private var asked = 0L
    /** Grows with each order: an answer from before it is of another moment. */
    private var orders = 0
    private var loop: Job? = null

    /** The words of `uri`. `failed`: why there are none. */
    class Words(val uri: String, val all: MusicWords? = null, val ready: Boolean = false, val failed: String? = null)

    fun follow() {
        loop?.cancel()
        loop = scope.launch {
            load()
            while (true) {
                tick()
                delay(1000)
            }
        }
    }

    fun rest() { loop?.cancel(); loop = null }

    suspend fun load() { state = withContext(Dispatchers.IO) { runCatching { tunes.state() }.getOrNull() } ?: state }

    val connected get() = state?.connected == true && state?.out == false

    /** Something asked of Spotify. What fails, in words. */
    suspend fun <T> ask(failed: (String) -> Unit = { phone.notice = it }, f: Tunes.() -> T): T? = try {
        withContext(Dispatchers.IO) { tunes.f() }
    } catch (e: Problem) {
        load()
        failed(e.said)
        null
    }

    private suspend fun tick() {
        if (connected) {
            val f = far
            val at = place()
            // Often while it sounds; little when there is nothing, and at once when the song is over.
            val every = when {
                f == null -> if (seen) 6 else 30
                f.on && at >= f.track.ms -> 1
                f.on -> 5
                seen -> 6
                else -> 15
            }
            if (asked == 0L || SystemClock.elapsedRealtime() - asked >= every * 1000) look()
        } else far = null
        other = if (state?.others == true) sessions() else null
        show()
    }

    /** Where the song is by now. */
    private fun place(): Long = far?.let { f -> if (f.on) (f.atMs + SystemClock.elapsedRealtime() - farAt).coerceAtMost(f.track.ms) else f.atMs } ?: 0

    private suspend fun look() {
        asked = SystemClock.elapsedRealtime()
        val was = orders
        var ok = true
        val r = ask({ ok = false }) { playing() }
        if (!ok || was != orders) return
        far = r
        farAt = SystemClock.elapsedRealtime()
        r?.track?.let { song(it) }
    }

    /** Whether it is liked, its words and what comes after, when it is another one. */
    private fun song(t: MusicTrack) {
        if (liked?.first != t.uri) {
            liked = t.uri to false
            scope.launch { ask({}) { likes(t.uri) }?.let { if (liked?.first == t.uri) liked = t.uri to it } }
        }
        if (seen) { wantWords(); wantQueue() }
    }

    fun wantWords() {
        val t = far?.track ?: return
        if (state?.lyrics != true || words?.uri == t.uri) return
        words = Words(t.uri)
        scope.launch {
            var why: String? = null
            val w = ask({ why = it }) { words(t) }
            if (words?.uri == t.uri) words = Words(t.uri, w, true, why)
        }
    }

    fun wantQueue() {
        val t = far?.track ?: return
        if (queueOf == t.uri) return
        queueOf = t.uri
        scope.launch { ask({}) { queue() }?.let { if (queueOf == t.uri) queue = it } }
    }

    // -- the other applications

    val allowed get() = context.packageName in NotificationManagerCompat.getEnabledListenerPackages(context)

    private fun sessions(): MediaController? {
        if (!allowed) return null
        val m = context.getSystemService(MediaSessionManager::class.java) ?: return null
        val all = runCatching { m.getActiveSessions(ComponentName(context, Hears::class.java)) }.getOrDefault(emptyList())
        return all.filter { it.packageName != context.packageName && !(connected && it.packageName == SPOTIFY) && title(it).isNotEmpty() }
            // The same one while it is as good as the others.
            .minByOrNull { (if (sounding(it)) 0 else 2) + (if (it.packageName == other?.packageName) 0 else 1) }
    }

    private fun title(c: MediaController) = c.metadata?.let { it.getString(MediaMetadata.METADATA_KEY_TITLE) ?: it.getString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE) }.orEmpty()
    private fun sounding(c: MediaController) = c.playbackState?.state.let { it == PlaybackState.STATE_PLAYING || it == PlaybackState.STATE_BUFFERING }

    private fun show() {
        val f = far
        val mine = f?.let { Sounds(false, it.track.name, it.track.artist, it.track, null, it.on, place(), it.track.ms) }
        val his = other?.let { c ->
            val m = c.metadata
            val p = c.playbackState
            val can = p?.actions ?: 0
            val name = runCatching { context.packageManager.run { getApplicationLabel(getApplicationInfo(c.packageName, 0)).toString() } }.getOrDefault("")
            val artist = m?.getString(MediaMetadata.METADATA_KEY_ARTIST).orEmpty()
            val ms = (m?.getLong(MediaMetadata.METADATA_KEY_DURATION) ?: 0).coerceAtLeast(0)
            val on = sounding(c)
            val at = p?.let { if (on && it.lastPositionUpdateTime > 0) it.position + ((SystemClock.elapsedRealtime() - it.lastPositionUpdateTime) * it.playbackSpeed).toLong() else it.position } ?: 0
            val pic = m?.getBitmap(MediaMetadata.METADATA_KEY_ART) ?: m?.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART)
            if (pic == null) art = null else if (art?.first !== pic) art = pic to pic.asImageBitmap()
            Sounds(true, title(c), listOf(artist, name).filter { it.isNotBlank() }.joinToString(" · "), null, art?.second, on, at.coerceAtLeast(0).let { if (ms > 0) it.coerceAtMost(ms) else it }, ms,
                can and PlaybackState.ACTION_SKIP_TO_NEXT != 0L, can and PlaybackState.ACTION_SKIP_TO_PREVIOUS != 0L, ms > 0 && can and PlaybackState.ACTION_SEEK_TO != 0L)
        }
        // What sounds; if nothing does, what is paused. The account goes first.
        now = if (mine != null && his != null && his.on && !mine.on) his else mine ?: his
    }

    // -- orders

    /** Told to the account's player, wherever it is; shown at once as it will be. */
    fun tell(what: MusicOrder, then: MusicNow.() -> MusicNow = { this }) {
        orders++
        val at = place()
        far = far?.copy(atMs = at)?.then()
        farAt = SystemClock.elapsedRealtime()
        asked = farAt
        show()
        scope.launch {
            ask { order(what) }
            // What Spotify says is still of before for a moment.
            delay(900)
            look()
            show()
        }
    }

    fun toggle() {
        val n = now ?: return
        if (n.other) { other?.transportControls?.let { if (n.on) it.pause() else it.play() }; return soon() }
        tell(if (n.on) MusicOrder.Pause else MusicOrder.Play) { copy(on = !n.on) }
    }

    fun skip(forward: Boolean) {
        val n = now ?: return
        if (n.other) { other?.transportControls?.let { if (forward) it.skipToNext() else it.skipToPrevious() }; return soon() }
        tell(if (forward) MusicOrder.Next else MusicOrder.Previous)
    }

    fun seek(ms: Long) {
        val n = now ?: return
        if (n.other) { other?.transportControls?.seekTo(ms); return soon() }
        tell(MusicOrder.Seek(ms)) { copy(atMs = ms) }
    }

    private fun soon() { scope.launch { delay(250); show() } }

    fun shuffle(on: Boolean) { queueOf = ""; tell(MusicOrder.Shuffle(on)) { copy(shuffle = on) } }
    fun repeat(how: MusicRepeat) = tell(MusicOrder.Repeat(how)) { copy(repeat = how) }
    fun volume(v: Int) = tell(MusicOrder.Volume(v.toUByte())) { copy(volume = v.toUByte()) }
    fun move(place: String) = tell(MusicOrder.Move(place))

    fun add(t: MusicTrack) {
        queueOf = ""
        scope.launch { if (ask { order(MusicOrder.Add(t.uri)); true } == true) phone.notice = tr("music-added") }
    }

    fun like(t: MusicTrack, on: Boolean) {
        val was = liked
        if (was?.first == t.uri) liked = t.uri to on
        scope.launch { if (ask { order(MusicOrder.Like(t.uri, on)); true } != true && liked?.first == t.uri) liked = was else if (on) phone.notice = tr("music-liked") }
    }

    fun play(f: Tunes.() -> Unit) {
        orders++
        queueOf = ""
        scope.launch {
            if (ask { f(); true } != true) return@launch
            delay(900)
            look()
            show()
        }
    }

    fun playAll(s: MusicShelf) = play { playShelf(s) }

    // -- the account

    fun lyrics(on: Boolean) { scope.launch { ask({}) { setLyrics(on) }; load(); if (on) wantWords() else words = null } }
    fun others(on: Boolean) { scope.launch { ask({}) { setOthers(on) }; load(); tick() } }

    suspend fun entered() {
        load()
        far = null
        look()
        show()
    }

    fun leave() {
        scope.launch {
            ask({}) { leave() }
            load()
            far = null; now = null; words = null; queue = null; liked = null; queueOf = ""
            pictures.evictAll()
            show()
        }
    }

    fun openSpotify() {
        val i = context.packageManager.getLaunchIntentForPackage(SPOTIFY) ?: Intent(Intent.ACTION_VIEW, android.net.Uri.parse("https://open.spotify.com"))
        runCatching { context.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }

    // -- covers: only in memory, as Spotify asks

    private val pictures = LruCache<String, ImageBitmap>(80)

    fun cover(address: String): ImageBitmap? = pictures.get(address)

    suspend fun bring(address: String): ImageBitmap? = cover(address) ?: withContext(Dispatchers.IO) {
        runCatching { tunes.picture(address) }.getOrNull()?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }?.asImageBitmap()?.also { pictures.put(address, it) }
    }

    companion object { const val SPOTIFY = "com.spotify.music" }
}
