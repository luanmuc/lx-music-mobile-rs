#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
export ANDROID_HOME="${ANDROID_HOME:-/home/user/android-sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/30.0.16248370}"
export ANDROID_NDK="${ANDROID_NDK:-$ANDROID_NDK_HOME}"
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

# 直接驱动 cargo，显式提供 NDK r30 目标参数；避免 cargo-ndk 覆盖 bindgen 的 target 参数
# 导致 NDK r30 头文件报 "Unversioned target triples are not supported!"。
TARGET="aarch64-linux-android"
API_LEVEL="21"
TOOLCHAIN="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64"
SYSROOT="$TOOLCHAIN/sysroot"
CLANG_RESOURCE_DIR="$(find "$TOOLCHAIN/lib/clang" -maxdepth 1 -mindepth 1 -type d | sort -V | tail -n 1)"
export CC_aarch64_linux_android="$TOOLCHAIN/bin/${TARGET}${API_LEVEL}-clang"
export CXX_aarch64_linux_android="$TOOLCHAIN/bin/${TARGET}${API_LEVEL}-clang++"
export AR_aarch64_linux_android="$TOOLCHAIN/bin/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TOOLCHAIN/bin/${TARGET}${API_LEVEL}-clang"
export BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android="--target=${TARGET}${API_LEVEL} --sysroot=${SYSROOT} -I${SYSROOT}/usr/include/${TARGET} -isystem ${CLANG_RESOURCE_DIR}/include"

cd "$ROOT"
cargo build --release --lib --target "$TARGET"
mkdir -p android/app/src/main/jniLibs/arm64-v8a
cp "target/$TARGET/release/liblx_music_mobile_rs.so" android/app/src/main/jniLibs/arm64-v8a/liblx_music_mobile_rs.so
"$ROOT/scripts/check-android-symbols.sh" "$ROOT/android/app/src/main/jniLibs/arm64-v8a/liblx_music_mobile_rs.so"
cd android
./gradlew --console=plain "$TASK" "$@"
