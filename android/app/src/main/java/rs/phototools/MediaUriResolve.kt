package rs.phototools

/**
 * Turns a Photo Picker, document, or MediaStore URI into a specific
 * `content://media/external/images/media/<id>` item. [createDeleteRequest]
 * rejects anything else with "All requested items must be referenced by specific ID".
 * The parsing and row matching here are pure so unit tests can cover them
 * without a device.
 */
internal sealed class ParsedSource {
    data class MediaStoreItem(val id: Long) : ParsedSource()
    data class PickerId(val id: Long) : ParsedSource()
    data class DocumentId(val id: Long) : ParsedSource()
    data object Unknown : ParsedSource()
}

internal data class MediaProbe(
    val displayName: String? = null,
    val size: Long? = null,
    val dateTaken: Long? = null,
    val relativePath: String? = null,
)

internal data class MediaRow(
    val id: Long,
    val displayName: String? = null,
    val size: Long? = null,
    val dateTaken: Long? = null,
    val relativePath: String? = null,
)

internal fun mediaStoreImageUri(id: Long): String = "content://media/external/images/media/$id"

internal fun parseSourceUri(raw: String): ParsedSource {
    val path = raw.substringBefore('#').substringBefore('?').substringAfter("://", raw).substringAfter('/', "")
    val segments = path.split('/').filter { it.isNotEmpty() }.map { decodeSegment(it) }
    val flattened = segments.joinToString("/").lowercase()
    if ("picker" in flattened || "photopicker" in flattened) {
        val id = segments.lastOrNull()?.toLongOrNull()
        return if (id != null) ParsedSource.PickerId(id) else ParsedSource.Unknown
    }
    val mediaIndex = segments.indexOfLast { it == "media" }
    val collection = segments.getOrNull(mediaIndex - 1)
    if (mediaIndex >= 0 && collection == "images" && mediaIndex + 1 == segments.lastIndex) {
        val id = segments[mediaIndex + 1].toLongOrNull()
        if (id != null) return ParsedSource.MediaStoreItem(id)
    }
    if (segments.any { it == "document" }) {
        val document = segments.lastOrNull()?.split(':')
        if (document != null && document.size == 2 && document[0].equals("image", ignoreCase = true)) {
            val id = document[1].toLongOrNull()
            if (id != null) return ParsedSource.DocumentId(id)
        }
    }
    return ParsedSource.Unknown
}

/**
 * One row, or null when none or more than one row agrees.
 * Name and size have to agree when the probe has them. Date taken and relative
 * path reject a row when both sides have a value and they differ.
 */
internal fun matchMediaRow(probe: MediaProbe, rows: List<MediaRow>): MediaRow? {
    val name = probe.displayName?.takeIf { it.isNotBlank() }
    val path = probe.relativePath?.takeIf { it.isNotBlank() }
    if (name == null && probe.size == null) return null
    val matches = rows.filter { row ->
        if (name != null && name != row.displayName) return@filter false
        if (probe.size != null && probe.size != row.size) return@filter false
        val dated = probe.dateTaken
        if (dated != null && dated > 0L && row.dateTaken != null && dated != row.dateTaken) return@filter false
        if (path != null && !row.relativePath.isNullOrBlank() && path != row.relativePath) return@filter false
        val named = name != null && name == row.displayName
        val sized = probe.size != null && probe.size == row.size
        named || sized
    }
    return matches.singleOrNull()
}

private fun decodeSegment(segment: String): String {
    return try {
        java.net.URLDecoder.decode(segment, Charsets.UTF_8.name())
    } catch (_: IllegalArgumentException) {
        segment
    }
}
