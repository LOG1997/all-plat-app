# 架构设计与模块职责

本应用是一个基于 **Rust + nsh** 的跨平台 WOL 设备唤醒管理工具，目标平台为
**Web、Linux、Windows、Android**。

## 设计原则

1. **核心逻辑零平台耦合**：魔术包构造、MAC/IP 校验、设备台账数据模型、探测
   抽象、扩展接口，全部放在 `wol-core`，不含任何 socket、文件、UI 依赖。
2. **平台代码隔离在适配层**：UDP 发送、HTTP 代理、探测传输、持久化后端，各自
   放在对应 crate/模块，通过 trait 与核心对接。
3. **Web 遵守浏览器限制**：浏览器不允许原始 UDP 广播（硬性平台约束），因此
   Web 构建**必须**通过后端代理完成 UDP 发送。

## Cargo Workspace 结构

```
my-app/
├── Cargo.toml               # 根 crate = ui + 入口（nsh 约定），并声明 workspace
├── nsh.json                 # nsh 应用元数据（root 组件、app id）
├── App.test.tsx             # TSX 头部测试
├── src/                     # ui crate（nsh UI）
│   ├── lib.rs               # 入口：native_module 注册 App 组件 + Wol 模块
│   ├── ui.rs                # 设备列表 UI + 表单 + 设置
│   ├── wol.rs               # 响应式应用状态（Signal<Vec<Device>>）+ CRUD 操作
│   ├── adapter.rs           # 平台适配：nsh storage 持久化 + fetch 代理 + 平台判断
│   ├── module.rs            # #[module] 导出给 TSX 的扩展接口（Wol.*）
│   └── blocking.rs          # 后台线程执行阻塞 I/O 的 Future 封装
├── crates/
│   ├── wol-core/            # 【核心库】纯逻辑，无平台耦合
│   │   ├── mac.rs           #   MAC 校验 + 魔术包构造
│   │   ├── ip.rs            #   IPv4 校验 + 子网/广播地址推导
│   │   ├── device.rs        #   设备数据模型 + 校验
│   │   ├── probe.rs         #   探测抽象（ping/TCP/HTTP）+ 结果分类
│   │   ├── ext.rs           #   扩展接口（通用调用：CallRequest/CallResponse/Extension）
│   │   └── store.rs         #   存储 trait + 轻量 JSON 编解码（无 serde）
│   ├── wol-net/             # 【网络适配层】把核心逻辑变成真实网络 I/O
│   │   ├── native.rs        #   std::net::UdpSocket + SO_BROADCAST（原生 UDP）
│   │   └── proxy.rs         #   构建发往后端的 JSON 请求（Web/代理路径）
│   └── backend/             # 【HTTP 后端代理】独立二进制
│       ├── lib.rs           #   Config + run() + TcpProbeTransport
│       ├── http.rs          #   极简 HTTP/1.1 服务器（无 tokio/hyper）
│       └── store.rs         #   文件持久化的 Store 实现
├── scripts/                 # 各平台编译/打包/运行脚本
└── docs/                    # 文档
```

## 模块职责

| 模块 | 职责 | 平台耦合 |
|------|------|----------|
| `wol-core::mac` | MAC 解析/校验、魔法包（6×FF + 16×MAC）构造、非法目标识别 | 无 |
| `wol-core::ip` | IPv4 解析、CIDR 前缀、子网掩码、广播地址推导 | 无 |
| `wol-core::device` | `Device` 数据模型、`DeviceStatus` 状态、校验规则 | 无 |
| `wol-core::probe` | `ProbeTransport` trait、探测结果分类（在线/离线/超时） | 无（trait 抽象） |
| `wol-core::ext` | `Extension` trait、`CallRequest`/`CallResponse`、请求校验 | 无（trait 抽象） |
| `wol-core::store` | `Store` trait + 轻量 JSON 序列化 | 无（trait 抽象） |
| `wol-net::native` | 原生 UDP 广播发送（`SO_BROADCAST`） | Linux/Windows/Android/macOS |
| `wol-net::proxy` | 构建后端 `/wake` 请求 JSON | 无（纯构造） |
| `wol-net`（根） | `wake()` 统一入口 + `ProxyClient` trait | 按 target 条件编译 |
| `backend` | HTTP 服务：`/wake` `/devices` `/probe` `/call`，文件持久化 | 原生 OS（浏览器之外的宿主） |
| `src::adapter` | 把 core/net 绑定到 nsh 服务（storage、fetch、平台名） | nsh 引擎 |
| `src::wol` | 响应式状态 + CRUD 操作 | nsh 引擎（Signal） |
| `src::ui` | 设备卡片 + 操作弹窗 + 表单 + 设置 UI；启动时自动探测 | nsh 引擎 |
| `src::module` | 导出给 TSX 的 `Wol.*` 扩展接口 | nsh 引擎 |

## 数据流

### 唤醒（原生平台）

```
UI (ui.rs) → wol.rs::wake → adapter::wake_device
  → wol_net::wake(mac, ip, None)        # 无代理
  → wol_core::mac::MagicPacket          # 构造 102 字节
  → wol_core::ip 推导广播地址
  → wol_net::native::send               # UdpSocket + SO_BROADCAST + send_to
```

### 唤醒（Web）

```
UI → wol.rs::wake → adapter::wake_device
  → is_web() 为真
  → wol_net::proxy::wake_request_json   # 构造 {mac, broadcast, port}
  → nsh fetch POST {backend}/wake       # 浏览器只能走 HTTP
  → backend http.rs::handle_wake        # 后端校验并重新构造
  → wol_net::native::send               # 后端做真正的 UDP 发送
```

### 设备台账

- 原生/桌面：`NshStore`（`src/adapter.rs`）写入 nsh key-value 存储
  （`wol.ledger.v1` 键，JSON 数组）。
- Web 后端：`FileStore`（`backend/store.rs`）写入 `devices.json`，原子写
  （临时文件 + rename）。

### 扩展接口

`Wol.call(...)`（TSX）→ `module.rs` 构造 `CallRequest` → 预留，等待目标主机上
的自建服务（见 `docs/extension-api.md`）。核心的 `Extension` trait 已在
`wol-core::ext` 定义好，后续只补 transport 实现即可。

## 关键设计决策

1. **手写轻量 JSON，不引 serde**：`wol-core` 只序列化固定 schema，手写编解码
   避免重依赖，符合"尽量使用轻量 crate"要求。
2. **backend 不用 tokio/hyper**：单 LAN 管理工具，每连接一线程的极简 HTTP
   服务器足够，且避免重型依赖。
3. **`DeviceId` 用 urandom 而非 uuid crate**：16 字节随机 hex 足够本地台账的
   唯一性，省一个依赖。
4. **探测默认走 TCP**：ICMP（ping）需要 raw socket（Linux 需 `CAP_NET_RAW`、
   Windows 需管理员），TCP 端口探测无特权要求且更可靠（见 `docs/wol.md`）。
