#!/usr/bin/env bash
# 打包 Linux 桌面应用（需要在 Linux + GTK 4 环境）。
#
# 用法: ./scripts/package-linux.sh
set -euo pipefail

cd "$(dirname "$0")/.."

nsh package --target linux

echo "✓ Linux 打包完成，产物在 .nsh/out/"
