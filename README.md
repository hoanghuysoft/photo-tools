# Photo Tools

Android app that lifts the sharp photo out of a story-style image. A story places the photo on a 9:16 canvas and fills the rest with a blurred, zoomed copy of the same photo. Photo Tools finds that rectangle and, by default, saves an exact JPEG of only those pixels, reusing the source quantization tables and chroma subsampling. A fully lossless crop stays available when the crop already sits on the MCU grid, and as an explicit option otherwise.

The UI is Kotlin and Jetpack Compose (Material 3, dynamic color, dark mode). Detection, the aspect-ratio check, and the crop live in the Rust crate `photo-tools-core`, reached from Kotlin through a small JNI library.

## Layout

| Path | Role |
| --- | --- |
| `core/` | `detect`, ratio check, lossless / exact JPEG / PNG export |
| `jni/` | `libphoto_tools.so`, class `rs.phototools.PhotoNative` |
| `android/` | Compose app |
| `scripts/` | SDK, Gradle bootstrap, release APK |

There is no plugin loader. Later tools can call the core API directly.

## Build the release APK

Requirements: JDK 17+, Rust, `cmake`, `nasm`, and the Android SDK/NDK (compile SDK **37.2**, target SDK 37, NDK r27, build-tools 36.0.0). The scripts install the SDK and Gradle if they are missing. The Gradle wrapper jar is a binary and is **not** in git; `scripts/bootstrap-gradle.sh` downloads the Gradle **9.9.0** distribution instead. Android Gradle Plugin **9.5.3** is the newest 9.5 release that compiles API 37.2 and still runs on Gradle 9.9.0 (AGP 9.6.0 needs Gradle 9.9.3). AGP 9 brings its own Kotlin; the Compose compiler plugin is 2.2.10.

```bash
./scripts/setup-android-sdk.sh
./scripts/bootstrap-gradle.sh
rustup target add aarch64-linux-android
cargo install cargo-ndk --version 3.5.4 --locked
./scripts/build-release-apk.sh
```

The script writes a release keystore to `signing/release.keystore` (gitignored), cross-compiles the Rust library for **arm64-v8a only**, and runs `assembleRelease`.

The release build turns on R8:

- `minifyEnabled true`
- `shrinkResources true`
- `proguard-android-optimize.txt`
- keep rules for `rs.phototools.PhotoNative` (JNI) and `PhotoModel` (reflective `ViewModel` constructor)

The Rust release profile is `opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`. R8 writes `android/app/build/outputs/mapping/release/mapping.txt`. The script copies the APK and that mapping file to `/opt/cursor/artifacts` when that directory exists.

## Tests

```bash
cargo test --workspace
```

Synthetic stories (sharp detail pasted on a blurred enlargement, several standard ratios and positions, an internal-edge case, a blurry sky, and a feathered edge that must be placed from the ratio) are generated in the test process. Nothing image-like is committed. `uploads/`, `*.jpg`, `*.jpeg`, and `*.png` outside `res/` are gitignored. CI does not download fixtures.

The real samples are optional. Each test skips when its variable is unset or the file is missing:

```bash
PHOTO_TOOLS_FIXTURE=/path/to/story.jpg \
PHOTO_TOOLS_FIXTURE_LABEL_ABOVE=/path/to/label-above.jpg \
PHOTO_TOOLS_FIXTURE_LABEL_BELOW=/path/to/label-below.jpg \
  cargo test --workspace --test detect -- --nocapture
```

On the 1206×2144 story sample the inclusive rectangle is **228, 782 → 989, 1796** (±2 px, ratio **3:4**, not snapped). A sticker above the photo measures **310, 875 → 995, 1788** (3:4). A sticker below a landscape photo measures **253, 907 → 1026, 1486** (4:3). Every exported edge is also checked against the backdrop so a blend row is not left in the crop. A low confidence score (below 0.5) opens the manual editor instead of saving.

To write the cropped files:

```bash
cargo run --manifest-path core/Cargo.toml --bin crop-fixture -- "$PHOTO_TOOLS_FIXTURE" /tmp/out
```

## How detection works

No model and no OpenCV. The core decodes the JPEG to luma, downsamples when the long side is over 900 px, and looks for candidate rectangles made of long straight horizontal and vertical steps.

1. **Straight edges.** A line is kept when the step is long (the votes span a real side, not a sticker) and one side of it is blurred backdrop. A line with texture on both sides is an internal edge and is dropped. Small, nearly uniform dark or light boxes (rounded stickers) lose to the photo because the score prefers area, full-length straightness, interior sharpness against the blurred surround, and a standard-ratio fit.
2. **Full-resolution refine.** Each edge is re-measured in a small window at full resolution. The winning index is the first photo pixel on the left and top, and the last photo pixel on the right and bottom. A blend row or column — the anti-aliased seam where the photo fades into the backdrop — is inset so the saved crop does not contain backdrop pixels.
3. **Smooth side.** If the top is a high-detail horizon and a standard-ratio position above it is a smooth sky with a real color seam, that top is used and marked as placed from the ratio.
4. **Aspect ratio.** The crop is compared with 3:4, 4:3, 9:16, 16:9, 1:1, 4:5, 5:4, 2:3, and 3:2. Within about 1%, the ratio is confirmed and the edges stay where they were found. If no ratio is that close, the edges are trusted and nothing is snapped. If one side is soft, or the box is only a few percent off a standard ratio, the nearest edge is moved onto that ratio when the move is small. A ratio that would move the side a long way is refused.
5. **Confidence.** The score is reported as a confidence in 0..1. Below 0.5 the app opens the manual editor and batch save skips that photo until the handles have been moved.

Portrait and landscape rectangles use the same path; the ratio list contains both orientations.

## How the lossless crop works

MozJPEG's lossless transform (`tjTransform` with `TJXOPT_CROP`; MozJPEG is the libjpeg-turbo fork linked for the whole app) copies DCT blocks. It does not run the pixels through the IDCT and a new DCT, so the kept coefficients and quantization tables stay as they were. Extra markers are copied (`copy_none` is off), which keeps EXIF (APP1) and ICC (APP2). A progressive source is written back as a baseline JPEG, which re-packs the Huffman tables; the blocks themselves are still the originals.

The transform can only start on the MCU grid. That grid is 8×8 for 4:4:4 and grayscale, and usually **16×16 for 4:2:0** (16×8 for 4:2:2). Lossless mode rounds x and y **down** to that grid. The right and bottom edges stay on the pixels you chose, so the file can include a strip of backdrop at most one MCU minus one pixel (15 px on a 16-pixel grid) along the top and the left. The editor says so, and in lossless mode the left and top handles snap to the grid.

The default export decodes and crops to the exact rectangle:

- **Exact JPEG** re-encodes only those pixels with the source JPEG's own quantization tables and chroma subsampling (not a generic quality-100 4:4:4), and copies EXIF and ICC markers. Visually it matches the crop, and no backdrop strip is left on the edges.
- **Exact PNG** writes the cropped RGB.

Lossless is selected automatically only when the detected top-left already sits on the MCU grid, so it is both lossless and exact. Otherwise the editor starts on Exact JPEG and, if you switch to Lossless, shows how many backdrop pixels the grid would add. A mode you pick is remembered and used for later photos and for batch save. Until you pick one, each new photo still follows that default.

## Auto Optimise

The home screen is a list of tools. Story Cutout is the cropper above. Auto Optimise follows the behaviour of [iHateFiles Auto Optimise](https://ihatefiles.com/tools/auto-optimise), reimplemented here rather than copied.

That page accepts the image types its converter can decode. Its own defaults are fidelity **Visually identical** (SSIM at least **0.995**) and output **JPEG**. Two looser bars are **0.985** (very close) and **0.97** (smaller still). The output format can be JPEG, WebP, or AVIF. It does not resize, and it does not have a metadata switch: a new encode simply does not carry the old tags. A separate tool on that site strips metadata without re-encoding.

The search encodes quality **96** first. If that already scores under the bar, it stops and says the format cannot get there (fine text pushed into JPEG is the usual case). Otherwise it binary-searches qualities from 20 to 96, about six further attempts, and keeps the lowest quality that still clears the bar. SSIM is the mean of non-overlapping 8×8 windows on a grayscale copy scaled to 480 px wide, with the usual stabilisers `(0.01×255)²` and `(0.03×255)²`. A function on that site also runs the same search for JPEG, WebP, and AVIF and keeps the smallest file that cleared the bar. Auto mode here does the same three.

JPEG output uses MozJPEG (trellis quantization and optimized scans), which is smaller at the same SSIM than libjpeg-turbo's compressor. MozJPEG is a libjpeg-turbo fork and includes `tjTransform`, so the whole app, including Story Cutout's lossless crop, links that one JPEG library instead of both. WebP uses the pure-Rust `image-webp` encoder. AVIF uses rav1e through `ravif` at speed 6, with one thread per core. Speed 6 is the middle of rav1e's 1–10 range. libaom at a similar speed is slower for stills and would also pull in a large decoder, so rav1e is the better quality-per-time choice on arm64. The search can be cancelled between encodes. AVIF files are scored with Android's bitmap decoder (built in since Android 12). If every attempt is at least as large as the input, the original bytes are returned and the screen says so. EXIF orientation is applied to the pixels. Stripping the other metadata is on by default, matching a fresh encode, and can be turned off for JPEG so the source APP segments are copied back (the orientation tag is omitted when the pixels were rotated).

## App

Add one or many images with the Android photo picker. Each one is analyzed on a background thread. The library lists the detected ratio, or “adjust” when nothing was found or confidence is low. A single low-confidence photo opens straight into the editor. Open any photo to drag the eight handles. Batch **Save detected** writes every confident (or manually adjusted) crop to `Pictures/PhotoTools` through MediaStore and can share a single crop. Minimum SDK is 29, so the save uses `RELATIVE_PATH` and does not need a storage permission.

**Delete original after saving** is on by default (a switch, remembered in preferences). Each source URI is resolved to a MediaStore item (`content://media/external/images/media/<id>`) before one `MediaStore.createDeleteRequest` on API 30+. Photo Picker and document URIs are not passed through. The lookup uses `MediaStore.getMediaUri` for documents, or the picker id when it checks out, or a match on display name, size, date taken, and relative path. Read access is requested only when that lookup needs it. An original that cannot be resolved is skipped with “Couldn't delete the original of X, delete it from Gallery”. After the system confirms, the history row is marked “original deleted”. History lists saved crops with the mode and size. Removing a history row does not delete the file. Deleting the file asks first. Clear history drops the list only. History JSON and thumbnails live in the app's private files directory and are not part of the repo.
