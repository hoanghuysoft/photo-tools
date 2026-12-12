package rs.phototools

import android.Manifest
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentSender
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.OpenableColumns
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import java.io.File

fun saveToPictures(
    context: Context,
    displayName: String,
    mime: String,
    bytes: ByteArray,
    relativePath: String = "Pictures/PhotoTools",
): Uri {
    val resolver = context.contentResolver
    val values = ContentValues().apply {
        put(MediaStore.Images.Media.DISPLAY_NAME, displayName)
        put(MediaStore.Images.Media.MIME_TYPE, mime)
        put(MediaStore.Images.Media.RELATIVE_PATH, relativePath)
        put(MediaStore.Images.Media.IS_PENDING, 1)
    }
    val uri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values)
        ?: error("MediaStore could not create $displayName")
    resolver.openOutputStream(uri)?.use { stream -> stream.write(bytes) }
        ?: error("MediaStore could not open $displayName")
    val done = ContentValues().apply { put(MediaStore.Images.Media.IS_PENDING, 0) }
    resolver.update(uri, done, null, null)
    return uri
}

data class OriginalTarget(
    val historyId: String,
    val name: String,
    val source: Uri,
)

data class ResolvedOriginal(
    val historyId: String,
    val name: String,
    val mediaUri: Uri,
)

data class OriginalResolution(
    val resolved: List<ResolvedOriginal>,
    val unresolvedNames: List<String>,
    val needsPermission: Boolean,
)

fun mediaReadPermissions(): Array<String> {
    return when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE -> arrayOf(
            Manifest.permission.READ_MEDIA_IMAGES,
            Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED,
        )
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU -> arrayOf(Manifest.permission.READ_MEDIA_IMAGES)
        else -> arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
    }
}

fun hasMediaRead(context: Context): Boolean {
    return mediaReadPermissions().any { permission ->
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED
    }
}

/**
 * Resolves every source to a MediaStore item URI. Picker and document URIs are
 * never returned. When a lookup needs [hasMediaRead] and it is missing,
 * [OriginalResolution.needsPermission] is set and those names are not reported
 * as unresolved yet, so the caller can ask and try once more. After that ask,
 * pass [permissionSettled] so a still-unreadable item becomes unresolved.
 */
fun resolveOriginals(
    context: Context,
    targets: List<OriginalTarget>,
    permissionSettled: Boolean = false,
): OriginalResolution {
    val canQuery = hasMediaRead(context)
    val resolved = mutableListOf<ResolvedOriginal>()
    val unresolved = mutableListOf<String>()
    var needsPermission = false
    for (target in targets) {
        when (val outcome = resolveOriginal(context, target.source, canQuery)) {
            is ResolveOne.Ready -> resolved += ResolvedOriginal(target.historyId, target.name, outcome.uri)
            ResolveOne.NeedsPermission -> {
                if (permissionSettled) unresolved += target.name else needsPermission = true
            }
            ResolveOne.Unresolved -> unresolved += target.name
        }
    }
    return OriginalResolution(resolved, unresolved, needsPermission)
}

private sealed class ResolveOne {
    data class Ready(val uri: Uri) : ResolveOne()
    data object NeedsPermission : ResolveOne()
    data object Unresolved : ResolveOne()
}

private fun resolveOriginal(context: Context, source: Uri, canQuery: Boolean): ResolveOne {
    when (val parsed = parseSourceUri(source.toString())) {
        is ParsedSource.MediaStoreItem -> return ResolveOne.Ready(itemUri(parsed.id))
        is ParsedSource.DocumentId -> {
            val converted = documentItemUri(context, source)
            val candidate = converted ?: itemUri(parsed.id)
            when (val verified = verifyItem(context, candidate, canQuery)) {
                is ResolveOne.Ready, ResolveOne.NeedsPermission -> return verified
                ResolveOne.Unresolved -> Unit
            }
        }
        is ParsedSource.PickerId -> {
            when (val verified = verifyItem(context, itemUri(parsed.id), canQuery)) {
                is ResolveOne.Ready, ResolveOne.NeedsPermission -> return verified
                ResolveOne.Unresolved -> Unit
            }
        }
        ParsedSource.Unknown -> Unit
    }
    if (!canQuery) return ResolveOne.NeedsPermission
    val probe = readProbe(context, source)
    return when (val search = searchRows(context, probe)) {
        Search.Denied -> ResolveOne.NeedsPermission
        is Search.Rows -> {
            val match = matchMediaRow(probe, search.rows)
            if (match != null) ResolveOne.Ready(itemUri(match.id)) else ResolveOne.Unresolved
        }
    }
}

private fun documentItemUri(context: Context, source: Uri): Uri? {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return null
    if (!DocumentsContract.isDocumentUri(context, source)) return null
    val converted = runCatching { MediaStore.getMediaUri(context, source) }.getOrNull() ?: return null
    val parsed = parseSourceUri(converted.toString())
    return if (parsed is ParsedSource.MediaStoreItem) itemUri(parsed.id) else null
}

private fun verifyItem(context: Context, candidate: Uri, canQuery: Boolean): ResolveOne {
    if (!canQuery) return ResolveOne.NeedsPermission
    return try {
        val found = context.contentResolver.query(
            candidate,
            arrayOf(MediaStore.MediaColumns._ID),
            null,
            null,
            null,
        )?.use { cursor -> cursor.moveToFirst() } == true
        if (found) ResolveOne.Ready(candidate) else ResolveOne.Unresolved
    } catch (_: SecurityException) {
        ResolveOne.NeedsPermission
    }
}

private sealed class Search {
    data class Rows(val rows: List<MediaRow>) : Search()
    data object Denied : Search()
}

private fun readProbe(context: Context, uri: Uri): MediaProbe {
    var name: String? = null
    var size: Long? = null
    var dateTaken: Long? = null
    var relativePath: String? = null
    val resolver = context.contentResolver
    try {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val nameIndex = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val sizeIndex = cursor.getColumnIndex(OpenableColumns.SIZE)
                if (nameIndex >= 0 && !cursor.isNull(nameIndex)) name = cursor.getString(nameIndex)
                if (sizeIndex >= 0 && !cursor.isNull(sizeIndex)) size = cursor.getLong(sizeIndex)
            }
        }
    } catch (_: Exception) {
        // The picker grant can omit a column. The next query fills what it can.
    }
    try {
        resolver.query(
            uri,
            arrayOf(
                MediaStore.MediaColumns.DISPLAY_NAME,
                MediaStore.MediaColumns.SIZE,
                MediaStore.MediaColumns.DATE_TAKEN,
                MediaStore.MediaColumns.RELATIVE_PATH,
            ),
            null,
            null,
            null,
        )?.use { cursor ->
            if (cursor.moveToFirst()) {
                if (name == null) name = cursor.stringOf(MediaStore.MediaColumns.DISPLAY_NAME)
                if (size == null) size = cursor.longOf(MediaStore.MediaColumns.SIZE)
                dateTaken = cursor.longOf(MediaStore.MediaColumns.DATE_TAKEN)
                relativePath = cursor.stringOf(MediaStore.MediaColumns.RELATIVE_PATH)
            }
        }
    } catch (_: Exception) {
        // DATE_TAKEN and RELATIVE_PATH are optional on picker URIs.
    }
    return MediaProbe(name, size, dateTaken, relativePath)
}

private fun searchRows(context: Context, probe: MediaProbe): Search {
    val name = probe.displayName?.takeIf { it.isNotBlank() }
    if (name == null && probe.size == null) return Search.Rows(emptyList())
    val clauses = mutableListOf<String>()
    val args = mutableListOf<String>()
    if (name != null) {
        clauses += "${MediaStore.MediaColumns.DISPLAY_NAME}=?"
        args += name
    }
    if (probe.size != null) {
        clauses += "${MediaStore.MediaColumns.SIZE}=?"
        args += probe.size.toString()
    }
    return try {
        val rows = mutableListOf<MediaRow>()
        context.contentResolver.query(
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
            arrayOf(
                MediaStore.MediaColumns._ID,
                MediaStore.MediaColumns.DISPLAY_NAME,
                MediaStore.MediaColumns.SIZE,
                MediaStore.MediaColumns.DATE_TAKEN,
                MediaStore.MediaColumns.RELATIVE_PATH,
            ),
            clauses.joinToString(" AND "),
            args.toTypedArray(),
            null,
        )?.use { cursor ->
            while (cursor.moveToNext()) {
                val id = cursor.longOf(MediaStore.MediaColumns._ID) ?: continue
                rows += MediaRow(
                    id = id,
                    displayName = cursor.stringOf(MediaStore.MediaColumns.DISPLAY_NAME),
                    size = cursor.longOf(MediaStore.MediaColumns.SIZE),
                    dateTaken = cursor.longOf(MediaStore.MediaColumns.DATE_TAKEN),
                    relativePath = cursor.stringOf(MediaStore.MediaColumns.RELATIVE_PATH),
                )
            }
        }
        Search.Rows(rows)
    } catch (_: SecurityException) {
        Search.Denied
    }
}

private fun android.database.Cursor.stringOf(column: String): String? {
    val index = getColumnIndex(column)
    return if (index >= 0 && !isNull(index)) getString(index) else null
}

private fun android.database.Cursor.longOf(column: String): Long? {
    val index = getColumnIndex(column)
    return if (index >= 0 && !isNull(index)) getLong(index) else null
}

private fun itemUri(id: Long): Uri {
    return ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, id)
}

sealed class DeleteRequestResult {
    data class Confirm(val sender: IntentSender) : DeleteRequestResult()
    data object Completed : DeleteRequestResult()
    data object Empty : DeleteRequestResult()
}

/**
 * Asks the system to delete [uris]. Only MediaStore item URIs are forwarded.
 * On API 30+ this is one [MediaStore.createDeleteRequest]. On API 29 the
 * resolver delete runs immediately.
 */
fun deleteRequest(context: Context, uris: List<Uri>): DeleteRequestResult {
    val specific = uris.mapNotNull { uri ->
        when (val parsed = parseSourceUri(uri.toString())) {
            is ParsedSource.MediaStoreItem -> itemUri(parsed.id)
            else -> null
        }
    }.distinct()
    if (specific.isEmpty()) return DeleteRequestResult.Empty
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        val pending = MediaStore.createDeleteRequest(context.contentResolver, specific)
        return DeleteRequestResult.Confirm(pending.intentSender)
    }
    for (uri in specific) {
        context.contentResolver.delete(uri, null, null)
    }
    return DeleteRequestResult.Completed
}

fun couldNotDeleteOriginal(name: String): String {
    return "Couldn't delete the original of $name, delete it from Gallery"
}

fun shareBytes(context: Context, displayName: String, mime: String, bytes: ByteArray) {
    val dir = File(context.cacheDir, "share").apply { mkdirs() }
    val file = File(dir, displayName)
    file.writeBytes(bytes)
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    val send = Intent(Intent.ACTION_SEND).apply {
        type = mime
        putExtra(Intent.EXTRA_STREAM, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        clipData = android.content.ClipData.newRawUri(displayName, uri)
    }
    context.startActivity(Intent.createChooser(send, "Share photo"))
}
