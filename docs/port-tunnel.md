# 临时端口穿透（统一 Global Gateway）

## 当前实现

只复用已经启用、启用 MCP 认证的 HTTPS Global Gateway；不会创建额外 Cloudflare/FRP 进程或打开新监听端口。桌面端「应用设置 → 展开高级设置 → 权限与命令白名单 → 临时端口穿透」由设备所有者一次性批准目标设备（本机或已配对设备）及动态端口权限，无需手动填写端口。策略及映射保存在运行时内存中，默认关闭，重启不恢复。默认单次 10 分钟（不超过配置上限），所有者可调整上限至 24 小时；同一入口所有客户端合计最多 5 条活动映射，每条最多 16 个并发转发连接。AI 可自行选择开发 HTTP 端口、关闭映射并创建新映射；关闭或到期自动释放名额，新映射生成全新凭证，重复创建不会延长原映射 TTL。MCP 不可开启策略或修改上限。旧版显式端口白名单授权保持原语义，撤销后重新开启即可切换为动态端口。

## MCP 调用

`port_tunnel` 是 Gateway 工具，不经 `workspace_invoke`。先调用 `{"action":"capabilities"}` 检查状态。创建示例：

```json
{"action":"create","port":5173,"duration_minutes":10,"label":"Web preview","path_mode":"strip"}
```

远程目标创建时增加 `"device_id":"<device_list 返回的已配对设备 ID>"`；本机省略此字段。两端都必须明确批准对应配对设备的动态端口权限，旧版白名单目标仍仅允许已批准端口。远程映射先处于 connecting，经过目标端签名应答和回环 TCP 探测成功后才发布链接；失败或取消会撤销待创建映射。

`capabilities` 返回 `dynamic_ports`、`active_count`、`max_active`、`default_minutes` 和 `max_minutes`，用于 AI 在申请前确认可用名额和时长。调整端口时先关闭自己不再需要的映射，再创建目标端口的新映射；不能修改别人创建的映射，也不会静默替换已存在的链接。

返回 `tunnel_id`、`device_id`、`public_url`、`base_path`、`port`、`remaining_seconds`、`requests`、`response_bytes`、`active_connections` 与 `status`。通过 `{"action":"list"}` 查看自己的映射，`{"action":"status","tunnel_id":"..."}` 查询，`{"action":"close","tunnel_id":"..."}` 关闭。OAuth 按经验证的客户端身份隔离管理；共享 Bearer 的持有者共享同一管理身份，本机可信回环也是共享身份。不会用客户端传入的 session metadata 作为授权身份。

链接含随机访问凭证，持有者均可访问，不能写入日志或公开发布。只代理已授权目标设备的 127.0.0.1 HTTP 端口，不支持用户指定 IP、网关自身端口、常见数据库/远程调试等敏感端口。敏感端口保护不能识别运行于任意高位端口的敏感应用，动态授权仅适用于可信开发环境。无需另选穿透供应商。公网地址必须保留正确 Host/authority，并且支持 /p/ 路由及 HTTP Upgrade。Cloudflare/FRP/外部反代如何处理外层 Upgrade 取决于既有配置。

## 前端应用兼容性

默认 `strip` 模式会移除 `/p/<capability>/` 前缀，支持相对路径资源、HTTP 请求流、响应流，以及局域服务响应的同目标重定向改写。若服务需要感知路径前缀，使用 `path_mode:"preserve"`，将返回的 `base_path` 配置到框架的 base、SPA router basename、API 路径及 WebSocket/HMR 路径；必要时重启开发服务器。此模式会将访问路径（含凭证）传给本机服务，须避免在其日志中输出。不得依赖根绝对路径自动重写，也不会将未知的根路径路由到任意应用。Vite 等框架需根据版本配置 HMR 客户端使用公网 wss 地址及映射前缀，允许 opaque Origin；不得关闭所有安全检查来强行适配。WebSocket 数据通道已通过回环真实 Upgrade、`vite-hmr` 子协议、双向数据及撤销关闭测试；具体 Vite 版本和真实浏览器 HMR 尚需验证。

同一公网域名下，路径不是安全边界。代理强制 CSP sandbox（无 allow-same-origin）、限制子资源与连接到映射路径、禁用 Worker/Service Worker、iframe、表单和弹窗、禁止跨目标 Location，剥离请求的 Cookie/Authorization/MCP session/forwarded headers，剥离响应 Set-Cookie、Refresh、Service-Worker-Allowed 等非白名单头。为安全起见，不支持基于 Cookie 的登录、任意同源脚本、OAuth 回调、绝对根路径自动改写或任意不受信任站点的透明托管；浏览器沙箱不是网络/操作系统沙箱，也不保证与已有同源 Service Worker 的完全隔离。优先只共享可信开发预览，必要时应提供独立预览域名。

生命周期：关闭、授权撤销、网关监听器停止或到期均终止连接；公网地址变化时撤销旧链接，界面更新到新地址，必须本机重新批准后创建，不进行隐式续期。统计记录 HTTP 响应字节及请求次数，WebSocket 流量不包含在 HTTP 字节统计中。MCP 管理动作及生命周期事件进入既有审计系统，避免存储链接凭证。

## 配对设备端口代理

在已有公网入口的 A 设备上，通过「临时端口穿透」选定已配对的 B 设备与时长上限；在 B 设备上，通过「配对设备入站授权」选定 A 与时长上限。两端批准后即可动态选择端口，无需手工维护端口列表。B 不需要配置自己的公网域名或启动任何额外穿透进程。两端 LAN 联邦须开启并处于 full 信任模式；仅使用已保存的配对 IP 地址，无 DNS/任意目标地址或重定向跟随，不支持多跳。

在 A 的 Global MCP 连接调用：

```json
{"action":"create","device_id":"<B 的设备 ID>","port":5173,"duration_minutes":10,"path_mode":"preserve","label":"Remote frontend"}
```

返回的 HTTPS 地址始终属于 A。B 仅连接自己的回环端口，不把应用直接开放到公网；但 A 的授权设备能通过加密字节流访问 B 已授权范围内的开发端口，不能用此功能分享管理或敏感服务。A/B 的批准绑定配对设备身份及密钥；更换凭据后需重新批准。双方分别限制敏感端口、时长、最多 5 条活动租约及并发数。目标端必须先收到签名 prepare，再接受该租约的签名 stream；所有操作通过现有 LAN 认证、单跳、时间戳及 nonce 防重放校验。关闭和到期的旧租约 ID 保留有界防重放记录，新租约可重复使用同一端口。响应包含基于配对密钥与握手 transcript 的认证证明；传输使用分方向密钥和 ChaCha20-Poly1305 AEAD 记录（有界帧、独立计数器、认证 EOF）。不是 TLS，不提供前向保密；网络元数据仍可被观察。仅适用于双方明确授权的可信配对设备。

关闭映射时立即取消源侧流，并尽力发送签名 close 到目标；目标授权撤销或租约到期会主动断开流，离线时依赖各自原始期限兜底。活动流定期核验配对状态和密钥。入站授权独立于本机公网地址，但停止 MCP listener 或重启时清空。授权不会由 AI 自动开启或续期。暂未在真实两台物理设备、Windows/Linux 上做端到端部署验证。

## Vite / SPA 配置示例

使用 `path_mode:"preserve"`，获得返回的 `base_path` 后，在开发服务器及路由器中使用该临时路径。以 Vite 为例（具体配置需按项目的 Vite 版本验证）：

```ts
// 仅用于当前临时预览；不要提交含 capability 的真实路径。
export default {
  base: process.env.PREVIEW_BASE_PATH || "/",
  server: {
    host: "127.0.0.1",
    hmr: process.env.PREVIEW_HOST
      ? { protocol: "wss", host: process.env.PREVIEW_HOST, clientPort: 443 }
      : undefined,
  },
};
```

设置环境变量 PREVIEW_BASE_PATH 为返回的 base_path、PREVIEW_HOST 为公网域名（非 443 的 HTTPS 入口需调整 clientPort），并让 router basename、API 请求与动态导入保持相同前缀。切勿把访问凭证保存进 Git、分析平台或公开日志。若服务已有相对路径，无需配置 preserve。不要关闭 Vite 的 Host/token 安全校验，也不应依赖任意 HTML/JS 的根路径自动替换。Cookie 登录与需要正常同源存储/Service Worker 的站点仍不适用；应使用独立可信预览域名以获取完整浏览器同源语义。

## 验证

`cargo test --manifest-path src-tauri/Cargo.toml --lib port_tunnel --locked` 测试所有者隔离、期限、并发数量、访问路径和请求凭证过滤、回环 HTTP 流、撤销后的缓存处理、真实 Upgrade、SPA 保留前缀、加密记录和配对租约。测试不启动真实公网穿透；Windows/Linux 与真实代理服务兼容性仍需设备侧验收。
