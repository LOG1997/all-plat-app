#!/usr/bin/env bash
# 打包 Android 应用（需 Android SDK/NDK 与目标 toolchain）。
#
# 用法: ./scripts/package-android.sh
#
# 注意（Android 平台坑点）:
#   - 需在清单中声明 android.permission.INTERNET（局域网 UDP 广播依赖网络权限）。
#   - 若需跨应用发现/广播，还需 ACCESS_NETWORK_STATE/CHANGE_WIFI_MULTICAST_STATE。
#   - 目标设备需在 BIOS/UEFI 与网卡开启 Wake-on-LAN（见 docs/wol.md 设备配置）。
set -euo pipefail

cd "$(dirname "$0")/.."

nsh component android 2>/dev/null || true
nsh package --target android

echo "✓ Android 打包完成，产物在 .nsh/out/"
