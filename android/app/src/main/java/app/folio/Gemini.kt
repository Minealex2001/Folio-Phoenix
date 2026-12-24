package app.folio

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.folio.core.Nano
import app.folio.core.NanoAsk
import app.folio.core.NanoEnd
import app.folio.core.NanoInk
import com.google.mlkit.genai.common.DownloadStatus
import com.google.mlkit.genai.common.FeatureStatus
import com.google.mlkit.genai.common.GenAiException
import com.google.mlkit.genai.prompt.Candidate
import com.google.mlkit.genai.prompt.Generation
import com.google.mlkit.genai.prompt.TextPart
import com.google.mlkit.genai.prompt.generateContentRequest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

/** Whether this phone has Gemini Nano, and how far it is from answering. */
sealed interface Within {
    /** Nobody asked yet. */
    data object Unknown : Within
    data object No : Within
    data object Offered : Within
    /** `part`: 0 to 1, when it is known. */
    data class Coming(val part: Float?) : Within
    data object Here : Within
}

/**
 * Gemini Nano, which Android keeps and runs (AICore). What is asked does not leave the phone.
 * https://developers.google.com/ml-kit/genai/prompt/android
 */
class Gemini : Nano {
    var state: Within by mutableStateOf(Within.Unknown)
    /** The download stopped, and why. */
    var failed: Int? by mutableStateOf(null)
        private set

    private val model by lazy { Generation.getClient() }

    /** A phone without it can also throw what is not an exception: a service that is missing. */
    suspend fun look() {
        if (state is Within.Coming) return
        state = try {
            when (model.checkStatus()) {
                FeatureStatus.AVAILABLE -> Within.Here
                FeatureStatus.DOWNLOADABLE -> Within.Offered
                FeatureStatus.DOWNLOADING -> Within.Coming(null)
                else -> Within.No
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Throwable) {
            Within.No
        }
        if (state is Within.Coming) bring()
    }

    /** Android downloads it, for all the apps at once. */
    suspend fun bring() {
        failed = null
        state = Within.Coming(null)
        var whole = 0L
        try {
            model.download().collect {
                when (it) {
                    is DownloadStatus.DownloadStarted -> whole = it.bytesToDownload
                    is DownloadStatus.DownloadProgress -> state = Within.Coming(if (whole > 0) (it.totalBytesDownloaded.toFloat() / whole).coerceIn(0f, 1f) else null)
                    is DownloadStatus.DownloadFailed -> { failed = it.e.errorCode; state = Within.Offered }
                    DownloadStatus.DownloadCompleted -> state = Within.Here
                }
            }
            if (state is Within.Coming) { state = Within.Unknown; look() }
        } catch (e: CancellationException) {
            state = Within.Offered
            throw e
        } catch (e: Throwable) {
            failed = (e as? GenAiException)?.errorCode ?: 0
            state = Within.Offered
        }
    }

    override fun limit(): UInt = runCatching { runBlocking { model.getTokenLimit() } }.getOrDefault(0).coerceAtLeast(0).toUInt()

    override fun name(): String = runCatching { runBlocking { model.getBaseModelName() } }.getOrDefault("")

    override fun ask(ask: NanoAsk, ink: NanoInk): NanoEnd = try {
        runBlocking(Dispatchers.IO) { answer(ask, ink) }
    } catch (e: Throwable) {
        val why = (e as? GenAiException)?.errorCode
        when (why) {
            GenAiException.ErrorCode.REQUEST_TOO_LARGE -> NanoEnd.TooLong
            GenAiException.ErrorCode.BUSY, GenAiException.ErrorCode.PER_APP_BATTERY_USE_QUOTA_EXCEEDED -> NanoEnd.Wait("$why")
            // Only what kind of failure it was: never what was asked.
            else -> NanoEnd.Failed("${why ?: e.javaClass.simpleName}")
        }
    }

    private suspend fun answer(ask: NanoAsk, ink: NanoInk): NanoEnd = coroutineScope {
        val text = buildString {
            append(ask.system)
            for (t in ask.turns) append(if (t.mine) "\n\nUser: " else "\n\nAssistant: ").append(t.text)
            append("\n\nAssistant: ")
        }
        fun request(most: Int) = generateContentRequest(TextPart(text)) { temperature = ask.temperature.coerceIn(0f, 1f); maxOutputTokens = most }
        // Its own count of the words, which is not the core's: the answer gives way.
        val limit = model.getTokenLimit()
        val room = limit - model.countTokens(request(ask.most.toInt())).totalTokens
        if (limit > 0 && room < 200) return@coroutineScope NanoEnd.TooLong
        val asked = request(if (limit > 0) minOf(ask.most.toInt(), room) else ask.most.toInt())
        var cut = false
        val said = launch {
            model.generateContentStream(asked).collect {
                val c = it.candidates.firstOrNull() ?: return@collect
                if (c.text.isNotEmpty()) ink.more(c.text)
                if (c.finishReason == Candidate.FinishReason.MAX_TOKENS) cut = true
            }
        }
        // The person may stop it before its first word.
        val watch = launch { while (!ink.stopped()) delay(100); said.cancel() }
        said.join()
        watch.cancel()
        if (cut) NanoEnd.Cut else NanoEnd.Done
    }
}
