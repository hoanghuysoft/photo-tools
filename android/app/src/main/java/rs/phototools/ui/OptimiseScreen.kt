package rs.phototools.ui

import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.rememberScrollState as rememberRowScrollState
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import rs.phototools.HistoryStore
import rs.phototools.OriginalTarget
import rs.phototools.PhotoNative
import rs.phototools.saveToPictures
import rs.phototools.shareBytes
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private data class SourcePhoto(val name: String, val uri: Uri, val bytes: ByteArray)

private data class OptimiseReport(
    val format: String,
    val extension: String,
    val mime: String,
    val quality: Int?,
    val score: Double,
    val reachedTarget: Boolean,
    val keptOriginal: Boolean,
    val message: String,
    val bytes: ByteArray,
)

private data class OptimiseJob(
    val source: SourcePhoto,
    val before: android.graphics.Bitmap?,
    val report: OptimiseReport?,
    val after: android.graphics.Bitmap?,
    val error: String?,
)

@Composable
internal fun OptimiseScreen(
    deleteOriginal: Boolean,
    onDeleteOriginal: (Boolean) -> Unit,
    historyStore: HistoryStore,
    onSaved: (List<OriginalTarget>) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val prefs = remember { context.getSharedPreferences("photo_tools", android.content.Context.MODE_PRIVATE) }
    var format by remember { mutableStateOf(prefs.getString("optimise_format", "auto") ?: "auto") }
    var fidelity by remember { mutableStateOf(prefs.getString("optimise_fidelity", "identical") ?: "identical") }
    var search by remember { mutableStateOf(prefs.getBoolean("optimise_search", true)) }
    var quality by remember { mutableStateOf(prefs.getInt("optimise_quality", 80).toFloat()) }
    var strip by remember { mutableStateOf(prefs.getBoolean("optimise_strip", true)) }
    var sources by remember { mutableStateOf(listOf<SourcePhoto>()) }
    var jobs by remember { mutableStateOf(listOf<OptimiseJob>()) }
    var busy by remember { mutableStateOf(false) }
    var progress by remember { mutableStateOf("") }
    var status by remember { mutableStateOf("") }
    val cancel = remember { java.util.concurrent.atomic.AtomicBoolean(false) }

    val picker = rememberLauncherForActivityResult(PickMultipleVisualMedia(30)) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        scope.launch {
            val loaded = mutableListOf<SourcePhoto>()
            for (uri in uris) {
                try {
                    val photo = withContext(Dispatchers.IO) { readSource(context, uri) }
                    loaded += photo
                } catch (error: Exception) {
                    status = error.message ?: "Could not read a photo"
                }
            }
            sources = sources + loaded
            jobs = emptyList()
        }
    }

    fun rememberSettings() {
        prefs.edit()
            .putString("optimise_format", format)
            .putString("optimise_fidelity", fidelity)
            .putBoolean("optimise_search", search)
            .putInt("optimise_quality", quality.toInt())
            .putBoolean("optimise_strip", strip)
            .apply()
    }

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        Text(
            "Encodes each photo a few times and keeps the smallest file that still scores above the similarity bar. Auto tries JPEG, WebP, and AVIF.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(8.dp))
        Text("Format", style = MaterialTheme.typography.labelLarge)
        Row(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.horizontalScroll(rememberRowScrollState()),
        ) {
            listOf("auto" to "Auto", "jpeg" to "JPEG", "webp" to "WebP", "avif" to "AVIF").forEach { (id, label) ->
                FilterChip(selected = format == id, onClick = { format = id; rememberSettings() }, label = { Text(label) })
            }
        }
        Text("How close", style = MaterialTheme.typography.labelLarge)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("identical" to "Identical", "close" to "Very close", "smaller" to "Smaller").forEach { (id, label) ->
                FilterChip(
                    selected = fidelity == id,
                    onClick = { fidelity = id; rememberSettings() },
                    label = { Text(label) },
                )
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
            Text("Search for the quality", modifier = Modifier.weight(1f))
            Switch(checked = search, onCheckedChange = { search = it; rememberSettings() })
        }
        if (!search) {
            Text("Quality ${quality.toInt()}")
            Slider(
                value = quality,
                onValueChange = { quality = it },
                onValueChangeFinished = { rememberSettings() },
                valueRange = 20f..96f,
            )
        }
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.weight(1f)) {
                Text("Strip metadata")
                Text(
                    "Orientation is kept in the pixels. Other tags are dropped when this is on.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Switch(checked = strip, onCheckedChange = { strip = it; rememberSettings() })
        }
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
            Text("Delete original after saving", modifier = Modifier.weight(1f))
            Switch(checked = deleteOriginal, onCheckedChange = onDeleteOriginal)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(vertical = 8.dp)) {
            OutlinedButton(onClick = { picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) }) {
                Text("Add")
            }
            if (busy) {
                OutlinedButton(onClick = { cancel.set(true) }) { Text("Cancel") }
            }
            Button(
                enabled = sources.isNotEmpty() && !busy,
                onClick = {
                    scope.launch {
                        busy = true
                        cancel.set(false)
                        val produced = mutableListOf<OptimiseJob>()
                        val spec = "$format,$fidelity,${if (search) "auto" else quality.toInt()},${if (strip) 1 else 0}"
                        val main = Handler(Looper.getMainLooper())
                        sources.forEachIndexed { index, source ->
                            if (cancel.get()) return@forEachIndexed
                            progress = "Photo ${index + 1} of ${sources.size}"
                            val job = withContext(Dispatchers.Default) {
                                try {
                                    val packed = PhotoNative.optimise(source.bytes, spec, PhotoNative.OptimiseProgress { message ->
                                        main.post { progress = "Photo ${index + 1} of ${sources.size} · $message" }
                                        !cancel.get()
                                    })
                                    val report = unpackOptimise(packed)
                                    OptimiseJob(
                                        source,
                                        decodeThumb(source.bytes),
                                        report,
                                        decodeThumb(report.bytes),
                                        null,
                                    )
                                } catch (error: Exception) {
                                    OptimiseJob(source, decodeThumb(source.bytes), null, null, error.message ?: "Optimise failed")
                                }
                            }
                            produced += job
                            jobs = produced.toList()
                        }
                        val done = produced.mapNotNull { job -> job.report?.let { job.source.bytes.size.toLong() to it.bytes.size.toLong() } }
                        val originalBytes = done.sumOf { it.first }
                        val savedBytes = done.sumOf { it.second }
                        val saved = (originalBytes - savedBytes).coerceAtLeast(0)
                        status = if (originalBytes == 0L) {
                            ""
                        } else {
                            "Saved ${saved / 1024} KB total (${percent(saved, originalBytes)}%)."
                        }
                        busy = false
                        progress = ""
                    }
                },
            ) { Text("Optimise") }
        }
        if (busy) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Text(progress, style = MaterialTheme.typography.bodySmall)
        }
        if (status.isNotEmpty()) {
            Text(status, style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(vertical = 4.dp))
        }
        jobs.forEach { job ->
            OptimiseRow(job, onShare = { report ->
                val name = outputName(job.source.name, report.extension)
                shareBytes(context, name, report.mime, report.bytes)
            })
        }
        val ready = jobs.mapNotNull { job -> job.report?.let { job to it } }
        if (ready.isNotEmpty()) {
            Button(
                enabled = !busy,
                modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp),
                onClick = {
                    scope.launch {
                        val targets = mutableListOf<OriginalTarget>()
                        for ((job, report) in ready) {
                            val name = outputName(job.source.name, report.extension)
                            val preview = job.after ?: job.before
                            if (preview == null) continue
                            val entry = withContext(Dispatchers.IO) {
                                val uri = saveToPictures(
                                    context,
                                    name,
                                    report.mime,
                                    report.bytes,
                                    "Pictures/PhotoTools/Optimised",
                                )
                                historyStore.add(name, uri, report.bytes.size.toLong(), report.format, preview, "Auto Optimise")
                            }
                            targets += OriginalTarget(entry.id, job.source.name, job.source.uri)
                        }
                        status = "Saved ${targets.size} to Pictures/PhotoTools/Optimised."
                        if (deleteOriginal) onSaved(targets)
                    }
                },
            ) { Text("Save") }
        }
        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun OptimiseRow(job: OptimiseJob, onShare: (OptimiseReport) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        Text(job.source.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
        val report = job.report
        Text(
            when {
                job.error != null -> job.error
                report == null -> "Waiting"
                report.keptOriginal -> "${kb(job.source.bytes.size)} kept. ${report.message}"
                else -> "${kb(job.source.bytes.size)} → ${kb(report.bytes.size)} ${report.format.uppercase(Locale.US)} · ${report.message}"
            },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 6.dp)) {
            Thumb(job.before, "Before")
            Thumb(job.after ?: job.before, "After")
        }
        if (report != null) {
            OutlinedButton(onClick = { onShare(report) }, modifier = Modifier.padding(top = 4.dp)) { Text("Share") }
        }
    }
}

@Composable
private fun Thumb(bitmap: android.graphics.Bitmap?, label: String) {
    Column {
        Text(label, style = MaterialTheme.typography.labelSmall)
        if (bitmap != null) {
            Image(
                bitmap = bitmap.asImageBitmap(),
                contentDescription = label,
                contentScale = ContentScale.Crop,
                modifier = Modifier.size(96.dp).clip(RoundedCornerShape(8.dp)),
            )
        }
    }
}

private fun readSource(context: android.content.Context, uri: Uri): SourcePhoto {
    val resolver = context.contentResolver
    val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0) else null
    } ?: "photo.jpg"
    val bytes = resolver.openInputStream(uri)?.use { it.readBytes() } ?: error("Could not read $name")
    return SourcePhoto(name, uri, bytes)
}

private fun unpackOptimise(packed: ByteArray): OptimiseReport {
    if (packed.size < 4) error("Optimiser returned an empty result")
    val length = ((packed[0].toInt() and 255) shl 24) or
        ((packed[1].toInt() and 255) shl 16) or
        ((packed[2].toInt() and 255) shl 8) or
        (packed[3].toInt() and 255)
    if (packed.size < 4 + length) error("Optimiser report was cut off")
    val json = JSONObject(String(packed, 4, length, Charsets.UTF_8))
    val bytes = packed.copyOfRange(4 + length, packed.size)
    return OptimiseReport(
        format = json.getString("format"),
        extension = json.getString("extension"),
        mime = json.getString("mime"),
        quality = if (json.isNull("quality")) null else json.getInt("quality"),
        score = json.getDouble("score"),
        reachedTarget = json.getBoolean("reachedTarget"),
        keptOriginal = json.getBoolean("keptOriginal"),
        message = json.getString("message"),
        bytes = bytes,
    )
}

private fun decodeThumb(bytes: ByteArray): android.graphics.Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    var sample = 1
    while (bounds.outWidth / sample > 480 || bounds.outHeight / sample > 480) sample *= 2
    val options = BitmapFactory.Options().apply { inSampleSize = sample }
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
}

private fun kb(bytes: Int): String = "${bytes / 1024} KB"

private fun percent(saved: Long, original: Long): Int {
    if (original <= 0L) return 0
    return ((saved * 100L) / original).toInt()
}

private fun outputName(source: String, extension: String): String {
    val stem = source.substringBeforeLast('.').ifBlank { "photo" }.replace(Regex("[^A-Za-z0-9._-]"), "_")
    val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
    return "${stem}_${stamp}.$extension"
}
