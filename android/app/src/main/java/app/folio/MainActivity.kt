package app.folio

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import app.folio.ui.App
import app.folio.ui.FolioTheme

class MainActivity : ComponentActivity() {
    private val phone: Phone by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        setContent { FolioTheme { App(phone) } }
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
