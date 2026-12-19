#!/usr/bin/env bash
# 打包 Web 静态站点（前端 + 需后端代理转发 UDP）。
#
# 用法: ./scripts/package-web.sh
#
# 注意: 浏览器不允许原始 UDP 广播，Web 构建的 UDP 唤醒必须通过后端代理
# （见 docs/webs-跟 backend），打包后需部署 backend 并在应用设置中填写其地址。
set -euo pipefail

cd "$(dirname "$0")/.."

nsh package --target web

echo "✓ Web 打包完成，产物在 .nsh/out/my-app"
echo "  部署时需配合后端代理: cargo run -p wol-backend"
