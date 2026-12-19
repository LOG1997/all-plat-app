# 扩展接口使用方式

WOL 只能"唤醒"一台机器，但不能对它"做任何事"。扩展接口是为后续功能预留的
**通用调用入口**：用于请求目标主机上运行的**自建服务**（如电源状态代理、
"挂起"指令、传感器数据、执行自定义命令）。

## 设计：通用、与传输解耦

核心类型在 `crates/wol-core/src/ext.rs`：

```rust
pub struct CallRequest {
    pub method: String,      // 点分命名空间，如 "power.suspend"、"sensors.read"
    pub params: String,      // JSON 编码的参数对象（"null" 表示无参）
    pub request_id: String,  // 调用方生成的关联/幂等 token，原样回传
}

pub struct CallResponse {
    pub request_id: String,
    pub ok: bool,
    pub message: String,     // 成功时为 JSON 结果；失败时为错误信息
}

pub trait Extension: Send + Sync {
    fn call(&self, host: &str, port: u16, request: &CallRequest)
        -> Result<CallResponse, CallError>;
}
```

关键点：**核心只携带请求，不规定传输**。`Extension` trait 的 transport 由各
平台适配层提供——桌面/移动端可直连目标主机上的代理，Web 端经后端转发（与 WOL
同样的代理路径，因为浏览器同样不能随意连接任意主机的任意端口）。

## 当前状态

`method`、`params` 的语义由**目标主机上的自建服务**决定，核心不做校验（只校
验 `method`/`request_id` 非空）。当前预留了两个入口：

1. **TSX/JS 入口**：`Wol.call(host, port, method, params)`（`src/module.rs`），
   返回 `WolCallResponse`。当前实现返回"接口已预留"错误，等待 agent 落地。
2. **后端代理入口**：`POST /call`（`backend/http.rs` 的 `handle_call`），同样
   返回 501 Not Implemented，预留 body 格式 `{host, port, method, params}`。

## 后续接入步骤（示例：假设目标机运行一个电源代理）

1. 目标主机上运行自建服务（如监听 TCP 8888 的 agent），约定方法名与参数字典：
   ```json
   { "method": "power.suspend", "params": "{}" }
   ```
2. 为 `wol-core::ext::Extension` 提供真实 transport：
   - 原生端：在 `src/adapter.rs` 实现一个 `Extension`，用 TCP/HTTP 连接目标机。
   - Web 端：在 `backend/http.rs` 的 `handle_call` 中解析 body → 连接目标机 →
     返回结果（后端能做浏览器不能做的出站连接）。
3. UI 层调用 `Wol.call(...)`，把返回的 `WolCallResponse.message` 展示给用户。

因为 `CallRequest`/`CallResponse`/`Extension` 已经在核心定稿，未来新增能力
**不需要改动设备台账、UI 外壳或适配层**——只需一个 `method` 字符串与对应的
agent 侧处理。
