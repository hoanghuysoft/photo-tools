package rs.phototools

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MediaUriResolveTest {
    @Test
    fun mediaStoreItemUriKeepsTheId() {
        val parsed = parseSourceUri("content://media/external/images/media/1000072432")
        assertEquals(ParsedSource.MediaStoreItem(1000072432), parsed)
        assertEquals(
            ParsedSource.MediaStoreItem(42),
            parseSourceUri("content://media/external_primary/images/media/42"),
        )
    }

    @Test
    fun pickerUriIsNotAMediaStoreItem() {
        val picker = "content://media/picker/0/com.android.providers.media.photopicker/media/1000072432"
        assertEquals(ParsedSource.PickerId(1000072432), parseSourceUri(picker))
        assertTrue(parseSourceUri(picker) !is ParsedSource.MediaStoreItem)
        assertEquals(
            ParsedSource.PickerId(55),
            parseSourceUri("content://media/picker_get_content/com.android.providers.media.photopicker/media/55"),
        )
    }

    @Test
    fun documentUriUsesTheImageId() {
        assertEquals(
            ParsedSource.DocumentId(1000072432),
            parseSourceUri("content://com.android.providers.media.documents/document/image%3A1000072432"),
        )
        assertEquals(
            ParsedSource.DocumentId(7),
            parseSourceUri("content://com.android.providers.media.documents/document/image:7"),
        )
    }

    @Test
    fun safPathAndOpaquePickerStayUnresolved() {
        assertEquals(
            ParsedSource.Unknown,
            parseSourceUri("content://com.android.externalstorage.documents/document/primary%3APictures%2Fcat.jpg"),
        )
        assertEquals(
            ParsedSource.Unknown,
            parseSourceUri("content://media/picker/0/com.android.providers.media.photopicker/media/not-an-id"),
        )
    }

    @Test
    fun deleteTargetIsAlwaysTheImageItemUri() {
        assertEquals("content://media/external/images/media/1000072432", mediaStoreImageUri(1000072432))
    }

    @Test
    fun matchRequiresAUniqueNameAndSize() {
        val probe = MediaProbe(displayName = "IMG_100.jpg", size = 2048, dateTaken = 10, relativePath = "DCIM/")
        val rows = listOf(
            MediaRow(1, "IMG_100.jpg", 2048, 10, "DCIM/"),
            MediaRow(2, "IMG_100.jpg", 999, 10, "DCIM/"),
            MediaRow(3, "other.jpg", 2048, 10, "DCIM/"),
        )
        assertEquals(1L, matchMediaRow(probe, rows)?.id)
    }

    @Test
    fun ambiguousOrConflictingRowsAreSkipped() {
        val same = listOf(
            MediaRow(1, "IMG_100.jpg", 2048, 10, "DCIM/"),
            MediaRow(2, "IMG_100.jpg", 2048, 10, "DCIM/"),
        )
        assertNull(matchMediaRow(MediaProbe("IMG_100.jpg", 2048), same))
        val dated = listOf(MediaRow(1, "IMG_100.jpg", 2048, 99, "DCIM/"))
        assertNull(matchMediaRow(MediaProbe("IMG_100.jpg", 2048, dateTaken = 10, relativePath = "DCIM/"), dated))
        val elsewhere = listOf(MediaRow(1, "IMG_100.jpg", 2048, 10, "Download/"))
        assertNull(matchMediaRow(MediaProbe("IMG_100.jpg", 2048, relativePath = "DCIM/"), elsewhere))
    }

    @Test
    fun defaultExportStaysExactJpegUntilTheUserPicksOne() {
        val offGrid = analysis(mcu = 16, x = 5, y = 5)
        val onGrid = analysis(mcu = 16, x = 16, y = 32)
        assertEquals(ExportMode.EXACT_JPEG, modeForNewPhoto(null, offGrid, offGrid.rect!!))
        assertEquals(ExportMode.LOSSLESS, modeForNewPhoto(null, onGrid, onGrid.rect!!))
        assertEquals(ExportMode.EXACT_JPEG, initialMode(offGrid.rect!!, offGrid))
        assertEquals(
            ExportMode.PNG,
            modeForNewPhoto(ExportMode.PNG, onGrid, onGrid.rect!!),
        )
        assertEquals(
            ExportMode.EXACT_JPEG,
            modeForNewPhoto(null, offGrid.copy(lowConfidence = true, confidence = 0.2), offGrid.rect!!),
        )
    }

    private fun analysis(mcu: Int, x: Int, y: Int) = Analysis(
        ok = true,
        imageWidth = 1200,
        imageHeight = 2100,
        mcuWidth = mcu,
        mcuHeight = mcu,
        x = x,
        y = y,
        width = 700,
        height = 900,
        confidence = 0.8,
        lowConfidence = false,
    )
}
