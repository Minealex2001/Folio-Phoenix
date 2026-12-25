package app.folio

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import java.io.File
import java.util.UUID

/**
 * Files on their way between the notebook and other apps: copies of ours, outside the notebook only while they are needed.
 * They go when the notebook is closed and when Folio starts.
 */
object Lent {
    private fun room(c: Context, name: String) = File(c.cacheDir, "$name/${UUID.randomUUID()}").apply { mkdirs() }

    /** A name another app gave, as the last part of a path. */
    private fun safe(name: String) = name.map { if (it in "/\\:*?\"<>|" || it < ' ') '_' else it }.joinToString("").trim().trimStart('.').let { n ->
        val end = n.substringAfterLast('.', "").takeIf { it.length in 1..8 }
        if (n.length <= 100) n else if (end == null) n.take(100) else n.take(100 - end.length) + "." + end
    }.ifEmpty { "file" }

    /** What [uri] is, copied. `null`: it cannot be read. */
    fun take(c: Context, uri: Uri): File? = runCatching {
        val said = c.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "file"
        val end = if ('.' in said) null else MimeTypeMap.getSingleton().getExtensionFromMimeType(c.contentResolver.getType(uri))
        val file = File(room(c, "take"), safe(if (end == null) said else "$said.$end"))
        c.contentResolver.openInputStream(uri)!!.use { i -> file.outputStream().use { i.copyTo(it) } }
        file
    }.getOrNull()

    /** Where to write what is going to be seen in another app. */
    fun out(c: Context, name: String) = File(room(c, "open"), safe(name))

    /** With the app the person has for it. `false`: there is none. */
    fun show(c: Context, file: File, share: Boolean): Boolean {
        val uri = FileProvider.getUriForFile(c, "${c.packageName}.camera", file)
        val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
        val i = if (share) Intent.createChooser(Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION).also { it.clipData = android.content.ClipData.newRawUri(null, uri) }, null)
        else Intent(Intent.ACTION_VIEW).setDataAndType(uri, type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        return try { c.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); true } catch (_: ActivityNotFoundException) { false }
    }

    fun clear(c: Context) { for (n in listOf("take", "open")) File(c.cacheDir, n).deleteRecursively() }
}
