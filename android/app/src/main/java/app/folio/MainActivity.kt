package app.folio

import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import app.folio.ui.App
import app.folio.ui.FolioTheme

class MainActivity : ComponentActivity() {
    private val phone: Phone by viewModels()

    override fun attachBaseContext(c: android.content.Context) = super.attachBaseContext(sized(c))

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) follow(intent)
        setContent {
            // What a notebook with a password says does not stay in the list of open apps.
            val secret = phone.secret
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) LaunchedEffect(secret) { setRecentsScreenshotEnabled(!secret) }
            FolioTheme(phone.likes) { key(phone.spoken) { App(phone) } }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        follow(intent)
    }

    /** A notice was touched, or another app shared something. */
    private fun follow(intent: Intent) {
        if (intent.action == Intent.ACTION_VIEW) {
            if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) intent.dataString?.let { if (it.startsWith("folio:", true)) phone.follow(it) else phone.people.link(it) }
            return
        }
        if (intent.action == UPDATE) { if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) phone.renew.show(); return }
        sentIn(intent)?.let { phone.sent = it; return }
        if (intent.action in ASKED && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) return phone.ask(intent.action!!, intent.getStringExtra(WHICH), intent.getStringExtra(INTO))
        phone.goTo(intent.getStringExtra(Reminders.NOTEBOOK) ?: return, intent.getStringExtra(Reminders.PAGE) ?: return, intent.getStringExtra(Reminders.DAY)?.ifEmpty { null })
    }

    override fun dispatchTouchEvent(ev: android.view.MotionEvent): Boolean {
        app.folio.ui.PenButton.right(ev)
        return super.dispatchTouchEvent(ev)
    }

    override fun dispatchKeyEvent(event: android.view.KeyEvent): Boolean = phone.key(event) || super.dispatchKeyEvent(event)

    override fun onStop() {
        super.onStop()
        (application as FolioPhone).front = false
        phone.left()
    }

    override fun onStart() {
        super.onStart()
        (application as FolioPhone).front = true
        (application as FolioPhone).oye.front()
        phone.back()
    }

    companion object {
        const val TASK = "app.folio.TASK"
        const val PAGE = "app.folio.PAGE"
        const val SEARCH = "app.folio.SEARCH"
        const val TASKS = "app.folio.TASKS"
        const val MEETING = "app.folio.MEETING"
        const val QUILL = "app.folio.QUILL"
        /** A conversation of Quill: [WHICH]. */
        const val CHAT = "app.folio.CHAT"
        const val WHICH = "which"
        /** Quill: writing, with a photograph, speaking. */
        const val ASK = "app.folio.ASK"
        const val ASK_PHOTO = "app.folio.ASK_PHOTO"
        const val ASK_VOICE = "app.folio.ASK_VOICE"
        const val DICTATE = "app.folio.DICTATE"
        const val SHOT = "app.folio.SHOT"
        /** A new meeting, before it is recorded. */
        const val RECORD = "app.folio.RECORD"
        const val EVENT = "app.folio.EVENT"
        /** There is a newer Folio: from its notice. */
        const val UPDATE = "app.folio.UPDATE"
        /** The notebook it is asked of. Without it, the open one. */
        const val INTO = "into"
        private val ASKED = setOf(TASK, PAGE, SEARCH, TASKS, MEETING, QUILL, CHAT, ASK, ASK_PHOTO, ASK_VOICE, DICTATE, SHOT, RECORD, EVENT)
    }
}
