#!/usr/bin/env bash
# Build a signed, R8-minified arm64 release APK.
# The keystore is generated here and is not committed.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/android-sdk}}"
export ANDROID_HOME="$SDK"
export ANDROID_SDK_ROOT="$SDK"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$SDK/ndk/27.1.12297006}"
# CMake's Android platform file looks up ANDROID_NDK, not only ANDROID_NDK_HOME.
export ANDROID_NDK="${ANDROID_NDK:-$ANDROID_NDK_HOME}"
export ANDROID_NDK_ROOT="${ANDROID_NDK_ROOT:-$ANDROID_NDK_HOME}"

if [[ -z "${JAVA_HOME:-}" ]]; then
  JAVA_HOME="$(dirname "$(dirname "$(readlink -f "$(command -v java)")")")"
  export JAVA_HOME
fi

if [[ ! -x "$ANDROID_NDK_HOME/ndk-build" && ! -d "$ANDROID_NDK_HOME" ]]; then
  "$ROOT/scripts/setup-android-sdk.sh"
fi

GRADLE="${GRADLE:-$HOME/gradle-9.9.0/bin/gradle}"
if [[ ! -x "$GRADLE" ]]; then
  "$ROOT/scripts/bootstrap-gradle.sh"
  GRADLE="$HOME/gradle-9.9.0/bin/gradle"
fi

if ! command -v cargo-ndk >/dev/null 2>&1; then
  # 3.5.4 builds on Rust 1.73+. Newer cargo-ndk releases need a much newer toolchain.
  cargo install cargo-ndk --version 3.5.4 --locked
fi
rustup target add aarch64-linux-android

command -v nasm >/dev/null 2>&1 || {
  echo "nasm is required to build libjpeg-turbo" >&2
  exit 1
}
command -v cmake >/dev/null 2>&1 || {
  echo "cmake is required to build libjpeg-turbo" >&2
  exit 1
}

UNSIGNED="${PHOTO_TOOLS_UNSIGNED:-false}"
for arg in "$@"; do
  case "$arg" in
    --unsigned) UNSIGNED="true" ;;
    *)
      echo "unknown option: $arg (expected --unsigned)" >&2
      exit 2
      ;;
  esac
done
export PHOTO_TOOLS_UNSIGNED="$UNSIGNED"

if [[ "$UNSIGNED" != "true" ]]; then
  KEY_DIR="$ROOT/signing"
  mkdir -p "$KEY_DIR"
  KEYSTORE="$KEY_DIR/release.keystore"
  if [[ ! -f "$KEYSTORE" ]]; then
    keytool -genkeypair -v \
      -keystore "$KEYSTORE" \
      -alias phototools \
      -keyalg RSA -keysize 2048 -validity 10000 \
      -storepass phototools -keypass phototools \
      -dname "CN=Photo Tools, OU=Build, O=Photo Tools, C=US"
  fi

  export PHOTO_TOOLS_KEYSTORE="$KEYSTORE"
  export PHOTO_TOOLS_STORE_PASS="${PHOTO_TOOLS_STORE_PASS:-phototools}"
  export PHOTO_TOOLS_KEY_ALIAS="${PHOTO_TOOLS_KEY_ALIAS:-phototools}"
  export PHOTO_TOOLS_KEY_PASS="${PHOTO_TOOLS_KEY_PASS:-phototools}"
else
  echo "Building UNSIGNED release APK"
fi

echo "Building libphoto_tools.so (arm64, release, size profile)"
cd "$ROOT"
cargo ndk -t arm64-v8a -o "$ROOT/android/app/src/main/jniLibs" build --release -p photo-tools-jni

printf 'sdk.dir=%s\n' "$SDK" > "$ROOT/android/local.properties"

cd "$ROOT/android"
gradle_log="$(mktemp)"
trap 'rm -f "$gradle_log"' EXIT
for attempt in 1 2; do
  gradle_args=(--no-daemon --stacktrace)
  if (( attempt > 1 )); then
    gradle_args+=(--refresh-dependencies)
  fi
  if "$GRADLE" "${gradle_args[@]}" assembleRelease 2>&1 | tee "$gradle_log"; then
    break
  fi
  if (( attempt == 2 )) || ! grep -qE "was not found in any of the following sources|Could not resolve|Could not GET|Could not HEAD|Read timed out|Connection reset" "$gradle_log"; then
    exit 1
  fi
  echo "Gradle dependency resolution failed (attempt $attempt/2); retrying in 15s with --refresh-dependencies..." >&2
  sleep 15
done

APK="$(find "$ROOT/android/app/build/outputs/apk/release" -name '*.apk' | head -n 1)"
if [[ -z "$APK" ]]; then
  echo "release APK was not produced" >&2
  exit 1
fi

MAPPING="$ROOT/android/app/build/outputs/mapping/release/mapping.txt"
if [[ ! -f "$MAPPING" ]]; then
  echo "R8 mapping.txt was not produced; minify did not run" >&2
  exit 1
fi

echo "APK: $APK"
ls -lh "$APK"
echo "mapping.txt lines: $(wc -l < "$MAPPING")"
unzip -l "$APK" | awk '/libphoto_tools|classes.dex|AndroidManifest/{print}'
if mkdir -p /opt/cursor/artifacts 2>/dev/null; then
  if [[ "$UNSIGNED" == "true" ]]; then
    cp -f "$APK" /opt/cursor/artifacts/PhotoTools-release-unsigned.apk
  else
    cp -f "$APK" /opt/cursor/artifacts/PhotoTools-release.apk
  fi
  cp -f "$MAPPING" /opt/cursor/artifacts/mapping.txt
fi
