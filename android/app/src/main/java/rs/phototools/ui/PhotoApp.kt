package rs.phototools.ui

import android.app.Activity
import android.graphics.BitmapFactory
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.activity.result.contract.ActivityResultContracts.StartIntentSenderForResult
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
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
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import rs.phototools.CropRect
import rs.phototools.DeleteRequestResult
import rs.phototools.EXPORT_MODE_PREF
import rs.phototools.ExportMode
import rs.phototools.HistoryEntry
import rs.phototools.HistoryStore
import rs.phototools.OriginalTarget
import rs.phototools.PhotoItem
import rs.phototools.PhotoNative
import rs.phototools.alignLossless
import rs.phototools.couldNotDeleteOriginal
import rs.phototools.defaultRect
import rs.phototools.deleteRequest
import rs.phototools.liveRatio
import rs.phototools.mediaReadPermissions
import rs.phototools.modeForNewPhoto
import rs.phototools.parseAnalysis
import rs.phototools.resolveOriginals
import rs.phototools.saveToPictures
import rs.phototools.shareBytes
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.atomic.AtomicLong

internal enum class Screen { Dashboard, Library, Editor, History, Optimise }

class PhotoModel : ViewModel() {
    var items by mutableStateOf(listOf<PhotoItem>())
        private set
    var history by mutableStateOf(listOf<HistoryEntry>())
    internal var screen by mutableStateOf(Screen.Dashboard)
    var historyFilter by mutableStateOf<String?>(null)
    var editorId by mutableStateOf<Long?>(null)
    var busy by mutableStateOf(false)
    var deleteOriginal by mutableStateOf(true)
    var exportMode by mutableStateOf<ExportMode?>(null)
    var selectedHistory by mutableStateOf(setOf<String>())
    private val ids = AtomicLong(1)

    fun add(item: PhotoItem) {
        items = items + item
    }

    fun nextId(): Long = ids.getAndIncrement()

    fun update(id: Long, transform: (PhotoItem) -> PhotoItem) {
        items = items.map { if (it.id == id) transform(it) else it }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PhotoApp(model: PhotoModel = viewModel()) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    val historyStore = remember { HistoryStore(context) }
    var dark by remember { mutableStateOf(true) }
    var pendingFileDelete by remember { mutableStateOf<List<HistoryEntry>?>(null) }
    var waitingOriginals by remember { mutableStateOf<List<OriginalTarget>>(emptyList()) }
    var pendingOriginalMarks by remember { mutableStateOf<Set<String>>(emptySet()) }
    val editor = model.items.firstOrNull { it.id == model.editorId }
    val prefs = remember {
        context.getSharedPreferences("photo_tools", android.content.Context.MODE_PRIVATE).also { stored ->
            model.deleteOriginal = stored.getBoolean("delete_original", true)
            model.exportMode = stored.getString(EXPORT_MODE_PREF, null)?.let { name ->
                runCatching { ExportMode.valueOf(name) }.getOrNull()
            }
        }
    }

    LaunchedEffect(Unit) {
        model.history = historyStore.load()
    }

    fun markOriginalsDeleted(ids: Set<String>) {
        if (ids.isEmpty()) return
        historyStore.markOriginalDeleted(ids)
        model.history = historyStore.load()
    }

    val deleteLauncher = rememberLauncherForActivityResult(StartIntentSenderForResult()) { result ->
        val marks = pendingOriginalMarks
        pendingOriginalMarks = emptySet()
        if (result.resultCode == Activity.RESULT_OK) markOriginalsDeleted(marks)
    }

    fun reportDeleteFailure(names: List<String>, originals: Boolean) {
        val message = if (originals) {
            names.ifEmpty { listOf("that photo") }.joinToString(" ") { couldNotDeleteOriginal(it) }
        } else {
            "Couldn't delete the saved photo. Delete it from Gallery."
        }
        scope.launch { snackbar.showSnackbar(message) }
    }

    fun launchDelete(
        uris: List<Uri>,
        doneMessage: String,
        markHistoryIds: Set<String>,
        failureNames: List<String>,
        originals: Boolean,
    ) {
        if (uris.isEmpty()) return
        try {
            when (val request = deleteRequest(context, uris)) {
                is DeleteRequestResult.Confirm -> {
                    pendingOriginalMarks = markHistoryIds
                    deleteLauncher.launch(IntentSenderRequest.Builder(request.sender).build())
                }
                DeleteRequestResult.Completed -> {
                    markOriginalsDeleted(markHistoryIds)
                    scope.launch { snackbar.showSnackbar(doneMessage) }
                }
                DeleteRequestResult.Empty -> reportDeleteFailure(failureNames, originals)
            }
        } catch (_: Exception) {
            reportDeleteFailure(failureNames, originals)
        }
    }

    fun requestOriginalDelete(targets: List<OriginalTarget>, promptForPermission: Boolean) {
        if (targets.isEmpty()) return
        val resolution = resolveOriginals(context, targets, permissionSettled = !promptForPermission)
        if (resolution.needsPermission && promptForPermission) {
            waitingOriginals = targets
            return
        }
        waitingOriginals = emptyList()
        if (resolution.unresolvedNames.isNotEmpty()) {
            val message = resolution.unresolvedNames.joinToString(" ") { couldNotDeleteOriginal(it) }
            scope.launch { snackbar.showSnackbar(message) }
        }
        launchDelete(
            resolution.resolved.map { it.mediaUri },
            "Originals removed",
            resolution.resolved.map { it.historyId }.toSet(),
            resolution.resolved.map { it.name },
            originals = true,
        )
    }

    val permissionLauncher = rememberLauncherForActivityResult(RequestMultiplePermissions()) {
        val targets = waitingOriginals
        waitingOriginals = emptyList()
        requestOriginalDelete(targets, promptForPermission = false)
    }

    fun requestOriginalDeleteAsking(targets: List<OriginalTarget>) {
        if (targets.isEmpty()) return
        val resolution = resolveOriginals(context, targets, permissionSettled = false)
        if (resolution.needsPermission) {
            waitingOriginals = targets
            permissionLauncher.launch(mediaReadPermissions())
            return
        }
        requestOriginalDelete(targets, promptForPermission = false)
    }

    val picker = rememberLauncherForActivityResult(PickMultipleVisualMedia(30)) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        scope.launch {
            model.busy = true
            val added = mutableListOf<PhotoItem>()
            for (uri in uris) {
                try {
                    val item = withContext(Dispatchers.IO) {
                        loadPhoto(context, uri, model.nextId(), model.exportMode)
                    }
                    model.add(item)
                    added += item
                } catch (error: Exception) {
                    snackbar.showSnackbar(error.message ?: "Could not read a photo")
                }
            }
            model.busy = false
            val uncertain = added.filter { !it.analysis.ok || it.analysis.lowConfidence }
            if (added.size == 1 && uncertain.size == 1) {
                model.editorId = uncertain.first().id
                model.screen = Screen.Editor
                snackbar.showSnackbar("Low confidence. Adjust the crop before saving.")
            } else if (added.isNotEmpty()) {
                snackbar.showSnackbar("Added ${added.size} photo${if (added.size == 1) "" else "s"}")
            }
        }
    }

    BackHandler(enabled = model.screen != Screen.Dashboard) {
        model.editorId = null
        model.screen = if (model.screen == Screen.Editor) Screen.Library else Screen.Dashboard
    }

    PhotoToolsTheme(dark = dark) {
        Scaffold(
            snackbarHost = { SnackbarHost(snackbar) },
            topBar = {
                TopAppBar(
                    title = {
                        Text(
                            when (model.screen) {
                                Screen.Dashboard -> "Photo Tools"
                                Screen.History -> "History"
                                Screen.Editor -> editor?.name ?: "Story Cutout"
                                Screen.Library -> "Story Cutout"
                                Screen.Optimise -> "Auto Optimise"
                            },
                        )
                    },
                    navigationIcon = {
                        if (model.screen != Screen.Dashboard) {
                            TextButton(onClick = {
                                model.editorId = null
                                model.screen = if (model.screen == Screen.Editor) Screen.Library else Screen.Dashboard
                            }) { Text("Back") }
                        }
                    },
                    actions = {
                        TextButton(onClick = { dark = !dark }) {
                            Text(if (dark) "Light" else "Dark")
                        }
                        if (model.screen == Screen.Dashboard) {
                            TextButton(onClick = {
                                model.historyFilter = null
                                model.screen = Screen.History
                            }) { Text("History") }
                        }
                        if (model.screen == Screen.Library || model.screen == Screen.Optimise) {
                            TextButton(onClick = {
                                model.historyFilter = if (model.screen == Screen.Optimise) "Auto Optimise" else "Story Cutout"
                                model.screen = Screen.History
                            }) { Text("History") }
                        }
                        if (model.screen == Screen.Library) {
                            TextButton(onClick = {
                                picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
                            }) { Text("Add") }
                        }
                    },
                )
            },
        ) { padding ->
            Column(Modifier.fillMaxSize().padding(padding)) {
                if (model.busy) {
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    when (model.screen) {
                        Screen.Dashboard -> ToolDashboard(onOpen = { model.screen = it })
                        Screen.Optimise -> OptimiseScreen(
                            deleteOriginal = model.deleteOriginal,
                            onDeleteOriginal = { enabled ->
                                model.deleteOriginal = enabled
                                prefs.edit().putBoolean("delete_original", enabled).apply()
                            },
                            historyStore = historyStore,
                            onSaved = { targets -> requestOriginalDeleteAsking(targets) },
                        )
                        Screen.Library -> Library(
                            items = model.items,
                            busy = model.busy,
                            deleteOriginal = model.deleteOriginal,
                            onDeleteOriginal = { enabled ->
                                model.deleteOriginal = enabled
                                prefs.edit().putBoolean("delete_original", enabled).apply()
                            },
                            onOpen = {
                                model.editorId = it
                                model.screen = Screen.Editor
                            },
                            onSaveAll = {
                                scope.launch {
                                    val result = saveDetected(context, model, historyStore)
                                    model.history = historyStore.load()
                                    snackbar.showSnackbar(result.message)
                                    if (model.deleteOriginal) {
                                        requestOriginalDeleteAsking(result.originals)
                                    }
                                }
                            },
                        )
                        Screen.Editor -> {
                            val current = editor
                            if (current == null) {
                                model.screen = Screen.Library
                            } else {
                                Editor(
                                    item = current,
                                    onMode = { mode ->
                                        model.exportMode = mode
                                        prefs.edit().putString(EXPORT_MODE_PREF, mode.name).apply()
                                        model.items.forEach { existing ->
                                            model.update(existing.id) { it.copy(mode = mode) }
                                        }
                                    },
                                    onRect = { rect ->
                                        model.update(current.id) { it.copy(rect = rect, manual = true, error = null) }
                                    },
                                    onSave = {
                                        scope.launch {
                                            val result = exportOne(context, model, historyStore, current.id, share = false)
                                            model.history = historyStore.load()
                                            snackbar.showSnackbar(result.message)
                                            if (model.deleteOriginal && result.original != null) {
                                                requestOriginalDeleteAsking(listOf(result.original))
                                            }
                                        }
                                    },
                                    onShare = {
                                        scope.launch {
                                            val result = exportOne(context, model, historyStore, current.id, share = true)
                                            snackbar.showSnackbar(result.message)
                                        }
                                    },
                                )
                            }
                        }
                        Screen.History -> HistoryScreen(
                            entries = model.history.filter { model.historyFilter == null || it.tool == model.historyFilter },
                            selected = model.selectedHistory,
                            onToggle = { id ->
                                model.selectedHistory = if (id in model.selectedHistory) {
                                    model.selectedHistory - id
                                } else {
                                    model.selectedHistory + id
                                }
                            },
                            onRemoveRecords = {
                                val ids = model.selectedHistory
                                historyStore.remove(ids)
                                model.history = historyStore.load()
                                model.selectedHistory = emptySet()
                            },
                            onDeleteFiles = {
                                val chosen = model.history.filter { it.id in model.selectedHistory }
                                if (chosen.isNotEmpty()) pendingFileDelete = chosen
                            },
                            onClear = {
                                historyStore.clear()
                                model.history = emptyList()
                                model.selectedHistory = emptySet()
                            },
                        )
                    }
                }
            }
        }
        pendingFileDelete?.let { chosen ->
            AlertDialog(
                onDismissRequest = { pendingFileDelete = null },
                title = { Text("Delete saved photos?") },
                text = { Text("This removes ${chosen.size} file${if (chosen.size == 1) "" else "s"} from Pictures. The history rows stay until you remove them.") },
                confirmButton = {
                    TextButton(onClick = {
                        pendingFileDelete = null
                        launchDelete(
                            chosen.map { Uri.parse(it.uri) },
                            "Saved photos removed",
                            emptySet(),
                            chosen.map { it.fileName },
                            originals = false,
                        )
                    }) { Text("Delete") }
                },
                dismissButton = {
                    TextButton(onClick = { pendingFileDelete = null }) { Text("Cancel") }
                },
            )
        }
    }
}

@Composable
private fun Library(
    items: List<PhotoItem>,
    busy: Boolean,
    deleteOriginal: Boolean,
    onDeleteOriginal: (Boolean) -> Unit,
    onOpen: (Long) -> Unit,
    onSaveAll: () -> Unit,
) {
    val ready = items.count { it.manual || (it.analysis.ok && !it.analysis.lowConfidence) }
    Column(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        if (items.isEmpty() && !busy) {
            Column(
                Modifier.fillMaxSize(),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text("Cut the photo out of a story", style = MaterialTheme.typography.headlineSmall)
                Spacer(Modifier.height(8.dp))
                Text(
                    "Pick one or more images. The sharp photo is found automatically and saved to Pictures/PhotoTools as an exact JPEG.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            return
        }
        Row(
            Modifier.fillMaxWidth().padding(vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(
                    "$ready ready · ${items.size - ready} need a manual crop",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    "Delete original after saving",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Switch(checked = deleteOriginal, onCheckedChange = onDeleteOriginal)
        }
        LazyColumn(
            Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            items(items, key = { it.id }) { item ->
                PhotoRow(item, onClick = { onOpen(item.id) })
            }
        }
        Button(
            onClick = onSaveAll,
            enabled = ready > 0,
            modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp),
        ) {
            Text("Save detected")
        }
    }
}

@Composable
private fun PhotoRow(item: PhotoItem, onClick: () -> Unit) {
    val status = when {
        item.error != null -> item.error
        item.savedLabel != null -> item.savedLabel
        item.analysis.lowConfidence && !item.manual -> "Low confidence — adjust before saving"
        item.analysis.ok -> item.analysis.ratio ?: "Custom crop"
        else -> "No rectangle found — adjust"
    }
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable(onClick = onClick).padding(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Image(
            bitmap = item.preview.asImageBitmap(),
            contentDescription = item.name,
            contentScale = ContentScale.Crop,
            modifier = Modifier.size(64.dp).clip(RoundedCornerShape(8.dp)),
        )
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(item.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                status ?: "",
                style = MaterialTheme.typography.bodySmall,
                color = if (item.error != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun Editor(
    item: PhotoItem,
    onMode: (ExportMode) -> Unit,
    onRect: (CropRect) -> Unit,
    onSave: () -> Unit,
    onShare: () -> Unit,
) {
    val mode = item.mode
    val shown = if (mode == ExportMode.LOSSLESS) {
        alignLossless(item.rect, item.analysis.mcuWidth, item.analysis.mcuHeight, item.analysis.imageWidth, item.analysis.imageHeight)
    } else {
        item.rect
    }
    val (ratio, confirmed) = liveRatio(shown.width, shown.height)
    val padLeft = if (mode == ExportMode.LOSSLESS) item.rect.x - shown.x else 0
    val padTop = if (mode == ExportMode.LOSSLESS) item.rect.y - shown.y else 0
    Column(Modifier.fillMaxSize()) {
        CropOverlay(
            bitmap = item.preview.asImageBitmap(),
            imageWidth = item.analysis.imageWidth,
            imageHeight = item.analysis.imageHeight,
            rect = shown,
            lossless = mode == ExportMode.LOSSLESS,
            mcuW = item.analysis.mcuWidth,
            mcuH = item.analysis.mcuHeight,
            onChange = onRect,
            modifier = Modifier.fillMaxWidth().weight(1f).padding(horizontal = 12.dp),
        )
        Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
            if (!item.analysis.ok || (item.analysis.lowConfidence && !item.manual)) {
                Text(
                    if (!item.analysis.ok) {
                        "No sharp rectangle found. Drag the handles to select the photo."
                    } else {
                        "Low confidence. Drag the handles so the crop sits on the photo before saving."
                    },
                    color = MaterialTheme.colorScheme.tertiary,
                    style = MaterialTheme.typography.bodyMedium,
                )
                Spacer(Modifier.height(6.dp))
            }
            val ratioText = buildString {
                append(ratio)
                if (confirmed) append(" · confirmed")
                if (item.analysis.snapped && item.analysis.weakEdge != null && !item.manual) {
                    append(" · ")
                    append(item.analysis.weakEdge)
                    append(" edge placed from the ratio")
                }
            }
            Text(ratioText, style = MaterialTheme.typography.titleMedium)
            Text(
                "${shown.width}×${shown.height} px",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ExportMode.entries.forEach { candidate ->
                    FilterChip(
                        selected = mode == candidate,
                        onClick = { onMode(candidate) },
                        label = { Text(candidate.label) },
                    )
                }
            }
            Spacer(Modifier.height(8.dp))
            Text(
                when (mode) {
                    ExportMode.EXACT_JPEG -> "Exact JPEG re-encodes only the cropped pixels with this photo's own quality tables and color sampling, and keeps the EXIF and color profile. It matches the original crop, with no backdrop strip."
                    ExportMode.LOSSLESS -> losslessNote(item.analysis.mcuWidth, item.analysis.mcuHeight, padLeft, padTop)
                    ExportMode.PNG -> "Exact PNG writes every cropped pixel without JPEG compression."
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(12.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = onSave, modifier = Modifier.weight(1f)) { Text("Save") }
                OutlinedButton(onClick = onShare, modifier = Modifier.weight(1f)) { Text("Share") }
            }
        }
    }
}

@Composable
private fun HistoryScreen(
    entries: List<HistoryEntry>,
    selected: Set<String>,
    onToggle: (String) -> Unit,
    onRemoveRecords: () -> Unit,
    onDeleteFiles: () -> Unit,
    onClear: () -> Unit,
) {
    if (entries.isEmpty()) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text("Nothing saved yet", color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        return
    }
    Column(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(entries.sortedByDescending { it.savedAt }, key = { it.id }) { entry ->
                Row(
                    Modifier.fillMaxWidth().padding(vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(checked = entry.id in selected, onCheckedChange = { onToggle(entry.id) })
                    Column(Modifier.weight(1f)) {
                        Text(entry.fileName, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            buildString {
                                append(entry.tool)
                                append(" · ")
                                append(entry.mode)
                                append(" · ")
                                append(entry.bytes / 1024)
                                append(" KB")
                                if (entry.originalDeleted) append(" · original deleted")
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
        Row(
            Modifier.fillMaxWidth().padding(vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            OutlinedButton(onClick = onRemoveRecords, enabled = selected.isNotEmpty(), modifier = Modifier.weight(1f)) {
                Text("Remove")
            }
            OutlinedButton(onClick = onDeleteFiles, enabled = selected.isNotEmpty(), modifier = Modifier.weight(1f)) {
                Text("Delete files")
            }
        }
        TextButton(onClick = onClear, modifier = Modifier.fillMaxWidth()) { Text("Clear history") }
    }
}

private fun losslessNote(mcuW: Int, mcuH: Int, padLeft: Int, padTop: Int): String {
    val grid = "Lossless keeps the original JPEG data. The top-left corner locks to the ${mcuW}×${mcuH} block grid, so up to ${maxOf(mcuW, mcuH) - 1} px of the blurred backdrop can remain on the top and left. The right and bottom edges are exact."
    return if (padLeft > 0 || padTop > 0) {
        "$grid This crop includes $padLeft px on the left and $padTop px on the top."
    } else {
        "$grid This crop already sits on the grid, so nothing extra is included."
    }
}

private fun loadPhoto(context: android.content.Context, uri: Uri, id: Long, remembered: ExportMode?): PhotoItem {
    val resolver = context.contentResolver
    val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0) else null
    } ?: "photo.jpg"
    val bytes = resolver.openInputStream(uri)?.use { it.readBytes() } ?: error("Could not read $name")
    val analysis = try {
        parseAnalysis(PhotoNative.analyze(bytes))
    } catch (error: Exception) {
        error("Could not read $name: ${error.message}")
    }
    val preview = decodePreview(bytes)
    val rect = analysis.rect ?: defaultRect(analysis.imageWidth, analysis.imageHeight)
    val mode = modeForNewPhoto(remembered, analysis, rect)
    return PhotoItem(
        id = id,
        name = name,
        sourceUri = uri,
        bytes = bytes,
        preview = preview,
        analysis = analysis,
        rect = rect,
        mode = mode,
    )
}

private fun decodePreview(bytes: ByteArray): android.graphics.Bitmap {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    var sample = 1
    while (bounds.outWidth / sample > 1600 || bounds.outHeight / sample > 1600) sample *= 2
    val options = BitmapFactory.Options().apply { inSampleSize = sample }
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
        ?: error("Could not decode a preview")
}

private data class ExportResult(val message: String, val original: OriginalTarget? = null)

private suspend fun exportOne(
    context: android.content.Context,
    model: PhotoModel,
    historyStore: HistoryStore,
    id: Long,
    share: Boolean,
): ExportResult {
    val item = model.items.first { it.id == id }
    val mode = model.exportMode ?: item.mode
    return try {
        val rect = exportRect(item, mode)
        val bytes = withContext(Dispatchers.Default) {
            PhotoNative.export(item.bytes, rect.x, rect.y, rect.width, rect.height, mode.nativeMode)
        }
        val filename = outputName(item.name, mode)
        if (share) {
            withContext(Dispatchers.Main) { shareBytes(context, filename, mode.mime, bytes) }
            ExportResult("Shared $filename")
        } else {
            val entry = withContext(Dispatchers.IO) {
                val uri = saveToPictures(context, filename, mode.mime, bytes)
                historyStore.add(filename, uri, bytes.size.toLong(), mode.label, item.preview)
            }
            model.update(id) { it.copy(savedLabel = "Saved $filename", error = null, manual = true, mode = mode) }
            ExportResult("Saved to Pictures/PhotoTools", OriginalTarget(entry.id, item.name, item.sourceUri))
        }
    } catch (error: Exception) {
        model.update(id) { it.copy(error = error.message ?: "Export failed") }
        ExportResult(error.message ?: "Export failed")
    }
}

private data class BatchResult(val message: String, val originals: List<OriginalTarget>)

private suspend fun saveDetected(
    context: android.content.Context,
    model: PhotoModel,
    historyStore: HistoryStore,
): BatchResult {
    var saved = 0
    var skipped = 0
    var failed = 0
    val originals = mutableListOf<OriginalTarget>()
    for (item in model.items) {
        val confident = item.manual || (item.analysis.ok && !item.analysis.lowConfidence)
        if (!confident) {
            skipped += 1
            continue
        }
        val mode = model.exportMode ?: item.mode
        try {
            val rect = exportRect(item, mode)
            val bytes = withContext(Dispatchers.Default) {
                PhotoNative.export(item.bytes, rect.x, rect.y, rect.width, rect.height, mode.nativeMode)
            }
            val filename = outputName(item.name, mode)
            val entry = withContext(Dispatchers.IO) {
                val uri = saveToPictures(context, filename, mode.mime, bytes)
                historyStore.add(filename, uri, bytes.size.toLong(), mode.label, item.preview)
            }
            model.update(item.id) { it.copy(savedLabel = "Saved $filename", error = null, mode = mode) }
            originals += OriginalTarget(entry.id, item.name, item.sourceUri)
            saved += 1
        } catch (error: Exception) {
            model.update(item.id) { it.copy(error = error.message ?: "Export failed") }
            failed += 1
        }
    }
    return BatchResult(
        "Saved $saved to Pictures/PhotoTools. $skipped need a manual crop. $failed failed.",
        originals,
    )
}

private fun exportRect(item: PhotoItem, mode: ExportMode): CropRect {
    return if (mode == ExportMode.LOSSLESS) {
        alignLossless(item.rect, item.analysis.mcuWidth, item.analysis.mcuHeight, item.analysis.imageWidth, item.analysis.imageHeight)
    } else {
        item.rect
    }
}

private fun outputName(source: String, mode: ExportMode): String {
    val stem = source.substringBeforeLast('.').ifBlank { "photo" }.replace(Regex("[^A-Za-z0-9._-]"), "_")
    val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
    return "${stem}_${stamp}_cutout.${mode.extension}"
}
