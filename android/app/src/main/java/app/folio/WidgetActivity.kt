package app.folio

import android.appwidget.AppWidgetManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.lifecycleScope
import app.folio.core.NotebookHere
import app.folio.ui.FolioTheme
import app.folio.ui.WidgetSheet
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A board or a page that a widget can show. */
class Pickable(val notebook: String, val page: String, val block: String, val title: String, val icon: String?, val inside: String?)

/** What can be chosen, once read. */
class Choices(val notebooks: List<NotebookHere>, val boards: List<Pickable>, val pages: List<Pickable>)

/**
 * How a widget is: when it is put on the screen, and with its gear.
 * https://developer.android.com/develop/ui/views/appwidgets/configuration
 */
class WidgetActivity : ComponentActivity() {
    var choices: Choices? by mutableStateOf(null)
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val app = application as FolioPhone
        val id = intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        // Until it says otherwise, a widget being put is not.
        setResult(RESULT_CANCELED, said(id))
        val kind = app.widgets.kind(id) ?: return finish()
        lifecycleScope.launch { choices = withContext(app.calls) { read(app, kind) } }
        setContent {
            FolioTheme(app.likes) { choices?.let { WidgetSheet(kind, app.widgets.wish(id), it, ::finish) { w -> done(app, id, w) } } }
        }
    }

    private fun said(id: Int) = Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)

    private fun done(app: FolioPhone, id: Int, w: Wish) {
        app.widgets.wish(id, w)
        setResult(RESULT_OK, said(id))
        // Android does not ask for its picture when it is put from here. It goes on after this window.
        CoroutineScope(app.calls).launch { app.widgets.fill() }
        finish()
    }

    private fun read(app: FolioPhone, kind: Kind): Choices {
        val here = app.folio.notebooksHere()
        val boards = ArrayList<Pickable>()
        val pages = ArrayList<Pickable>()
        if (kind == Kind.Tasks || kind == Kind.Page) for (n in here) if (!n.locked) runCatching {
            app.folio.aside(n.id)?.use { nb ->
                if (kind == Kind.Tasks) nb.boards().mapTo(boards) { Pickable(n.id, it.page, it.block, it.title, null, n.name) }
                else nb.tree().let { t -> val names = t.associate { it.id to it.title }; t.filter { !it.section }.mapTo(pages) { Pickable(n.id, it.id, "", it.title, it.icon, names[it.parent]) } }
            }
        }
        return Choices(here, boards, pages)
    }

    override fun finish() {
        super.finish()
        @Suppress("DEPRECATION") overridePendingTransition(0, 0)
    }
}
