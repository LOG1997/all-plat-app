#!/usr/bin/env bash
# 打包 Windows 桌面应用（需在 Windows，或交叉工具链 + Win32 后端）。
#
# 用法: ./scripts/package-windows.sh
#
# 注意（Windows 平台坑点）:
#   - 发送 directed broadcast（如 192.168.1.255）通常无需管理员权限，
#     但 Windows 防火墙可能拦截首次 UDP 出站，需放行 UDP 9（见 docs/wol.md）。
#   - 建议对目标设备使用 subnet directed broadcast 而非 255.255.255.255，
#     部分 Windows 网络栈/路由器会丢弃 limited broadcast。
set -euo pipefail

cd "$(dirname "$0")/.."

nsh package --target windows

echo "✓ Windows 打包完成，产物在 .nsh/out/"
