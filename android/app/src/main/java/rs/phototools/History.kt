package rs.phototools

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID

data class HistoryEntry(
    val id: String,
    val fileName: String,
    val uri: String,
    val savedAt: Long,
    val bytes: Long,
    val mode: String,
    val thumbFile: String,
    val originalDeleted: Boolean = false,
    val tool: String = "Story Cutout",
)

class HistoryStore(context: Context) {
    private val root = File(context.filesDir, "history").apply { mkdirs() }
    private val index = File(root, "index.json")
    private val thumbs = File(root, "thumbs").apply { mkdirs() }

    fun load(): List<HistoryEntry> {
        if (!index.exists()) return emptyList()
        val array = JSONArray(index.readText())
        return (0 until array.length()).map { offset ->
            val objectJson = array.getJSONObject(offset)
            HistoryEntry(
                id = objectJson.getString("id"),
                fileName = objectJson.getString("fileName"),
                uri = objectJson.getString("uri"),
                savedAt = objectJson.getLong("savedAt"),
                bytes = objectJson.getLong("bytes"),
                mode = objectJson.getString("mode"),
                thumbFile = objectJson.getString("thumbFile"),
                originalDeleted = objectJson.optBoolean("originalDeleted"),
                tool = objectJson.optString("tool").ifBlank { "Story Cutout" },
            )
        }
    }

    fun add(
        fileName: String,
        uri: Uri,
        bytes: Long,
        mode: String,
        preview: Bitmap,
        tool: String = "Story Cutout",
    ): HistoryEntry {
        val id = UUID.randomUUID().toString()
        val thumb = File(thumbs, "$id.jpg")
        val scaled = Bitmap.createScaledBitmap(preview, 160, (160f * preview.height / preview.width).toInt().coerceAtLeast(1), true)
        thumb.outputStream().use { scaled.compress(Bitmap.CompressFormat.JPEG, 80, it) }
        if (scaled !== preview) scaled.recycle()
        val entry = HistoryEntry(
            id,
            fileName,
            uri.toString(),
            System.currentTimeMillis(),
            bytes,
            mode,
            thumb.absolutePath,
            tool = tool,
        )
        save(load() + entry)
        return entry
    }

    fun markOriginalDeleted(ids: Set<String>) {
        if (ids.isEmpty()) return
        save(load().map { entry -> if (entry.id in ids) entry.copy(originalDeleted = true) else entry })
    }

    fun remove(ids: Set<String>) {
        val current = load()
        current.filter { it.id in ids }.forEach { File(it.thumbFile).delete() }
        save(current.filter { it.id !in ids })
    }

    fun clear() {
        load().forEach { File(it.thumbFile).delete() }
        save(emptyList())
    }

    private fun save(entries: List<HistoryEntry>) {
        val array = JSONArray()
        entries.forEach { entry ->
            array.put(
                JSONObject()
                    .put("id", entry.id)
                    .put("fileName", entry.fileName)
                    .put("uri", entry.uri)
                    .put("savedAt", entry.savedAt)
                    .put("bytes", entry.bytes)
                    .put("mode", entry.mode)
                    .put("thumbFile", entry.thumbFile)
                    .put("originalDeleted", entry.originalDeleted)
                    .put("tool", entry.tool),
            )
        }
        index.writeText(array.toString())
    }
}
