package rs.phototools

import android.graphics.Bitmap
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.roundToInt
import kotlin.math.sin

data class CropRect(
    val x: Int,
    val y: Int,
    val width: Int,
    val height: Int,
) {
    val right: Int get() = x + width
    val bottom: Int get() = y + height
}

data class OrientedCrop(
    val cx: Double,
    val cy: Double,
    val width: Double,
    val height: Double,
    val angleDeg: Double,
) {
    val isRotated: Boolean get() = abs(angleDeg) > 0.15

    fun localToSource(lx: Double, ly: Double): Pair<Double, Double> {
        val rad = Math.toRadians(angleDeg)
        val c = cos(rad)
        val s = sin(rad)
        return (cx + lx * c - ly * s) to (cy + lx * s + ly * c)
    }

    /** Corners [TL, TR, BR, BL] in source pixel coordinates. */
    fun corners(): List<Pair<Double, Double>> {
        val hw = width * 0.5
        val hh = height * 0.5
        return listOf(
            localToSource(-hw, -hh),
            localToSource(hw, -hh),
            localToSource(hw, hh),
            localToSource(-hw, hh),
        )
    }

    fun boundingRect(imageW: Int, imageH: Int): CropRect {
        val pts = corners()
        val minX = pts.minOf { it.first }
        val maxX = pts.maxOf { it.first }
        val minY = pts.minOf { it.second }
        val maxY = pts.maxOf { it.second }
        val x0 = floor(minX).toInt().coerceIn(0, (imageW - 1).coerceAtLeast(0))
        val y0 = floor(minY).toInt().coerceIn(0, (imageH - 1).coerceAtLeast(0))
        val x1 = ceil(maxX).toInt().coerceIn((x0 + 1).coerceAtMost(imageW), imageW)
        val y1 = ceil(maxY).toInt().coerceIn((y0 + 1).coerceAtMost(imageH), imageH)
        return CropRect(x0, y0, (x1 - x0).coerceAtLeast(1), (y1 - y0).coerceAtLeast(1))
    }
}

enum class ExportMode(val nativeMode: Int, val label: String, val mime: String, val extension: String) {
    LOSSLESS(PhotoNative.MODE_LOSSLESS, "Lossless", "image/jpeg", "jpg"),
    EXACT_JPEG(PhotoNative.MODE_EXACT_JPEG, "Exact JPEG", "image/jpeg", "jpg"),
    PNG(PhotoNative.MODE_PNG, "Exact PNG", "image/png", "png"),
}

data class Analysis(
    val ok: Boolean,
    val imageWidth: Int,
    val imageHeight: Int,
    val mcuWidth: Int,
    val mcuHeight: Int,
    val x: Int = 0,
    val y: Int = 0,
    val width: Int = 0,
    val height: Int = 0,
    val angleDeg: Double = 0.0,
    val orientedCx: Double = 0.0,
    val orientedCy: Double = 0.0,
    val orientedWidth: Double = 0.0,
    val orientedHeight: Double = 0.0,
    val ratio: String? = null,
    val confirmed: Boolean = false,
    val weakEdge: String? = null,
    val snapped: Boolean = false,
    val aspect: Double = 0.0,
    val confidence: Double = 0.0,
    val lowConfidence: Boolean = false,
    val message: String? = null,
) {
    val rect: CropRect?
        get() = if (ok && width > 0 && height > 0) CropRect(x, y, width, height) else null

    val oriented: OrientedCrop?
        get() = if (ok && orientedWidth > 0.0 && orientedHeight > 0.0) {
            OrientedCrop(orientedCx, orientedCy, orientedWidth, orientedHeight, angleDeg)
        } else {
            null
        }
}

fun parseAnalysis(json: String): Analysis {
    val objectJson = JSONObject(json)
    return Analysis(
        ok = objectJson.optBoolean("ok"),
        imageWidth = objectJson.getInt("imageWidth"),
        imageHeight = objectJson.getInt("imageHeight"),
        mcuWidth = objectJson.getInt("mcuWidth"),
        mcuHeight = objectJson.getInt("mcuHeight"),
        x = objectJson.optInt("x"),
        y = objectJson.optInt("y"),
        width = objectJson.optInt("width"),
        height = objectJson.optInt("height"),
        angleDeg = objectJson.optDouble("angleDeg", 0.0),
        orientedCx = objectJson.optDouble("orientedCx", 0.0),
        orientedCy = objectJson.optDouble("orientedCy", 0.0),
        orientedWidth = objectJson.optDouble("orientedWidth", 0.0),
        orientedHeight = objectJson.optDouble("orientedHeight", 0.0),
        ratio = objectJson.optString("ratio").takeUnless { objectJson.isNull("ratio") || it.isEmpty() },
        confirmed = objectJson.optBoolean("confirmed"),
        weakEdge = objectJson.optString("weakEdge").takeUnless { objectJson.isNull("weakEdge") || it.isEmpty() },
        snapped = objectJson.optBoolean("snapped"),
        aspect = objectJson.optDouble("aspect"),
        confidence = objectJson.optDouble("confidence"),
        lowConfidence = objectJson.optBoolean("lowConfidence") || objectJson.optDouble("confidence") < 0.5,
        message = objectJson.optString("message").takeUnless { objectJson.isNull("message") || it.isEmpty() },
    )
}

const val EXPORT_MODE_PREF = "export_mode"

/** Lossless is exact only when the crop origin already sits on the MCU grid. */
fun initialMode(rect: CropRect, analysis: Analysis): ExportMode {
    if (analysis.oriented?.isRotated == true) return ExportMode.EXACT_JPEG
    val onGrid = analysis.mcuWidth > 0 && analysis.mcuHeight > 0 &&
        rect.x % analysis.mcuWidth == 0 && rect.y % analysis.mcuHeight == 0
    return if (onGrid) ExportMode.LOSSLESS else ExportMode.EXACT_JPEG
}

/**
 * A mode the user picked is kept. With no saved choice, a new photo still
 * starts on [initialMode] (Exact JPEG, or Lossless when the origin is on the MCU grid).
 */
fun modeForNewPhoto(remembered: ExportMode?, analysis: Analysis, rect: CropRect): ExportMode {
    remembered?.let { return it }
    return if (analysis.ok && !analysis.lowConfidence) initialMode(rect, analysis) else ExportMode.EXACT_JPEG
}

/** Same standard ratios as `photo-tools-core`, within 1%. */
fun liveRatio(width: Int, height: Int): Pair<String, Boolean> {
    if (width <= 0 || height <= 0) return "—" to false
    val aspect = width.toDouble() / height.toDouble()
    val ratios = listOf(
        "3:4" to 3.0 / 4.0,
        "4:3" to 4.0 / 3.0,
        "9:16" to 9.0 / 16.0,
        "16:9" to 16.0 / 9.0,
        "1:1" to 1.0,
        "4:5" to 4.0 / 5.0,
        "5:4" to 5.0 / 4.0,
        "2:3" to 2.0 / 3.0,
        "3:2" to 3.0 / 2.0,
    )
    val best = ratios.minBy { abs(aspect - it.second) / it.second }
    val error = abs(aspect - best.second) / best.second
    return if (error <= 0.01) {
        best.first to true
    } else {
        String.format(java.util.Locale.US, "%.2f:1", aspect) to false
    }
}

fun alignLossless(rect: CropRect, mcuW: Int, mcuH: Int, imageW: Int, imageH: Int): CropRect {
    val gridW = mcuW.coerceAtLeast(1)
    val gridH = mcuH.coerceAtLeast(1)
    val x = rect.x - Math.floorMod(rect.x, gridW)
    val y = rect.y - Math.floorMod(rect.y, gridH)
    val right = rect.right.coerceAtMost(imageW)
    val bottom = rect.bottom.coerceAtMost(imageH)
    return CropRect(x, y, (right - x).coerceAtLeast(1), (bottom - y).coerceAtLeast(1))
}

fun defaultRect(imageW: Int, imageH: Int): CropRect {
    val portrait = imageH >= imageW
    val ratio = if (portrait) 3.0 / 4.0 else 4.0 / 3.0
    var width = (imageW * 0.72).toInt().coerceAtLeast(32)
    var height = (width / ratio).toInt().coerceAtLeast(32)
    val maxH = (imageH * 0.72).toInt().coerceAtLeast(32)
    if (height > maxH) {
        height = maxH
        width = (height * ratio).toInt().coerceAtLeast(32)
    }
    width = width.coerceAtMost(imageW)
    height = height.coerceAtMost(imageH)
    val x = ((imageW - width) / 2).coerceAtLeast(0)
    val y = ((imageH - height) / 2).coerceAtLeast(0)
    return CropRect(x, y, width, height)
}

data class PhotoItem(
    val id: Long,
    val name: String,
    val sourceUri: android.net.Uri,
    val bytes: ByteArray,
    val preview: Bitmap,
    val analysis: Analysis,
    val rect: CropRect,
    val oriented: OrientedCrop? = null,
    val mode: ExportMode = ExportMode.EXACT_JPEG,
    val manual: Boolean = false,
    val savedLabel: String? = null,
    val error: String? = null,
) {
    val outputSize: Pair<Int, Int>
        get() {
            val rot = oriented?.takeIf { it.isRotated }
            return if (mode != ExportMode.LOSSLESS && rot != null) {
                rot.width.roundToInt().coerceAtLeast(1) to rot.height.roundToInt().coerceAtLeast(1)
            } else {
                rect.width to rect.height
            }
        }
}
