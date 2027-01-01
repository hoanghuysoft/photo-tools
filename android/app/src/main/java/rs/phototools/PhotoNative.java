package rs.phototools;

/**
 * JNI boundary for the Rust core. Method names are part of the exported symbols
 * and are kept by proguard-rules.pro.
 */
public final class PhotoNative {
    public static final int MODE_LOSSLESS = 0;
    public static final int MODE_EXACT_JPEG = 1;
    public static final int MODE_PNG = 2;

    static {
        System.loadLibrary("photo_tools");
    }

    private PhotoNative() {}

    /** JSON description of the JPEG geometry and, when found, the sharp rectangle. */
    public static native String analyze(byte[] jpeg);

    /** Cropped file bytes. Mode is one of the MODE_* constants. */
    public static native byte[] export(byte[] jpeg, int x, int y, int width, int height, int mode);

    /** Straightened crop bytes for a rotated rectangle. Mode is one of the MODE_* constants. */
    public static native byte[] exportOriented(
        byte[] jpeg,
        double cx,
        double cy,
        double width,
        double height,
        double angleDeg,
        int mode
    );

    /**
     * Optimise one image. {@code options} is
     * {@code format,fidelity,quality,strip} with format auto|jpeg|webp|avif,
     * fidelity identical|close|smaller, quality auto or 1–100, and strip 1 or 0.
     * {@code progress} is called before each encode and can cancel by returning false.
     * The return value is a 4-byte big-endian JSON length, the JSON report, then the file bytes.
     */
    public static native byte[] optimise(byte[] image, String options, OptimiseProgress progress);

    /** Return false to stop the search. */
    public interface OptimiseProgress {
        boolean onProgress(String message);
    }

    /**
     * Decode whatever {@link android.graphics.BitmapFactory} understands, including
     * AVIF on Android 12+, into width/height plus packed RGB. Used while scoring AVIF.
     */
    public static byte[] decodeForOptimise(byte[] data) {
        android.graphics.Bitmap bitmap = android.graphics.BitmapFactory.decodeByteArray(data, 0, data.length);
        if (bitmap == null) {
            return null;
        }
        if (bitmap.getConfig() != android.graphics.Bitmap.Config.ARGB_8888) {
            android.graphics.Bitmap argb = bitmap.copy(android.graphics.Bitmap.Config.ARGB_8888, false);
            if (bitmap != argb) {
                bitmap.recycle();
            }
            bitmap = argb;
        }
        if (bitmap == null) {
            return null;
        }
        int width = bitmap.getWidth();
        int height = bitmap.getHeight();
        int[] pixels = new int[width * height];
        bitmap.getPixels(pixels, 0, width, 0, 0, width, height);
        bitmap.recycle();
        byte[] out = new byte[8 + pixels.length * 3];
        out[0] = (byte) (width >>> 24);
        out[1] = (byte) (width >>> 16);
        out[2] = (byte) (width >>> 8);
        out[3] = (byte) width;
        out[4] = (byte) (height >>> 24);
        out[5] = (byte) (height >>> 16);
        out[6] = (byte) (height >>> 8);
        out[7] = (byte) height;
        for (int i = 0; i < pixels.length; i++) {
            int pixel = pixels[i];
            int at = 8 + i * 3;
            out[at] = (byte) ((pixel >> 16) & 255);
            out[at + 1] = (byte) ((pixel >> 8) & 255);
            out[at + 2] = (byte) (pixel & 255);
        }
        return out;
    }
}
