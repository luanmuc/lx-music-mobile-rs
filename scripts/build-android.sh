#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export ANDROID_HOME="${ANDROID_HOME:-/home/user/android-sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/26.1.10909125}"
export ANDROID_PLATFORM="${ANDROID_PLATFORM:-35}"
export ANDROID_BUILD_TOOLS_VERSION="${ANDROID_BUILD_TOOLS_VERSION:-35.0.0}"
export ANDROID_JAR="${ANDROID_JAR:-$ANDROID_HOME/platforms/android-35/android.jar}"
export JAVA_HOME="${JAVA_HOME:-/home/user/jdk17}"
export LIBCLANG_PATH="${LIBCLANG_PATH:-$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/lib}"
export PATH="$HOME/.cargo/bin:$JAVA_HOME/bin:$PATH"

BUILD_TYPE="${1:-release}"
if [ "$#" -gt 0 ]; then shift; fi
case "$BUILD_TYPE" in
  debug) TASK="assembleDebug" ;;
  release) TASK="assembleRelease" ;;
  *) echo "usage: $0 [release|debug]（默认 release 正式包，debug 仅本地开发调试）" >&2; exit 2 ;;
esac

cd "$ROOT"
cargo ndk -t arm64-v8a -o android/app/src/main/jniLibs build --release --lib
cd android
./gradlew --console=plain "$TASK" "$@"