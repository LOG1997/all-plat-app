# my-app — WOL 设备唤醒管理

基于 **Rust + nsh** 的跨平台 Wake-on-LAN 设备唤醒管理应用，适配
**Web、Linux、Windows、Android**。

- 唤醒：严格校验 MAC/IP，构造标准魔术包，向指定广播 IP 发送 UDP 唤醒包；
  支持单设备唤醒。
- 设备管理：本地持久化台账（名称、MAC、目标广播 IP、备注、探测配置），
  支持增删改查；定时/手动探测在线状态（在线 / 离线 / 超时）。
- 扩展接口：预留通用调用接口，用于后续请求目标主机上的自建服务。
- UI：简单可视化设备列表 + 操作按钮。**Web 端必须经后端代理完成 UDP 发送**
  （浏览器不允许原始 UDP 广播，此限制严格遵守）。

## 架构一览

```
my-app/
├── crates/wol-core   # 无平台耦合核心（魔术包、MAC/IP 校验、设备模型、探测、扩展接口 trait）
├── crates/wol-net    # 网络适配层（原生 UDP / Web 代理请求构造）
├── crates/backend    # HTTP 后端代理（转发 UDP 唤醒、设备台账、探测、预留 /call）
├── src/              # nsh UI（设备列表、表单、设置）+ 平台适配层
├── scripts/          # 各平台编译/打包/运行脚本
└── docs/             # 架构 / WOL 原理 / 扩展接口 / 配置与错误文案
```

详见 [`docs/architecture.md`](docs/architecture.md)。

## 快速开始

```bash
# 开发运行（当前平台原生后端，热重载）
nsh run

# 或直接 cargo 运行桌面后端（Linux 需 GTK 4）
cargo run

# 运行全部测试
./scripts/test.sh
```

启动后端代理（Web 端 UDP 转发所必需）：

```bash
./scripts/run-backend.sh --port 8787
```

## 打包各平台

```bash
./scripts/package-web.sh       # Web 静态站点（需配合后端代理）
./scripts/package-linux.sh     # Linux（GTK 4）
./scripts/package-windows.sh   # Windows（Win32）
./scripts/package-android.sh   # Android（SDK/NDK）
```

## 文档

- [架构设计与模块职责](docs/architecture.md)
- [WOL 原理、设备配置要求、跨公网局限](docs/wol.md)
- [扩展接口使用方式](docs/extension-api.md)
- [配置示例与错误提示文案](docs/config.md)

## nsh 说明

应用以 Rust 编写(`nsh.json` `"root": "App"`)。`src/lib.rs` 通过
`#[native_module("my-app/native")]` 导出 `App` 组件与 `Wol` 模块（扩展接口），
`nsh run` / `nsh package` 在各平台挂载同一 root。
