#!/usr/bin/env bash
# 启动后端代理（Web 端 UDP 转发 / 设备台账持久化 / 探测代理）。
#
# 用法: ./scripts/run-backend.sh [--bind 0.0.0.0] [--port 8787] [--store devices.json]
set -euo pipefail

cd "$(dirname "$0")/.."

exec cargo run -p wol-backend -- "$@"
