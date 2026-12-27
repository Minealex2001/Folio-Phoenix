package app.folio

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.viewModelScope
import app.folio.core.Carrying
import app.folio.core.CopyAt
import app.folio.core.Folio
import app.folio.core.Problem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** Something long under way: how far it is, and the way to stop it. */
class Work(private val phone: Phone) {
    var job: Carrying? by mutableStateOf(null)
        private set
    /** `null`: it is not known yet. */
    var part by mutableStateOf<Float?>(null)
        private set
    val busy get() = job != null

    fun <T> go(failed: (String) -> Unit, f: Folio.(Carrying) -> T, then: (T) -> Unit) {
        if (busy) return
        val j = Carrying()
        job = j
        part = null
        val look = phone.viewModelScope.launch { while (true) { delay(150); part = j.part() } }
        phone.viewModelScope.launch {
            // Not where the screens ask: they go on meanwhile.
            val r = runCatching { withContext(Dispatchers.IO) { phone.getApplication<FolioPhone>().folio.f(j) } }
            look.cancel()
            job = null
            r.onSuccess(then).onFailure { e -> if (e is Problem) { if (!j.stopped()) failed(e.said) } else throw e }
        }
    }

    fun stop() { job?.stop() }
}

/** Folders and files the person chooses in Android's own list. */
object Carry {
    private class Entry(val id: String, val name: String, val folder: Boolean)

    private fun inside(c: Context, tree: Uri, of: String): List<Entry> {
        val out = ArrayList<Entry>()
        c.contentResolver.query(DocumentsContract.buildChildDocumentsUriUsingTree(tree, of), arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_MIME_TYPE), null, null, null)?.use {
            while (it.moveToNext()) out += Entry(it.getString(0), it.getString(1).orEmpty(), it.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR)
        }
        return out
    }

    /** What the folder is called. */
    fun name(c: Context, tree: Uri): String? = runCatching {
        c.contentResolver.query(DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree)), arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
    }.getOrNull()

    /** The whole folder, copied to a place of ours. `null`: something of it cannot be read. */
    fun folder(c: Context, tree: Uri): File? = runCatching {
        val to = Lent.out(c, name(c, tree) ?: "folder").apply { mkdirs() }
        fun copy(of: String, into: File, deep: Int) {
            for (e in inside(c, tree, of)) {
                val at = File(into, e.name.replace('/', '_'))
                // Never out of its place, whatever the other app says it is called.
                if (e.name.isEmpty() || e.name == "." || e.name == "..") continue
                if (e.folder) { if (deep < 40) copy(e.id, at.apply { mkdirs() }, deep + 1) }
                else c.contentResolver.openInputStream(DocumentsContract.buildDocumentUriUsingTree(tree, e.id))!!.use { i -> at.outputStream().use { i.copyTo(it) } }
            }
        }
        copy(DocumentsContract.getTreeDocumentId(tree), to, 0)
        to
    }.getOrNull()

    fun save(c: Context, file: File, to: Uri) = runCatching { c.contentResolver.openOutputStream(to, "wt")!!.use { o -> file.inputStream().use { it.copyTo(o) } } }.isSuccess

    // -- the folder where the backups of this phone go too

    private fun kept(c: Context) = c.getSharedPreferences("copies", Context.MODE_PRIVATE)

    fun kept(c: Context, tree: Uri?) {
        val old = where(c)
        if (old == tree) return
        val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        if (old != null) runCatching { c.contentResolver.releasePersistableUriPermission(old, flags) }
        if (tree != null) c.contentResolver.takePersistableUriPermission(tree, flags)
        // What was sent to another one stays there.
        kept(c).edit().clear().apply { if (tree != null) putString("folder", tree.toString()) }.apply()
    }

    fun where(c: Context): Uri? = kept(c).getString("folder", null)?.let(Uri::parse)

    /** The folder has the [files] of [notebook] and none of those we put before. `false`: it cannot be reached. */
    fun mirror(c: Context, notebook: String, files: List<File>): Boolean {
        val tree = where(c) ?: return true
        return runCatching {
            val root = DocumentsContract.getTreeDocumentId(tree)
            val there = inside(c, tree, root)
            val sent = kept(c).getStringSet("sent $notebook", emptySet())!!
            val now = HashSet<String>()
            for (f in files) {
                if (there.none { it.name == f.name }) {
                    val at = DocumentsContract.createDocument(c.contentResolver, DocumentsContract.buildDocumentUriUsingTree(tree, root), "application/octet-stream", f.name)!!
                    if (!save(c, f, at)) { runCatching { DocumentsContract.deleteDocument(c.contentResolver, at) }; error("not written") }
                }
                now += f.name
            }
            for (e in there) if (e.name in sent && e.name !in now) DocumentsContract.deleteDocument(c.contentResolver, DocumentsContract.buildDocumentUriUsingTree(tree, e.id))
            kept(c).edit().putStringSet("sent $notebook", now).apply()
        }.isSuccess
    }
}

/** The backups of the open notebook. */
class Copies(private val phone: Phone) {
    /** Grows when there may be another one. */
    var seen by mutableFloatStateOf(0f)
        private set
    /** The folder could not be written. */
    var lost by mutableStateOf(false)
        private set

    fun changed() { seen++ }

    fun now() { phone.viewModelScope.launch { mirror() } }

    /** Those that are due, and the folder. Not on the thread of the screen. */
    suspend fun look() {
        val n = phone.notebook ?: return
        if (withContext(Dispatchers.IO) { runCatching { n.copyIfDue() } }.getOrDefault(false)) phone.desk.trouble(true)
        mirror()
    }

    suspend fun mirror() {
        val n = phone.notebook ?: return
        val c = phone.getApplication<FolioPhone>()
        lost = !withContext(Dispatchers.IO) { runCatching { Carry.mirror(c, n.id(), n.copies(CopyAt.HERE).map { File(it.id) }) }.getOrDefault(true) }
        changed()
    }
}
