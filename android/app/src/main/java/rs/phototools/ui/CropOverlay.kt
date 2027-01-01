package rs.phototools.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntSize
import rs.phototools.CropRect
import rs.phototools.OrientedCrop
import kotlin.math.cos
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

private enum class Handle {
    Move, Left, Right, Top, Bottom, TopLeft, TopRight, BottomLeft, BottomRight,
}

private data class Fit(val left: Float, val top: Float, val scale: Float, val width: Float, val height: Float)

private fun fit(viewW: Float, viewH: Float, imageW: Int, imageH: Int): Fit {
    val scale = min(viewW / imageW, viewH / imageH)
    val width = imageW * scale
    val height = imageH * scale
    return Fit((viewW - width) / 2f, (viewH - height) / 2f, scale, width, height)
}

@Composable
fun CropOverlay(
    bitmap: ImageBitmap,
    imageWidth: Int,
    imageHeight: Int,
    rect: CropRect,
    oriented: OrientedCrop? = null,
    lossless: Boolean,
    mcuW: Int,
    mcuH: Int,
    onChange: (CropRect) -> Unit,
    onOrientedChange: ((OrientedCrop) -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val currentRect by rememberUpdatedState(rect)
    val currentOriented by rememberUpdatedState(oriented)
    val currentLossless by rememberUpdatedState(lossless)
    val currentOnOrientedChange by rememberUpdatedState(onOrientedChange)
    var view by remember { mutableStateOf(IntSize.Zero) }
    val accent = androidx.compose.material3.MaterialTheme.colorScheme.primary

    Box(
        modifier
            .onSizeChanged { view = it }
            .pointerInput(imageWidth, imageHeight, mcuW, mcuH) {
                var handle = Handle.Move
                var origin = currentRect
                var orientedOrigin: OrientedCrop? = null
                var accX = 0f
                var accY = 0f
                detectDragGestures(
                    onDragStart = { start ->
                        val fitted = fit(view.width.toFloat(), view.height.toFloat(), imageWidth, imageHeight)
                        origin = currentRect
                        orientedOrigin = currentOriented?.takeIf { it.isRotated && !currentLossless }
                        accX = 0f
                        accY = 0f
                        handle = orientedOrigin?.let { hitOrientedHandle(start, it, fitted) }
                            ?: hitHandle(start, origin, fitted)
                    },
                    onDrag = { change, delta ->
                        change.consume()
                        val fitted = fit(view.width.toFloat(), view.height.toFloat(), imageWidth, imageHeight)
                        if (fitted.scale <= 0f) return@detectDragGestures
                        accX += delta.x / fitted.scale
                        accY += delta.y / fitted.scale
                        val startOriented = orientedOrigin
                        val callback = currentOnOrientedChange
                        if (startOriented != null && callback != null) {
                            callback(
                                dragOriented(
                                    origin = startOriented,
                                    handle = handle,
                                    dx = accX.toDouble(),
                                    dy = accY.toDouble(),
                                    imageW = imageWidth,
                                    imageH = imageHeight,
                                ),
                            )
                        } else {
                            onChange(
                                dragRect(
                                    origin = origin,
                                    handle = handle,
                                    dx = accX.roundToInt(),
                                    dy = accY.roundToInt(),
                                    imageW = imageWidth,
                                    imageH = imageHeight,
                                    lossless = currentLossless,
                                    mcuW = mcuW,
                                    mcuH = mcuH,
                                ),
                            )
                        }
                    },
                )
            },
    ) {
        Image(
            bitmap = bitmap,
            contentDescription = "Selected photo",
            contentScale = ContentScale.Fit,
            modifier = Modifier.fillMaxSize(),
        )
        Canvas(Modifier.fillMaxSize()) {
            val fitted = fit(size.width, size.height, imageWidth, imageHeight)
            val scale = fitted.scale
            val dim = Color.Black.copy(alpha = 0.5f)
            val rotated = oriented?.takeIf { it.isRotated && !lossless }
            val handlePoints: List<Offset>
            if (rotated != null) {
                val corners = rotated.corners().map { (x, y) ->
                    Offset(fitted.left + (x * scale).toFloat(), fitted.top + (y * scale).toFloat())
                }
                val mask = Path().apply {
                    fillType = PathFillType.EvenOdd
                    addRect(
                        androidx.compose.ui.geometry.Rect(
                            fitted.left,
                            fitted.top,
                            fitted.left + fitted.width,
                            fitted.top + fitted.height,
                        ),
                    )
                    moveTo(corners[0].x, corners[0].y)
                    lineTo(corners[1].x, corners[1].y)
                    lineTo(corners[2].x, corners[2].y)
                    lineTo(corners[3].x, corners[3].y)
                    close()
                }
                drawPath(mask, color = dim)
                val outline = Path().apply {
                    moveTo(corners[0].x, corners[0].y)
                    lineTo(corners[1].x, corners[1].y)
                    lineTo(corners[2].x, corners[2].y)
                    lineTo(corners[3].x, corners[3].y)
                    close()
                }
                drawPath(outline, color = accent, style = Stroke(width = 3f))
                handlePoints = listOf(
                    corners[0],
                    corners[1],
                    corners[3],
                    corners[2],
                    midpoint(corners[0], corners[1]),
                    midpoint(corners[3], corners[2]),
                    midpoint(corners[0], corners[3]),
                    midpoint(corners[1], corners[2]),
                )
            } else {
                val l = fitted.left + rect.x * scale
                val t = fitted.top + rect.y * scale
                val r = fitted.left + rect.right * scale
                val b = fitted.top + rect.bottom * scale
                drawRect(dim, Offset(fitted.left, fitted.top), Size(fitted.width, (t - fitted.top).coerceAtLeast(0f)))
                drawRect(dim, Offset(fitted.left, b), Size(fitted.width, (fitted.top + fitted.height - b).coerceAtLeast(0f)))
                drawRect(dim, Offset(fitted.left, t), Size((l - fitted.left).coerceAtLeast(0f), (b - t).coerceAtLeast(0f)))
                drawRect(dim, Offset(r, t), Size((fitted.left + fitted.width - r).coerceAtLeast(0f), (b - t).coerceAtLeast(0f)))
                drawRect(
                    color = accent,
                    topLeft = Offset(l, t),
                    size = Size((r - l).coerceAtLeast(1f), (b - t).coerceAtLeast(1f)),
                    style = Stroke(width = 3f),
                )
                handlePoints = listOf(
                    Offset(l, t), Offset(r, t), Offset(l, b), Offset(r, b),
                    Offset((l + r) / 2f, t), Offset((l + r) / 2f, b),
                    Offset(l, (t + b) / 2f), Offset(r, (t + b) / 2f),
                )
            }
            val handleSize = 18f
            for (point in handlePoints) {
                drawRect(
                    color = Color.White,
                    topLeft = Offset(point.x - handleSize / 2f, point.y - handleSize / 2f),
                    size = Size(handleSize, handleSize),
                )
                drawRect(
                    color = accent,
                    topLeft = Offset(point.x - handleSize / 2f, point.y - handleSize / 2f),
                    size = Size(handleSize, handleSize),
                    style = Stroke(width = 2f),
                )
            }
        }
    }
}

private fun midpoint(a: Offset, b: Offset): Offset = Offset((a.x + b.x) * 0.5f, (a.y + b.y) * 0.5f)

private fun hitOrientedHandle(start: Offset, oriented: OrientedCrop, fitted: Fit): Handle {
    val scale = fitted.scale
    val corners = oriented.corners().map { (x, y) ->
        Offset(fitted.left + (x * scale).toFloat(), fitted.top + (y * scale).toFloat())
    }
    val radius = 36f
    val handles = listOf(
        Handle.TopLeft to corners[0],
        Handle.TopRight to corners[1],
        Handle.BottomRight to corners[2],
        Handle.BottomLeft to corners[3],
        Handle.Top to midpoint(corners[0], corners[1]),
        Handle.Bottom to midpoint(corners[3], corners[2]),
        Handle.Left to midpoint(corners[0], corners[3]),
        Handle.Right to midpoint(corners[1], corners[2]),
    )
    return handles.firstOrNull { (_, point) -> (point - start).getDistance() <= radius }?.first
        ?: Handle.Move
}

private fun dragOriented(
    origin: OrientedCrop,
    handle: Handle,
    dx: Double,
    dy: Double,
    imageW: Int,
    imageH: Int,
): OrientedCrop {
    val minSize = 32.0
    val rad = Math.toRadians(origin.angleDeg)
    val c = cos(rad)
    val s = sin(rad)
    // Project image-space delta onto the crop's local axes.
    val dlx = dx * c + dy * s
    val dly = -dx * s + dy * c

    var left = -origin.width * 0.5
    var right = origin.width * 0.5
    var top = -origin.height * 0.5
    var bottom = origin.height * 0.5

    when (handle) {
        Handle.Left, Handle.TopLeft, Handle.BottomLeft -> left += dlx
        Handle.Right, Handle.TopRight, Handle.BottomRight -> right += dlx
        else -> Unit
    }
    when (handle) {
        Handle.Top, Handle.TopLeft, Handle.TopRight -> top += dly
        Handle.Bottom, Handle.BottomLeft, Handle.BottomRight -> bottom += dly
        else -> Unit
    }
    if (handle == Handle.Move) {
        left += dlx
        right += dlx
        top += dly
        bottom += dly
    }
    if (right - left < minSize) {
        if (handle == Handle.Left || handle == Handle.TopLeft || handle == Handle.BottomLeft) {
            left = right - minSize
        } else {
            right = left + minSize
        }
    }
    if (bottom - top < minSize) {
        if (handle == Handle.Top || handle == Handle.TopLeft || handle == Handle.TopRight) {
            top = bottom - minSize
        } else {
            bottom = top + minSize
        }
    }
    val dcx = (left + right) * 0.5
    val dcy = (top + bottom) * 0.5
    val (ncx, ncy) = origin.localToSource(dcx, dcy)
    return OrientedCrop(
        cx = ncx.coerceIn(0.0, imageW.toDouble()),
        cy = ncy.coerceIn(0.0, imageH.toDouble()),
        width = (right - left).coerceAtMost(maxOf(imageW, imageH).toDouble()),
        height = (bottom - top).coerceAtMost(maxOf(imageW, imageH).toDouble()),
        angleDeg = origin.angleDeg,
    )
}

private fun hitHandle(start: Offset, rect: CropRect, fitted: Fit): Handle {
    val scale = fitted.scale
    fun vx(x: Int) = fitted.left + x * scale
    fun vy(y: Int) = fitted.top + y * scale
    val radius = 36f
    val corners = listOf(
        Handle.TopLeft to Offset(vx(rect.x), vy(rect.y)),
        Handle.TopRight to Offset(vx(rect.right), vy(rect.y)),
        Handle.BottomLeft to Offset(vx(rect.x), vy(rect.bottom)),
        Handle.BottomRight to Offset(vx(rect.right), vy(rect.bottom)),
        Handle.Top to Offset((vx(rect.x) + vx(rect.right)) / 2f, vy(rect.y)),
        Handle.Bottom to Offset((vx(rect.x) + vx(rect.right)) / 2f, vy(rect.bottom)),
        Handle.Left to Offset(vx(rect.x), (vy(rect.y) + vy(rect.bottom)) / 2f),
        Handle.Right to Offset(vx(rect.right), (vy(rect.y) + vy(rect.bottom)) / 2f),
    )
    return corners.firstOrNull { (_, point) -> (point - start).getDistance() <= radius }?.first
        ?: Handle.Move
}

private fun dragRect(
    origin: CropRect,
    handle: Handle,
    dx: Int,
    dy: Int,
    imageW: Int,
    imageH: Int,
    lossless: Boolean,
    mcuW: Int,
    mcuH: Int,
): CropRect {
    val minSize = 32
    var left = origin.x
    var top = origin.y
    var right = origin.right
    var bottom = origin.bottom
    when (handle) {
        Handle.Left, Handle.TopLeft, Handle.BottomLeft -> left += dx
        Handle.Right, Handle.TopRight, Handle.BottomRight -> right += dx
        else -> Unit
    }
    when (handle) {
        Handle.Top, Handle.TopLeft, Handle.TopRight -> top += dy
        Handle.Bottom, Handle.BottomLeft, Handle.BottomRight -> bottom += dy
        else -> Unit
    }
    if (handle == Handle.Move) {
        left += dx
        right += dx
        top += dy
        bottom += dy
    }
    if (right - left < minSize) {
        if (handle == Handle.Left || handle == Handle.TopLeft || handle == Handle.BottomLeft) {
            left = right - minSize
        } else {
            right = left + minSize
        }
    }
    if (bottom - top < minSize) {
        if (handle == Handle.Top || handle == Handle.TopLeft || handle == Handle.TopRight) {
            top = bottom - minSize
        } else {
            bottom = top + minSize
        }
    }
    if (lossless && (handle == Handle.Left || handle == Handle.TopLeft || handle == Handle.BottomLeft || handle == Handle.Move)) {
        left = snapDown(left, mcuW)
    }
    if (lossless && (handle == Handle.Top || handle == Handle.TopLeft || handle == Handle.TopRight || handle == Handle.Move)) {
        top = snapDown(top, mcuH)
    }
    if (left < 0) {
        right -= left
        left = 0
    }
    if (top < 0) {
        bottom -= top
        top = 0
    }
    if (right > imageW) {
        val shift = right - imageW
        if (handle == Handle.Move) left -= shift
        right = imageW
    }
    if (bottom > imageH) {
        val shift = bottom - imageH
        if (handle == Handle.Move) top -= shift
        bottom = imageH
    }
    left = left.coerceIn(0, imageW - minSize)
    top = top.coerceIn(0, imageH - minSize)
    right = right.coerceIn(left + minSize, imageW)
    bottom = bottom.coerceIn(top + minSize, imageH)
    if (lossless && handle == Handle.Move) {
        val width = right - left
        val height = bottom - top
        left = snapDown(left, mcuW).coerceIn(0, (imageW - width).coerceAtLeast(0))
        top = snapDown(top, mcuH).coerceIn(0, (imageH - height).coerceAtLeast(0))
        right = left + width
        bottom = top + height
    }
    return CropRect(left, top, right - left, bottom - top)
}

private fun snapDown(value: Int, grid: Int): Int {
    if (grid <= 1) return value.coerceAtLeast(0)
    val positive = value.coerceAtLeast(0)
    return positive - Math.floorMod(positive, grid)
}
