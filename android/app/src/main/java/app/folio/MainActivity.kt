package app.folio

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.key
import app.folio.ui.App
import app.folio.ui.FolioTheme

class MainActivity : ComponentActivity() {
    private val phone: Phone by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) follow(intent)
        setContent { FolioTheme(phone.likes) { key(phone.spoken) { App(phone) } } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        follow(intent)
    }

    /** A notice was touched, or another app shared something. */
    private fun follow(intent: Intent) {
        sentIn(intent)?.let { phone.sent = it; return }
        if (intent.action in ASKED && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) return phone.ask(intent.action!!)
        phone.goTo(intent.getStringExtra(Reminders.NOTEBOOK) ?: return, intent.getStringExtra(Reminders.PAGE) ?: return, intent.getStringExtra(Reminders.DAY)?.ifEmpty { null })
    }

    override fun dispatchTouchEvent(ev: android.view.MotionEvent): Boolean {
        app.folio.ui.PenButton.right(ev)
        return super.dispatchTouchEvent(ev)
    }

    override fun onStop() {
        super.onStop()
        phone.page?.flush()
    }

    override fun onStart() {
        super.onStart()
        phone.back()
    }

    companion object {
        const val TASK = "app.folio.TASK"
        const val PAGE = "app.folio.PAGE"
        const val SEARCH = "app.folio.SEARCH"
        const val TASKS = "app.folio.TASKS"
        private val ASKED = setOf(TASK, PAGE, SEARCH, TASKS)
    }
}
