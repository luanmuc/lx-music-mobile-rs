#!/usr/bin/env bash
set -euo pipefail

# 校验 Android 原生库没有遗留未解析的 libc++ 符号。
# 背景：Skia 预编译静态库若由比当前 NDK 更新的 Clang/libc++ 构建，会引用
# std::__ndk1::__hash_memory 等新符号；BIND_NOW 的原生库在 Android dlopen 阶段
# 就会因无法定位符号而直接闪退。构建期必须把它拦下来。
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SO="${1:-$ROOT/android/app/src/main/jniLibs/arm64-v8a/liblx_music_mobile_rs.so}"
if [ ! -f "$SO" ]; then
  echo "error: native library not found: $SO" >&2
  exit 1
fi

NDK="${ANDROID_NDK_HOME:-${ANDROID_HOME:-/home/user/android-sdk}/ndk/30.0.16248370}"
READELF="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf"
if [ ! -x "$READELF" ]; then
  READELF="$(command -v llvm-readelf || true)"
fi
if [ -z "$READELF" ]; then
  echo "warning: llvm-readelf unavailable; skipping native symbol audit" >&2
  exit 0
fi

UNRESOLVED="$("$READELF" --dyn-syms -W "$SO" | awk '$7 == "UND" && $8 ~ /^_ZNSt6__ndk1/ {print $8}' | sort -u)"
if [ -n "$UNRESOLVED" ]; then
  echo "error: unresolved libc++ symbols in $SO:" >&2
  echo "$UNRESOLVED" >&2
  echo "hint: 升级到 NDK r30（30.0.16248370）或与 Skia 预编译库匹配的 NDK，然后重新构建。" >&2
  exit 1
fi
echo "android native symbol audit OK: $(basename "$SO") has no unresolved libc++ symbols"
