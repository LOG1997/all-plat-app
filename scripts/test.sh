#!/usr/bin/env bash
# 运行全部测试（core/backend 单元测试 + nsh 头部 UI 测试）。
#
# 用法: ./scripts/test.sh
set -euo pipefail

cd "$(dirname "$0")/.."

cargo test -p wol-core -p wol-net -p wol-backend
nsh test
