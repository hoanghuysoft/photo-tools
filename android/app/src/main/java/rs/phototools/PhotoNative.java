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
}
