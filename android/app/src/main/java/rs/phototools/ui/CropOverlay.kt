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
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntSize
import rs.phototools.CropRect
import kotlin.math.min
import kotlin.math.roundToInt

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
    lossless: Boolean,
    mcuW: Int,
    mcuH: Int,
    onChange: (CropRect) -> Unit,
    modifier: Modifier = Modifier,
) {
    val currentRect by rememberUpdatedState(rect)
    val currentLossless by rememberUpdatedState(lossless)
    var view by remember { mutableStateOf(IntSize.Zero) }
    val accent = androidx.compose.material3.MaterialTheme.colorScheme.primary

    Box(
        modifier
            .onSizeChanged { view = it }
            .pointerInput(imageWidth, imageHeight, mcuW, mcuH) {
                var handle = Handle.Move
                var origin = currentRect
                var accX = 0f
                var accY = 0f
                detectDragGestures(
                    onDragStart = { start ->
                        val fitted = fit(view.width.toFloat(), view.height.toFloat(), imageWidth, imageHeight)
                        origin = currentRect
                        accX = 0f
                        accY = 0f
                        handle = hitHandle(start, origin, fitted)
                    },
                    onDrag = { change, delta ->
                        change.consume()
                        val fitted = fit(view.width.toFloat(), view.height.toFloat(), imageWidth, imageHeight)
                        if (fitted.scale <= 0f) return@detectDragGestures
                        accX += delta.x / fitted.scale
                        accY += delta.y / fitted.scale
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
            val l = fitted.left + rect.x * scale
            val t = fitted.top + rect.y * scale
            val r = fitted.left + rect.right * scale
            val b = fitted.top + rect.bottom * scale
            val dim = Color.Black.copy(alpha = 0.5f)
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
            val handleSize = 18f
            val points = listOf(
                Offset(l, t), Offset(r, t), Offset(l, b), Offset(r, b),
                Offset((l + r) / 2f, t), Offset((l + r) / 2f, b),
                Offset(l, (t + b) / 2f), Offset(r, (t + b) / 2f),
            )
            for (point in points) {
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
