package org.flottille.app

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import org.flottille.core.FileLink
import java.io.File

/**
 * Where the copy of the file a path of a message names is written: a folder of the app's cache that
 * only its FileProvider shares, one file per event that said the path. The name the machine gave is
 * kept for its extension, never as a path.
 */
fun copyOf(context: Context, link: FileLink): File {
    val folder = File(context.cacheDir, "files").apply { mkdirs() }
    val name = link.name.replace('/', '_').ifEmpty { "file" }
    return File(folder, "${link.shown}-$name")
}

/** Hands [copy] to the phone's own handler for its type, read only; false when no app opens it. */
fun openCopy(context: Context, copy: File): Boolean {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.pictures", copy)
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(copy.extension.lowercase()) ?: "*/*"
    val view = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, type)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
    return try {
        context.startActivity(view)
        true
    } catch (none: ActivityNotFoundException) {
        false
    }
}
