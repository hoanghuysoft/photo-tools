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
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearWavyProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MediumFlexibleTopAppBar
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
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
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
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
import rs.phototools.OrientedCrop
import rs.phototools.OriginalTarget
import rs.phototools.PhotoItem
import rs.phototools.PhotoNative
import rs.phototools.R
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
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.abs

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

    val openPicker: () -> Unit = {
        picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
    }

    BackHandler(enabled = model.screen != Screen.Dashboard) {
        model.editorId = null
        model.screen = if (model.screen == Screen.Editor) Screen.Library else Screen.Dashboard
    }

    PhotoToolsTheme(dark = dark) {
        val scrollBehavior = TopAppBarDefaults.exitUntilCollapsedScrollBehavior()
        val readyCount = model.items.count { it.manual || (it.analysis.ok && !it.analysis.lowConfidence) }
        val filteredHistory = model.history.filter { model.historyFilter == null || it.tool == model.historyFilter }
        val effectsSpec = MaterialTheme.motionScheme.defaultEffectsSpec<Float>()

        Scaffold(
            modifier = Modifier
                .fillMaxSize()
                .then(
                    if (model.screen != Screen.Editor) {
                        Modifier.nestedScroll(scrollBehavior.nestedScrollConnection)
                    } else {
                        Modifier
                    },
                ),
            snackbarHost = { SnackbarHost(snackbar) },
            topBar = {
                val navIcon: @Composable () -> Unit = {
                    if (model.screen != Screen.Dashboard) {
                        IconButton(onClick = {
                            model.editorId = null
                            model.screen = if (model.screen == Screen.Editor) Screen.Library else Screen.Dashboard
                        }) {
                            Icon(
                                painter = painterResource(R.drawable.ic_arrow_back),
                                contentDescription = "Back",
                            )
                        }
                    }
                }
                val barActions: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit = {
                    if (model.screen == Screen.Dashboard || model.screen == Screen.Library || model.screen == Screen.Optimise) {
                        IconButton(onClick = {
                            model.historyFilter = when (model.screen) {
                                Screen.Optimise -> "Auto Optimise"
                                Screen.Library -> "Story Cutout"
                                else -> null
                            }
                            model.screen = Screen.History
                        }) {
                            Icon(
                                painter = painterResource(R.drawable.ic_history),
                                contentDescription = "History",
                            )
                        }
                    }
                    IconButton(onClick = { dark = !dark }) {
                        Icon(
                            painter = painterResource(if (dark) R.drawable.ic_light_mode else R.drawable.ic_dark_mode),
                            contentDescription = if (dark) "Switch to light theme" else "Switch to dark theme",
                        )
                    }
                }

                if (model.screen == Screen.Editor) {
                    TopAppBar(
                        title = {
                            Text(
                                editor?.name ?: "Story Cutout",
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                        navigationIcon = navIcon,
                        actions = barActions,
                    )
                } else {
                    MediumFlexibleTopAppBar(
                        title = {
                            Text(
                                when (model.screen) {
                                    Screen.Dashboard -> "Photo Tools"
                                    Screen.History -> model.historyFilter ?: "History"
                                    Screen.Library -> "Story Cutout"
                                    Screen.Optimise -> "Auto Optimise"
                                    Screen.Editor -> "Story Cutout"
                                },
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                        subtitle = {
                            Text(
                                when (model.screen) {
                                    Screen.Dashboard -> "Offline cutout & compression utilities"
                                    Screen.Library -> if (model.items.isEmpty()) {
                                        "Extract & straighten story photos"
                                    } else {
                                        "$readyCount ready · ${model.items.size - readyCount} need review"
                                    }
                                    Screen.Optimise -> "Smallest file at target similarity"
                                    Screen.History -> when (filteredHistory.size) {
                                        0 -> "Nothing saved yet"
                                        1 -> "1 saved export"
                                        else -> "${filteredHistory.size} saved exports"
                                    }
                                    Screen.Editor -> ""
                                },
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                        navigationIcon = navIcon,
                        actions = barActions,
                        scrollBehavior = scrollBehavior,
                    )
                }
            },
            floatingActionButton = {
                if (model.screen == Screen.Library && model.items.isNotEmpty()) {
                    ExtendedFloatingActionButton(
                        onClick = openPicker,
                        icon = {
                            Icon(
                                painter = painterResource(R.drawable.ic_add),
                                contentDescription = null,
                            )
                        },
                        text = { Text("Add photos") },
                    )
                }
            },
        ) { padding ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
            ) {
                AnimatedVisibility(visible = model.busy) {
                    LinearWavyProgressIndicator(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 6.dp),
                    )
                }
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    AnimatedContent(
                        targetState = model.screen,
                        transitionSpec = {
                            (fadeIn(animationSpec = effectsSpec) + scaleIn(initialScale = 0.98f))
                                .togetherWith(fadeOut(animationSpec = effectsSpec))
                        },
                        label = "screen_transition",
                    ) { screen ->
                        when (screen) {
                            Screen.Dashboard -> ToolDashboard(
                                historyCount = model.history.size,
                                onOpen = { model.screen = it },
                                onOpenHistory = {
                                    model.historyFilter = null
                                    model.screen = Screen.History
                                },
                            )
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
                                onAdd = openPicker,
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
                                            model.update(current.id) { it.copy(rect = rect, oriented = null, manual = true, error = null) }
                                        },
                                        onOriented = { next ->
                                            model.update(current.id) {
                                                it.copy(
                                                    oriented = next,
                                                    rect = next.boundingRect(it.analysis.imageWidth, it.analysis.imageHeight),
                                                    manual = true,
                                                    error = null,
                                                )
                                            }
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
                                entries = filteredHistory,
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
        }
        pendingFileDelete?.let { chosen ->
            AlertDialog(
                onDismissRequest = { pendingFileDelete = null },
                title = { Text("Delete saved photos?") },
                text = {
                    Text(
                        "This removes ${chosen.size} file${if (chosen.size == 1) "" else "s"} from Pictures. History rows stay until you remove them.",
                    )
                },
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
    onAdd: () -> Unit,
    onOpen: (Long) -> Unit,
    onSaveAll: () -> Unit,
) {
    val ready = items.count { it.manual || (it.analysis.ok && !it.analysis.lowConfidence) }
    if (items.isEmpty() && !busy) {
        EmptyStateCard(
            iconRes = R.drawable.ic_crop,
            title = "Cut the photo out of a story",
            body = "Pick one or more story screenshots. Sharp edges are detected and tilted photos are straightened automatically.",
            actionLabel = "Choose photos",
            actionIconRes = R.drawable.ic_photo_library,
            onAction = onAdd,
            modifier = Modifier.fillMaxSize(),
        )
        return
    }
    Column(Modifier.fillMaxSize()) {
        LazyColumn(
            modifier = Modifier.weight(1f),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 92.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            item(key = "delete_pref") {
                SectionCard(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 10.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text("Delete original after saving", style = MaterialTheme.typography.bodyLarge)
                            Text(
                                "Prompts for confirmation once saved to Pictures/PhotoTools.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Switch(checked = deleteOriginal, onCheckedChange = onDeleteOriginal)
                    }
                }
            }
            items(items, key = { it.id }) { item ->
                PhotoRow(item, onClick = { onOpen(item.id) })
            }
        }
        Surface(
            modifier = Modifier.fillMaxWidth(),
            color = MaterialTheme.colorScheme.surfaceContainerLow,
            shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp),
        ) {
            Button(
                onClick = onSaveAll,
                enabled = ready > 0,
                modifier = Modifier
                    .fillMaxWidth()
                    .navigationBarsPadding()
                    .padding(horizontal = 16.dp, vertical = 12.dp),
            ) {
                Icon(
                    painter = painterResource(R.drawable.ic_save),
                    contentDescription = null,
                    modifier = Modifier.padding(end = 8.dp).size(18.dp),
                )
                Text(if (ready > 0) "Save $ready detected" else "Adjust photos to save")
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PhotoRow(item: PhotoItem, onClick: () -> Unit) {
    val rotated = item.oriented?.takeIf { it.isRotated }
    val needsReview = !item.manual && (!item.analysis.ok || item.analysis.lowConfidence)
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Row(
            modifier = Modifier.padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Image(
                bitmap = item.preview.asImageBitmap(),
                contentDescription = item.name,
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .size(68.dp)
                    .clip(RoundedCornerShape(14.dp)),
            )
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    item.name,
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    when {
                        item.error != null -> StatusPill(
                            text = "Error",
                            containerColor = MaterialTheme.colorScheme.errorContainer,
                            contentColor = MaterialTheme.colorScheme.onErrorContainer,
                        )
                        item.savedLabel != null -> StatusPill(
                            text = "Saved",
                            containerColor = MaterialTheme.colorScheme.primaryContainer,
                            contentColor = MaterialTheme.colorScheme.onPrimaryContainer,
                            iconRes = R.drawable.ic_check,
                        )
                        needsReview -> StatusPill(
                            text = if (!item.analysis.ok) "No frame · adjust" else "Low confidence",
                            containerColor = MaterialTheme.colorScheme.tertiaryContainer,
                            contentColor = MaterialTheme.colorScheme.onTertiaryContainer,
                        )
                        else -> StatusPill(
                            text = item.analysis.ratio ?: "Custom crop",
                            containerColor = MaterialTheme.colorScheme.secondaryContainer,
                            contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                        )
                    }
                    if (rotated != null && item.mode != ExportMode.LOSSLESS) {
                        StatusPill(
                            text = String.format(Locale.US, "%.1f°", abs(rotated.angleDeg)),
                            containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                            contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
                            iconRes = R.drawable.ic_rotate_right,
                        )
                    }
                }
                if (item.error != null) {
                    Text(
                        item.error,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            Icon(
                painter = painterResource(R.drawable.ic_chevron_right),
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Editor(
    item: PhotoItem,
    onMode: (ExportMode) -> Unit,
    onRect: (CropRect) -> Unit,
    onOriented: (OrientedCrop) -> Unit,
    onSave: () -> Unit,
    onShare: () -> Unit,
) {
    val mode = item.mode
    val rotated = item.oriented?.takeIf { it.isRotated }
    val shown = if (mode == ExportMode.LOSSLESS) {
        alignLossless(item.rect, item.analysis.mcuWidth, item.analysis.mcuHeight, item.analysis.imageWidth, item.analysis.imageHeight)
    } else {
        item.rect
    }
    val (displayW, displayH) = if (mode != ExportMode.LOSSLESS && rotated != null) {
        item.outputSize
    } else {
        shown.width to shown.height
    }
    val (ratio, confirmed) = liveRatio(displayW, displayH)
    val padLeft = if (mode == ExportMode.LOSSLESS) item.rect.x - shown.x else 0
    val padTop = if (mode == ExportMode.LOSSLESS) item.rect.y - shown.y else 0

    Column(Modifier.fillMaxSize()) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .padding(horizontal = 12.dp, vertical = 6.dp)
                .clip(RoundedCornerShape(24.dp))
                .background(MaterialTheme.colorScheme.surfaceContainerLowest),
        ) {
            CropOverlay(
                bitmap = item.preview.asImageBitmap(),
                imageWidth = item.analysis.imageWidth,
                imageHeight = item.analysis.imageHeight,
                rect = shown,
                oriented = if (mode == ExportMode.LOSSLESS) null else rotated,
                lossless = mode == ExportMode.LOSSLESS,
                mcuW = item.analysis.mcuWidth,
                mcuH = item.analysis.mcuHeight,
                onChange = onRect,
                onOrientedChange = onOriented,
                modifier = Modifier
                    .fillMaxSize()
                    .padding(6.dp),
            )
        }

        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
            color = MaterialTheme.colorScheme.surfaceContainerLow,
        ) {
            Column(
                modifier = Modifier
                    .navigationBarsPadding()
                    .padding(horizontal = 20.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                if (!item.analysis.ok || (item.analysis.lowConfidence && !item.manual)) {
                    Surface(
                        shape = RoundedCornerShape(16.dp),
                        color = MaterialTheme.colorScheme.tertiaryContainer,
                        contentColor = MaterialTheme.colorScheme.onTertiaryContainer,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(
                            if (!item.analysis.ok) {
                                "No sharp rectangle found. Drag the handles to select the photo."
                            } else {
                                "Low confidence. Drag the handles so the crop sits on the photo before saving."
                            },
                            style = MaterialTheme.typography.bodySmall,
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
                        )
                    }
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(ratio, style = MaterialTheme.typography.headlineSmall)
                            Text(
                                "${displayW}×${displayH} px",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            if (confirmed) {
                                StatusPill(
                                    text = "Confirmed",
                                    containerColor = MaterialTheme.colorScheme.primaryContainer,
                                    contentColor = MaterialTheme.colorScheme.onPrimaryContainer,
                                    iconRes = R.drawable.ic_check,
                                )
                            }
                            if (rotated != null && mode != ExportMode.LOSSLESS) {
                                StatusPill(
                                    text = String.format(Locale.US, "Straightened %.1f°", abs(rotated.angleDeg)),
                                    iconRes = R.drawable.ic_rotate_right,
                                )
                            }
                            if (item.analysis.snapped && item.analysis.weakEdge != null && !item.manual) {
                                StatusPill(text = "${item.analysis.weakEdge} placed from ratio")
                            }
                        }
                    }
                }

                ExpressiveSegmentedChoice(
                    options = ExportMode.entries.map { it to it.label },
                    selected = mode,
                    onSelect = onMode,
                )

                Text(
                    when (mode) {
                        ExportMode.EXACT_JPEG -> if (rotated != null) {
                            "Straightens the tilted photo and re-encodes with its own quality tables and color sampling, keeping EXIF and color profile."
                        } else {
                            "Re-encodes only the cropped pixels with this photo's quality tables and color sampling, keeping EXIF and color profile."
                        }
                        ExportMode.LOSSLESS -> losslessNote(item.analysis.mcuWidth, item.analysis.mcuHeight, padLeft, padTop, rotated != null)
                        ExportMode.PNG -> if (rotated != null) {
                            "Straightens the tilted photo and writes every pixel without JPEG compression."
                        } else {
                            "Writes every cropped pixel without JPEG compression."
                        }
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )

                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Button(onClick = onSave, modifier = Modifier.weight(1f)) {
                        Icon(
                            painter = painterResource(R.drawable.ic_save),
                            contentDescription = null,
                            modifier = Modifier.padding(end = 8.dp).size(18.dp),
                        )
                        Text("Save")
                    }
                    FilledTonalButton(onClick = onShare, modifier = Modifier.weight(1f)) {
                        Icon(
                            painter = painterResource(R.drawable.ic_share),
                            contentDescription = null,
                            modifier = Modifier.padding(end = 8.dp).size(18.dp),
                        )
                        Text("Share")
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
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
        EmptyStateCard(
            iconRes = R.drawable.ic_history,
            title = "Nothing saved yet",
            body = "Exported cutouts and optimised photos will appear here with quick cleanup controls.",
            modifier = Modifier.fillMaxSize(),
        )
        return
    }
    Column(Modifier.fillMaxSize()) {
        LazyColumn(
            modifier = Modifier.weight(1f),
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            items(entries.sortedByDescending { it.savedAt }, key = { it.id }) { entry ->
                val thumb = remember(entry.thumbFile) {
                    runCatching {
                        val file = File(entry.thumbFile)
                        if (file.exists()) BitmapFactory.decodeFile(file.absolutePath) else null
                    }.getOrNull()
                }
                val isSelected = entry.id in selected
                Surface(
                    onClick = { onToggle(entry.id) },
                    modifier = Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(20.dp),
                    color = if (isSelected) {
                        MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.55f)
                    } else {
                        MaterialTheme.colorScheme.surfaceContainerLow
                    },
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Checkbox(checked = isSelected, onCheckedChange = { onToggle(entry.id) })
                        if (thumb != null) {
                            Image(
                                bitmap = thumb.asImageBitmap(),
                                contentDescription = entry.fileName,
                                contentScale = ContentScale.Crop,
                                modifier = Modifier
                                    .size(56.dp)
                                    .clip(RoundedCornerShape(12.dp)),
                            )
                        }
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(
                                entry.fileName,
                                style = MaterialTheme.typography.titleSmall,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                StatusPill(
                                    text = entry.tool,
                                    containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                                    contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                StatusPill(
                                    text = "${entry.mode} · ${entry.bytes / 1024} KB",
                                    containerColor = MaterialTheme.colorScheme.secondaryContainer,
                                    contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                                )
                                if (entry.originalDeleted) {
                                    StatusPill(
                                        text = "Original deleted",
                                        containerColor = MaterialTheme.colorScheme.tertiaryContainer,
                                        contentColor = MaterialTheme.colorScheme.onTertiaryContainer,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp),
            color = MaterialTheme.colorScheme.surfaceContainerLow,
        ) {
            Column(
                modifier = Modifier
                    .navigationBarsPadding()
                    .padding(horizontal = 16.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedButton(
                        onClick = onRemoveRecords,
                        enabled = selected.isNotEmpty(),
                        modifier = Modifier.weight(1f),
                    ) {
                        Text("Remove (${selected.size})")
                    }
                    FilledTonalButton(
                        onClick = onDeleteFiles,
                        enabled = selected.isNotEmpty(),
                        colors = ButtonDefaults.filledTonalButtonColors(
                            containerColor = MaterialTheme.colorScheme.errorContainer,
                            contentColor = MaterialTheme.colorScheme.onErrorContainer,
                        ),
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(
                            painter = painterResource(R.drawable.ic_delete),
                            contentDescription = null,
                            modifier = Modifier.padding(end = 6.dp).size(18.dp),
                        )
                        Text("Delete files")
                    }
                }
                TextButton(onClick = onClear, modifier = Modifier.fillMaxWidth()) {
                    Text("Clear history list")
                }
            }
        }
    }
}

private fun losslessNote(mcuW: Int, mcuH: Int, padLeft: Int, padTop: Int, rotated: Boolean): String {
    if (rotated) {
        return "Lossless cannot straighten a tilted photo, so it crops the upright bounding box on the ${mcuW}×${mcuH} block grid (including blurred corners). Pick Exact JPEG or Exact PNG to straighten it."
    }
    val grid = "Top-left locks to the ${mcuW}×${mcuH} block grid, so up to ${maxOf(mcuW, mcuH) - 1} px of backdrop can remain on the top and left. Right and bottom are exact."
    return if (padLeft > 0 || padTop > 0) {
        "$grid Includes $padLeft px left and $padTop px top."
    } else {
        "$grid Already on the grid — nothing extra is included."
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
    val oriented = analysis.oriented?.takeIf { it.isRotated }
    val mode = modeForNewPhoto(remembered, analysis, rect)
    return PhotoItem(
        id = id,
        name = name,
        sourceUri = uri,
        bytes = bytes,
        preview = preview,
        analysis = analysis,
        rect = rect,
        oriented = oriented,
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
        val bytes = withContext(Dispatchers.Default) {
            exportItemBytes(item, mode)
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
            val bytes = withContext(Dispatchers.Default) {
                exportItemBytes(item, mode)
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

private fun exportItemBytes(item: PhotoItem, mode: ExportMode): ByteArray {
    val oriented = item.oriented?.takeIf { it.isRotated }
    return if (mode != ExportMode.LOSSLESS && oriented != null) {
        PhotoNative.exportOriented(
            item.bytes,
            oriented.cx,
            oriented.cy,
            oriented.width,
            oriented.height,
            oriented.angleDeg,
            mode.nativeMode,
        )
    } else {
        val rect = exportRect(item, mode)
        PhotoNative.export(item.bytes, rect.x, rect.y, rect.width, rect.height, mode.nativeMode)
    }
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
