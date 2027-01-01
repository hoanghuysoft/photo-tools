#!/usr/bin/env bash
# Install the Android command-line tools, platform 37.2, build-tools 36, and NDK r27
# under ${ANDROID_SDK_ROOT:-$HOME/android-sdk}. Safe to run more than once.
# Do not install platforms;android-35. The app compiles against android-37.2.
set -euo pipefail

SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/android-sdk}}"
mkdir -p "$SDK"

if [[ ! -x "$SDK/cmdline-tools/latest/bin/sdkmanager" ]]; then
  tmp="$(mktemp -d)"
  curl -fsSL -o "$tmp/cmdtools.zip" \
    https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip
  mkdir -p "$SDK/cmdline-tools"
  unzip -q "$tmp/cmdtools.zip" -d "$SDK/cmdline-tools"
  mv "$SDK/cmdline-tools/cmdline-tools" "$SDK/cmdline-tools/latest"
  rm -rf "$tmp"
fi

yes | "$SDK/cmdline-tools/latest/bin/sdkmanager" --sdk_root="$SDK" --licenses >/dev/null || true
"$SDK/cmdline-tools/latest/bin/sdkmanager" --sdk_root="$SDK" \
  "platform-tools" \
  "platforms;android-37.2" \
  "build-tools;36.0.0" \
  "ndk;27.1.12297006"

echo "Android SDK is ready at $SDK"
echo "export ANDROID_HOME=$SDK"
echo "export ANDROID_NDK_HOME=$SDK/ndk/27.1.12297006"
