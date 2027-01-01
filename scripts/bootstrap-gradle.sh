#!/usr/bin/env bash
# Download the Gradle distribution used to build the APK.
# The Gradle wrapper jar is a binary, so it is not committed. This script
# fetches the official distribution instead. Re-run `gradle wrapper` yourself
# if you want a local gradlew; leave gradle-wrapper.jar out of git.
set -euo pipefail

VERSION="${GRADLE_VERSION:-9.9.0}"
DEST="${GRADLE_HOME_DIR:-$HOME/gradle-$VERSION}"

if [[ ! -x "$DEST/bin/gradle" ]]; then
  tmp="$(mktemp -d)"
  curl -fsSL -o "$tmp/gradle.zip" \
    "https://services.gradle.org/distributions/gradle-${VERSION}-bin.zip"
  unzip -q "$tmp/gradle.zip" -d "$(dirname "$DEST")"
  rm -rf "$tmp"
fi

echo "Gradle is ready at $DEST/bin/gradle"
"$DEST/bin/gradle" --version
