package app.folio

import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.media.ExifInterface
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import androidx.core.content.IntentCompat
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer

/** What another app gives to Folio. */
class Sent(val text: String, val files: List<Uri> = emptyList(), /** Taken here, and their names. */ val pictures: List<Pair<ByteArray, String>> = emptyList())

/**
 * Where other apps share to. It gives it to Folio's only window: a second one, inside the other app, would open the
 * notebook twice.
 */
class SharedActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val s = sent(intent)
        if (savedInstanceState == null && s != null) startActivity(Intent(this, MainActivity::class.java).apply {
            action = ACTION
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            putExtra(Intent.EXTRA_TEXT, s.text)
            // The leave to read them goes with them.
            for (u in s.files) clipData = clipData?.apply { addItem(ClipData.Item(u)) } ?: ClipData.newRawUri(null, u)
            if (s.files.isNotEmpty()) addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        })
        finish()
    }

    private fun sent(i: Intent): Sent? {
        val files = when (i.action) {
            Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(i, Intent.EXTRA_STREAM, Uri::class.java))
            Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(i, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            else -> return null
        }.filter { theirs(it, packageName) }
        val text = i.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.trim().orEmpty()
        val about = i.getStringExtra(Intent.EXTRA_SUBJECT)?.trim().orEmpty().replace(Regex("[\\[\\]\\s]+"), " ")
        val link = Regex("https?://\\S+").matches(text)
        val all = if (link && about.isNotEmpty()) "[$about]($text)" else if (about.isNotEmpty() && !text.startsWith(about) && files.isEmpty()) "$about\n$text" else text
        return Sent(all.take(200_000), files.take(MOST)).takeIf { it.text.isNotEmpty() || it.files.isNotEmpty() }
    }

    companion object {
        const val ACTION = "app.folio.SENT"
        private const val MOST = 30
    }
}

/** Another app's: never a file by its path, nor one of Folio's own ([mine]), that whoever shares could name to have it read. */
fun theirs(u: Uri, mine: String) = u.scheme == "content" && u.authority?.substringAfterLast('@')?.startsWith(mine) == false

/** What `SharedActivity` gave to the window. */
fun sentIn(i: Intent): Sent? {
    // Not again when the window is opened from the recent ones.
    if (i.action != SharedActivity.ACTION || i.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return null
    val c = i.clipData
    return Sent(i.getStringExtra(Intent.EXTRA_TEXT).orEmpty(), if (c == null) emptyList() else (0 until c.itemCount).mapNotNull { c.getItemAt(it).uri })
}

/** A photograph and its name, or `null` if it cannot be read. */
fun readPicture(c: Context, uri: Uri): Pair<ByteArray, String>? = runCatching {
    val bytes = c.contentResolver.openInputStream(uri)!!.use { it.readBytes() }
    val said = c.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
    val name = if (said != null && '.' in said) said else "${said ?: "image"}.${c.contentResolver.getType(uri)?.substringAfter('/')?.replace("jpeg", "jpg") ?: "jpg"}"
    upright(bytes, name)
}.getOrNull()

/** Cameras keep a photograph as the sensor sees it and say how to turn it. Not everybody looks at that: it is turned here. */
private fun upright(bytes: ByteArray, name: String): Pair<ByteArray, String> {
    val turned = runCatching { ExifInterface(bytes.inputStream()).getAttributeInt(ExifInterface.TAG_ORIENTATION, 1) }.getOrDefault(1)
    val other = name.substringAfterLast('.').lowercase() in listOf("heic", "heif", "avif")
    if (turned <= 1 && !other) return bytes to name
    return runCatching {
        val b = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { d, _, _ -> d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE }
        ByteArrayOutputStream().use { b.compress(Bitmap.CompressFormat.JPEG, 92, it); it.toByteArray() } to name.substringBeforeLast('.') + ".jpg"
    }.getOrDefault(bytes to name)
}

/** As large as Quill's desktop sends them. `null` if it cannot be read. */
fun smaller(bytes: ByteArray, most: Int = 1536): ByteArray? = runCatching {
    val b = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { d, i, _ ->
        d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        val k = most.toFloat() / maxOf(i.size.width, i.size.height)
        if (k < 1) d.setTargetSize((i.size.width * k).toInt().coerceAtLeast(1), (i.size.height * k).toInt().coerceAtLeast(1))
    }
    ByteArrayOutputStream().use { b.compress(Bitmap.CompressFormat.JPEG, 85, it); it.toByteArray() }
}.getOrNull()
