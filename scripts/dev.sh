#!/usr/bin/env bash
# 本地开发：在当前平台原生后端运行（带热重载）。
#
# 用法: ./scripts/dev.sh [--target ios|android|web|linux|windows|macos]
set -euo pipefail

cd "$(dirname "$0")/.."

TARGET="${1:-}"
if [[ -n "$TARGET" ]]; then
    exec nsh run "$TARGET"
else
    exec nsh run
fi
