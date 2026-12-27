#!/usr/bin/env bash
# G-02：原版 scripts/check_*.js 对应项的 Rust 等价回归入口。
# 覆盖下载、播放、授权、权限、音源、健康、i18n 与文档约束；不构建 APK、不推送。
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_PROFILE_TEST_DEBUG=0
export CARGO_PROFILE_TEST_INCREMENTAL=false
export CARGO_PROFILE_TEST_CODEGEN_UNITS=256

tests="$(cargo test --lib -- --list 2>/dev/null | grep ': test' || true)"
total="$(printf '%s\n' "$tests" | grep -c ': test' || true)"
if [ "$total" -lt 500 ]; then
  echo "FAIL: expected >= 500 Rust parity tests, got $total" >&2
  exit 1
fi

check_group() {
  local name="$1" pattern="$2"
  local hit
  hit="$(printf '%s\n' "$tests" | grep -Eic "$pattern" || true)"
  if [ "$hit" -eq 0 ]; then
    echo "FAIL: no Rust parity tests cover $name (pattern: $pattern)" >&2
    exit 1
  fi
  echo "ok: $name ($hit tests)"
}

check_group "download" 'download'
check_group "playback" 'play|preload|queue|lyric'
check_group "license" 'license|revoke|activation'
check_group "permissions" 'permission|overlay|notification'
check_group "source" 'source|config|health'
check_group "i18n" 'i18n|custom_text|locale|setting_row_language'
check_group "list" 'list|collect|songlist|leaderboard'

for f in README.md docs/BUILD.md docs/PARITY_MATRIX.md; do
  test -s "$f" || { echo "FAIL: missing $f" >&2; exit 1; }
done
for marker in 'TODO-04' 'TODO-07' 'TODO-09' 'TODO-10' 'G-02' 'A-04'; do
  grep -q "$marker" docs/PARITY_MATRIX.md || { echo "FAIL: PARITY_MATRIX missing $marker" >&2; exit 1; }
done
grep -q 'B27' docs/PARITY_MATRIX.md || { echo "FAIL: PARITY_MATRIX missing B27 baseline" >&2; exit 1; }
grep -q '7035d65c' docs/BUILD.md || { echo "FAIL: BUILD missing baseline commit" >&2; exit 1; }
echo "ok: docs consistency"

cargo test --lib -q
echo "parity checks passed ($total tests)"
