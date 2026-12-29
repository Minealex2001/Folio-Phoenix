package app.folio

import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.service.voice.VoiceInteractionService
import android.service.voice.VoiceInteractionSession
import android.service.voice.VoiceInteractionSessionService
import android.speech.RecognitionService
import android.speech.SpeechRecognizer

/**
 * Folio as the assistant of the phone, from Android 12 on (`res/values-v31/bools.xml`). While it is the one that was chosen, Android keeps this
 * service up, also after the phone starts, and lends it what it takes to hear from behind and to open its window (`BIND_INCLUDE_CAPABILITIES`,
 * `BIND_ALLOW_BACKGROUND_ACTIVITY_STARTS`): it needs no service in front, and so there is no notice. The dot of the microphone is always seen.
 * https://developer.android.com/reference/android/service/voice/VoiceInteractionService
 * https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android16-release/services/voiceinteraction/java/com/android/server/voiceinteraction/VoiceInteractionManagerServiceImpl.java
 * On 10 and 11 it would replace the voice recognition of all the other apps: there it is the activity that is chosen.
 */
class QuillService : VoiceInteractionService() {
    private val app get() = application as FolioPhone
    private var hearing: Hearing? = null

    override fun onReady() {
        super.onReady()
        // What is on the screen is nobody's business.
        runCatching { setDisabledShowContext(VoiceInteractionSession.SHOW_WITH_ASSIST or VoiceInteractionSession.SHOW_WITH_SCREENSHOT) }
        up()
    }

    fun up() {
        app.oye.bound = this
        // That of the notice, if it was the one that heard.
        app.stopService(Intent(app, OyeService::class.java))
        app.oye.tell(Oye.At.Off)
        app.oye.front()
    }

    fun listen() { if (hearing == null) hearing = Hearing(app, fails = ::deaf).also { it.start() } }

    fun deaf() { hearing?.end(); hearing = null }

    private fun down() { deaf(); if (app.oye.bound === this) app.oye.bound = null }

    override fun onShutdown() { down(); super.onShutdown() }
    override fun onDestroy() { down(); super.onDestroy() }

    /** The button of some earphones, with the phone locked. */
    override fun onLaunchVoiceAssistFromKeyguard() { runCatching { startActivity(QuillSession.window(this)) } }
}

/** What the button of the phone opens: the window of always. */
class QuillSessions : VoiceInteractionSessionService() {
    override fun onNewSession(args: Bundle?): VoiceInteractionSession = QuillSession(this)
}

class QuillSession(c: Context) : VoiceInteractionSession(c) {
    override fun onPrepareShow(args: Bundle?, showFlags: Int) { setUiEnabled(false) }

    override fun onShow(args: Bundle?, showFlags: Int) {
        super.onShow(args, showFlags)
        runCatching { context.startActivity(window(context)) }
        Handler(Looper.getMainLooper()).post(::finish)
    }

    companion object {
        fun window(c: Context): Intent = Intent(c, AssistActivity::class.java).setAction(Intent.ACTION_ASSIST).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }
}

/** Android wants one named beside the assistant. This recognises nothing, and no other app is offered it. */
class NoRecogniser : RecognitionService() {
    override fun onStartListening(i: Intent?, to: Callback?) { runCatching { to?.error(SpeechRecognizer.ERROR_CLIENT) } }
    override fun onCancel(to: Callback?) {}
    override fun onStopListening(to: Callback?) {}
}
