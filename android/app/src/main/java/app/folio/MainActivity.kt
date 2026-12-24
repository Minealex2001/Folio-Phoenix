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
        phone.goTo(intent.getStringExtra(Reminders.NOTEBOOK) ?: return, intent.getStringExtra(Reminders.PAGE) ?: return)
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
}
