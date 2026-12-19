# WOL 原理、设备配置要求与跨公网唤醒局限

## Wake-on-LAN 原理

Wake-on-LAN 依赖网卡在**关机（或睡眠）但仍有供电**的状态下监听一个特殊的
二层帧/广播包。标准"魔术包（Magic Packet）"是一个 UDP 数据报，payload 固定为
102 字节：

```
6 × 0xFF  （同步头）
16 × 目标 MAC 地址  （6 字节 × 16 次）
```

因为目标机器已关机，没有 IP、没有 ARP 条目，魔术包必须发到**广播地址**
（directed broadcast，如 `192.168.1.255`）或 **limited broadcast**
（`255.255.255.255`），让网卡能在链路层收到并比对 payload 中的 MAC。

本应用构造的魔术包见 `crates/wol-core/src/mac.rs` 的 `MagicPacket`：

```text
payload[0..6]   = FF FF FF FF FF FF
payload[6..12]  = 目标 MAC（第 1 次）
payload[12..18] = 目标 MAC（第 2 次）
... 共重复 16 次
```

默认端口为 **UDP 9**（`wol-core::WOL_PORT`），这是大多数 WOL 实现约定俗成的
端口。

## 设备（目标主机）配置要求

唤醒能否成功，90% 取决于目标机的 BIOS/UEFI 与操作系统/网卡配置，而非发送端：

1. **BIOS/UEFI**：开启 `Wake on LAN` / `Power On By PCI-E` / `Resume by LAN`
   等选项（各家命名不同）。
2. **网卡驱动**（操作系统内）：
   - Windows：设备管理器 → 网卡属性 → 电源管理 → 勾选"允许此设备唤醒计算机"；
     高级选项卡 → 开启 "Wake on Magic Packet"。
   - Linux：`ethtool -s eth0 wol g`（`g` = 魔术包唤醒）；并用 `ethtool eth0`
     检查 `Wake-on: g` 是否生效。部分驱动需 `wol pumbg`。
3. **快速启动**：Windows 的"快速启动"会让关机变成休眠，可能影响 WOL；必要时
   关闭。
4. **同一子网**（跨公网唤醒见下文局限）：发送端与目标通常需在同一个二层广播域。

## 发送端平台坑点（已在本项目注释/文档标注）

### Linux
- 发送 directed broadcast（`192.168.1.255`）需要 socket 设置 `SO_BROADCAST`，
  **无需 root**，普通用户即可（`wol-net::native` 已设置）。
- **ICMP ping 探测**需要 raw socket（`SOCK_RAW`/`IPPROTO_ICMP`），需
  `CAP_NET_RAW`（通常 root）。因此本项目探测**默认走 TCP 端口**，避免特权要求；
  若选择 ping 探测，核心层会返回"该平台不支持该探测方式"或由适配层降级。

### Windows
- 普通进程可发送广播（`SO_BROADCAST`），但 **Windows 防火墙**可能拦截首次
  UDP 出站，需放行 UDP 9（打包脚本注释已说明）。
- 建议使用 subnet directed broadcast（`192.168.1.255`）而非 limited broadcast
  （`255.255.255.255`），部分 Windows 网络栈/路由器会丢弃后者。
- ICMP ping 探测需管理员权限（或用系统 ICMP API），本项目同样默认 TCP 探测。

### Android
- 需在清单声明 `android.permission.INTERNET`（局域网 UDP 广播依赖网络权限）。
- 如涉及多播发现，还需 `ACCESS_NETWORK_STATE`/`CHANGE_WIFI_MULTICAST_STATE`。
- 打包流程见 `scripts/package-android.sh`。

### Web（浏览器）
- **浏览器不允许原始 UDP 广播**——这是一个无法绕过的硬性平台限制，本项目
  严格遵守：Web 构建的唤醒请求 POST 给后端代理（`backend` crate），由后端在
  真实 OS 上完成 UDP 发送。

## 跨公网唤醒的局限

WOL 的广播包无法跨三层路由（广播不转发到互联网）。若要从公网唤醒家中设备，
常见方案及其局限：

| 方案 | 原理 | 局限 |
|------|------|------|
| **VPN**（推荐） | 拨入家中 VPN，获得内网 IP，再从内网发送广播 | 需 VPN 服务；目标机需在 VPN 内网可达 |
| **路由器内置 WOL** | 很多家用路由器/软路由自带 WOL 页面 | 需公网访问路由器管理界面（有安全风险）；依赖路由器固件 |
| **子网定向广播转发** | 路由器开启 `ip directed-broadcast` 转发 | 多数家用路由器不开放；且存在放大攻击风险，一般应关闭 |
| **一台常开的"跳板机"+ 本后端** | 内网常开一台设备运行 `wol-backend`，公网经端口转发/隧道访问它 → 它发 UDP | 需一台常开设备；后端无鉴权（见安全注记） |

> **安全注记**：`wol-backend` 可唤醒其所在 LAN 的任意主机、并持有设备台账，
> 且**无鉴权**。只应在受信内网部署；若要公网暴露，务必置于反向代理 + 认证之后。

## 验证方法

- 本机测试魔术包构造正确性：`cargo test -p wol-core`（含 102 字节、16 次 MAC
  重复、端口 9 的断言）。
- 后端实际发送：`scripts/run-backend.sh` 后
  `curl -X POST localhost:8787/wake -d '{"mac":"aa:bb:cc:dd:ee:ff","broadcast":"192.168.1.255"}'`。
