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
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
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
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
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
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import rs.phototools.HistoryStore
import rs.phototools.OriginalTarget
import rs.phototools.PhotoNative
import rs.phototools.R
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

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            "Encodes each photo a few times and keeps the smallest file above the similarity bar. Auto compares JPEG, WebP, and AVIF.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        SectionCard(contentPadding = PaddingValues(16.dp)) {
            Text("Format", style = MaterialTheme.typography.titleSmall)
            Spacer(Modifier.height(10.dp))
            ExpressiveSegmentedChoice(
                options = listOf("auto" to "Auto", "jpeg" to "JPEG", "webp" to "WebP", "avif" to "AVIF"),
                selected = format,
                onSelect = {
                    format = it
                    rememberSettings()
                },
            )
            Spacer(Modifier.height(16.dp))
            Text("Similarity bar", style = MaterialTheme.typography.titleSmall)
            Spacer(Modifier.height(10.dp))
            ExpressiveSegmentedChoice(
                options = listOf("identical" to "Identical", "close" to "Close", "smaller" to "Smaller"),
                selected = fidelity,
                onSelect = {
                    fidelity = it
                    rememberSettings()
                },
            )
        }

        SectionCard(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
            SettingSwitchRow(
                title = "Search for best quality",
                subtitle = "Binary-searches quality between 20 and 96 to hit the target SSIM.",
                checked = search,
                onCheckedChange = {
                    search = it
                    rememberSettings()
                },
            )
            AnimatedVisibility(visible = !search) {
                Column(Modifier.padding(bottom = 8.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Fixed quality", style = MaterialTheme.typography.labelLarge)
                        StatusPill(text = "${quality.toInt()}")
                    }
                    Slider(
                        value = quality,
                        onValueChange = { quality = it },
                        onValueChangeFinished = { rememberSettings() },
                        valueRange = 20f..96f,
                    )
                }
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f))
            SettingSwitchRow(
                title = "Strip metadata",
                subtitle = "Keeps pixel orientation and drops other EXIF/APP tags.",
                checked = strip,
                onCheckedChange = {
                    strip = it
                    rememberSettings()
                },
            )
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f))
            SettingSwitchRow(
                title = "Delete original after saving",
                subtitle = "Asks for system confirmation once saved.",
                checked = deleteOriginal,
                onCheckedChange = onDeleteOriginal,
            )
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            FilledTonalButton(
                onClick = { picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) },
            ) {
                Icon(
                    painter = painterResource(R.drawable.ic_add),
                    contentDescription = null,
                    modifier = Modifier.padding(end = 6.dp).size(18.dp),
                )
                Text(if (sources.isEmpty()) "Add photos" else "Add (${sources.size})")
            }
            if (busy) {
                OutlinedButton(onClick = { cancel.set(true) }) {
                    Icon(
                        painter = painterResource(R.drawable.ic_close),
                        contentDescription = null,
                        modifier = Modifier.padding(end = 6.dp).size(18.dp),
                    )
                    Text("Cancel")
                }
            }
            Spacer(Modifier.weight(1f))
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
                            "Saved ${saved / 1024} KB total (${percent(saved, originalBytes)}% smaller)."
                        }
                        busy = false
                        progress = ""
                    }
                },
            ) {
                Icon(
                    painter = painterResource(R.drawable.ic_auto_awesome),
                    contentDescription = null,
                    modifier = Modifier.padding(end = 6.dp).size(18.dp),
                )
                Text("Optimise")
            }
        }

        AnimatedVisibility(visible = busy) {
            ExpressiveBusyBanner(label = progress)
        }

        AnimatedVisibility(visible = status.isNotEmpty()) {
            SectionCard(
                containerColor = MaterialTheme.colorScheme.primaryContainer,
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
            ) {
                Text(
                    status,
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.onPrimaryContainer,
                )
            }
        }

        if (sources.isEmpty() && jobs.isEmpty()) {
            EmptyStateCard(
                iconRes = R.drawable.ic_compress,
                title = "Shrink without losing clarity",
                body = "Choose one or more photos to compare JPEG, WebP, and AVIF automatically.",
                actionLabel = "Choose photos",
                actionIconRes = R.drawable.ic_photo_library,
                onAction = { picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) },
            )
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
                modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp),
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
            ) {
                Icon(
                    painter = painterResource(R.drawable.ic_save),
                    contentDescription = null,
                    modifier = Modifier.padding(end = 8.dp).size(18.dp),
                )
                Text("Save ${ready.size} optimised")
            }
        }
        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun SettingSwitchRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(
                subtitle,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}

@Composable
private fun OptimiseRow(job: OptimiseJob, onShare: (OptimiseReport) -> Unit) {
    val report = job.report
    SectionCard(contentPadding = PaddingValues(16.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                job.source.name,
                style = MaterialTheme.typography.titleSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (report != null && !report.keptOriginal) {
                val saved = (job.source.bytes.size - report.bytes.size).coerceAtLeast(0).toLong()
                StatusPill(
                    text = "-${percent(saved, job.source.bytes.size.toLong())}% ${report.format.uppercase(Locale.US)}",
                    containerColor = MaterialTheme.colorScheme.primaryContainer,
                    contentColor = MaterialTheme.colorScheme.onPrimaryContainer,
                )
            } else if (report != null) {
                StatusPill(text = "Original kept")
            } else if (job.error != null) {
                StatusPill(
                    text = "Failed",
                    containerColor = MaterialTheme.colorScheme.errorContainer,
                    contentColor = MaterialTheme.colorScheme.onErrorContainer,
                )
            }
        }
        Spacer(Modifier.height(4.dp))
        Text(
            when {
                job.error != null -> job.error
                report == null -> "Waiting"
                report.keptOriginal -> "${kb(job.source.bytes.size)} kept · ${report.message}"
                else -> "${kb(job.source.bytes.size)} → ${kb(report.bytes.size)} · ${report.message}"
            },
            style = MaterialTheme.typography.bodySmall,
            color = if (job.error != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(10.dp))
        Row(
            verticalAlignment = Alignment.Bottom,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Thumb(job.before, "Before")
            Thumb(job.after ?: job.before, "After")
            Spacer(Modifier.weight(1f))
            if (report != null) {
                FilledTonalButton(onClick = { onShare(report) }) {
                    Icon(
                        painter = painterResource(R.drawable.ic_share),
                        contentDescription = null,
                        modifier = Modifier.padding(end = 6.dp).size(18.dp),
                    )
                    Text("Share")
                }
            }
        }
    }
}

@Composable
private fun Thumb(bitmap: android.graphics.Bitmap?, label: String) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (bitmap != null) {
            Image(
                bitmap = bitmap.asImageBitmap(),
                contentDescription = label,
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .size(80.dp)
                    .clip(RoundedCornerShape(14.dp)),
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
