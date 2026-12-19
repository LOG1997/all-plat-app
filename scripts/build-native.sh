#!/usr/bin/env bash
# 构建 native（当前平台）桌面应用。
#
# 用法: ./scripts/build-native.sh [--release]
set -euo pipefail

cd "$(dirname "$0")/.."

RELEASE="${1:-}"
if [[ "$RELEASE" == "--release" ]]; then
    cargo build --release
else
    cargo build
fi

echo "✓ native 构建完成"
echo "  运行: cargo run"
