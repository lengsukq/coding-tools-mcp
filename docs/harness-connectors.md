# 通用 Agent Harness 与本地 MCP 接入指南

Coding Tools MCP 将上层 AI 客户端与真实执行环境分离。一个兼容 MCP 的 Harness 可以通过单一入口访问本机和已配对设备上的授权工作区，不需要为每个项目或每台设备创建独立连接。

![统一 MCP 与多设备架构](./images/mcp-federation.svg)

## 1. 选择连接方式

| 使用场景 | 传输 | 配置 |
| --- | --- | --- |
| 本机 CLI / 桌面 Harness | stdio | 启动原生 `coding-tools-mcp mcp-stdio` 桥接进程 |
| 支持本地 HTTP 的 Harness | Streamable HTTP | `http://127.0.0.1:<port>/mcp` |
| 远程或网页 AI | HTTPS / Streamable HTTP | Global MCP 公网地址，OAuth 或 Bearer |
| 跨设备开发 | 上述任一入口 | 入口与目标设备完成联邦配对并授权共享 Workspace |

Codex、Claude Code、Gemini CLI、OpenCode 等属于可按其 MCP 能力接入的候选客户端；具体配置语法、认证支持和工具兼容性以各客户端版本为准，并不表示每个版本均已通过端到端测试。

## 2. 本机 stdio

桌面端初次使用推荐从「工作台 → 开始使用」进入「连接 AI 客户端」。启动 MCP 后，点击「检测本机客户端」：识别已有的 Codex、Claude Code、Claude Desktop、Cursor、Gemini CLI、Antigravity 和 OpenCode 配置文件，预览新增项并确认写入。此操作仅添加 Coding Tools MCP，不移除原有服务；已有配置、同名冲突、无法解析或预览后发生变化的文件不会被覆盖。原文件会备份，可在 MCP 聚合中心的「配置备份与还原」恢复。未发现配置文件时，使用手动接入生成对应客户端的配置片段。

全局默认可信命令策略（trusted），新工作区默认继承全局策略，在目标设备原生进程中执行工作区内命令；这不授予工作区外的整机终端权限，也不取消高风险命令的本地临时授权。已有用户的自定义权限不会被重置。

工作区标题栏的「打开本机终端」可由桌面用户直接在项目目录打开系统终端，macOS 使用 Terminal，Windows 优先 Windows Terminal，Linux 使用已安装的图形终端。该入口仅用于用户手动操作，并不是 MCP 的整机命令执行授权。首次启动时若尚无项目，会展示可跳过的引导；完成客户端接入后可在工作台自行确认验证结果。

1. 启动 Coding Tools MCP 的 Global MCP 服务。
2. 在桌面端「Gemini App · MCP 连接」的 Local MCP 面板生成凭据并复制命令（OAuth 推荐）。
3. 在支持 stdio 的 Harness 中注册服务器进程。以下为通用配置结构示意，客户端实际字段可能不同：

```json
{
  "mcpServers": {
    "coding-tools": {
      "command": "/absolute/path/to/coding-tools-mcp",
      "args": ["mcp-stdio", "http://127.0.0.1:28765/mcp"]
    }
  }
}
```

使用实际安装路径、端口和面板生成的凭据，不要将 Token 或 Secret 写进仓库。桥接进程仅接受带显式端口的回环 HTTP `/mcp` 地址，无需 Node.js 或公网隧道；Global MCP 服务必须保持运行。Bearer 模式仅在启用本机回环免授权时支持面板自动准备本地桥接；否则使用兼容的认证方式。

## 3. 本机 HTTP 与公网 HTTPS

支持 Streamable HTTP 的本地客户端可直接填入回环地址，按服务端认证策略配置凭据。运行在云端的 AI 无法访问用户电脑的 localhost；此时应使用 Global MCP 的公网 HTTPS 地址和适配的 OAuth / Bearer 认证。详情见 [网页客户端接入](./web-chat-connectors.md)。

## 4. 跨设备工作区选择

先在目标设备注册项目，启用联邦并完成配对。跨网段可使用可信 overlay 网络；服务器部署见 [Linux Headless 指南](./linux-headless.md)。

建议接入后按以下顺序验证：

1. `workspace_list`：发现本机和对等节点的 Workspace。
2. `device_list`（若客户端工具目录提供）：查看设备状态。
3. 复制目标工作区返回的完整 ID；远程 ID 为 `{device_id}:{workspace_id}`。
4. 在 `server_info`、`git_status` 等项目工具调用中显式传入该 `workspace_id`，验证目标设备和仓库。
5. 支持持久 MCP Session 的客户端也可以先 `workspace_select`，再调用项目工具。

如果设备离线、共享权限不足或目标不明确，应停止对应操作并检查路由，不应默默改为本机执行。

## 5. 给 Harness 的使用指引

```text
使用 Coding Tools MCP 进行项目开发。
先调用 workspace_list，确认目标设备与 Workspace。
每次项目工具调用显式传入目标 workspace_id。
远程文件、命令和 Git 操作使用 MCP 工具，不使用本机 Shell 代替。
复杂任务维护 Goal / Plan，执行后运行 Quality Gate 并检查 Diff。
在完成或交接时保存必要的 History。
```

![开发工作流](./images/mcp-workflow.svg)

## 6. 聚合外部 MCP（Upstream MCP Hub）

无需在每个上层 AI 客户端中重复维护一套 `mcpServers`：在桌面端「应用设置 → 展开高级设置 → MCP 聚合中心」或 Linux CLI（`coding-tools-mcp upstream add / import / test`）挂载其他 Stdio / Streamable HTTP / Legacy SSE MCP 后，所有连入本入口的客户端均可统一使用。聚合中心默认展示常用操作，工具暴露模式与阈值等高级参数按需展开：

- **直出模式（`direct`）**：上游工具自动带 `{alias}__{tool}` 前缀（自动去重如 `lightisle_get_health → lightisle__get_health`）并归一化为跨模型兼容的 ≤64 字符名称直接进入 `tools/list`，适合少量高频工具；
- **懒加载代理模式（`proxy`）与按工具置顶直出**：默认自动为每个代理上游生成 1 个轻量专属门面工具 `{alias}__mcp`（支持 `action: search | call`，让 Antigravity / Claude Code 等按工具名懒加载的宿主一眼发现服务并少一轮往返），同时保留 `mcp_upstream_list`、`mcp_upstream_tools`、`mcp_upstream_call` 跨服检索（描述与 `initialize.instructions` 动态列出已挂载上游）；并可在代理模式下把少量高频工具**置顶直出**（CLI：`coding-tools-mcp upstream tools <alias> --pin <tool>`），其余工具继续按需代理；
- **实时变更推送与灵活阈值**：支持 Streamable HTTP `GET /mcp` SSE 及 `mcp-stdio` 桥接自动转发 `notifications/tools/list_changed`，配置切换、同步或置顶后客户端实时感知；直出告警阈值可按需调整或设为 `0` 关闭（CLI：`coding-tools-mcp upstream config --direct-threshold 0`）；
- 两种模式均支持按单工具细粒度禁用，并统一记录到 Tool Audit（自动解包 `mcp_upstream_call` 与 `{alias}__mcp` 调用并标注 `upstream:<alias>`）与隔离存储敏感凭据；
- **聚合并替换（一键接管）**：在扫描本机客户端（Claude Desktop / Claude Code / Cursor / Antigravity / Gemini CLI / Codex / OpenCode）导入时，可勾选「聚合并替换原客户端配置」（CLI：`coding-tools-mcp upstream import --scan --yes --replace`）。执行前自动保存原文件快照到 `data/harness-backups/`，仅移除本次接管的旧 MCP 并写入统一的 `coding-tools` 入口（按客户端自动选择本机 HTTP 或 `mcp-stdio` 桥接，也可手动切换），随时支持一键还原原配置（CLI：`coding-tools-mcp upstream backups` / `restore <BACKUP_ID>`）。

## 7. 能力边界与安全

- 本项目提供 MCP 执行基础设施，不替代上层 Harness 的模型推理或 Agent Loop，也不自动接管其内置编辑器与 Shell。
- 请求级 Workspace 路由可避免会话切换串线，但不等同于多 Agent 并发写入隔离；同一仓库的并行修改仍需要协调。
- 联邦只访问已配对、在线并授权的工作区；并非任意公网机器或自动多 Agent 调度平台。
- Computer Use 目前是 macOS 原生能力，需单独开启和授权。
- 本地免认证仅适用于可信回环环境；公网入口应启用认证。优先使用最小权限账号及工作区策略。

返回 [README](../README.md) · [架构设计](./project-context/architecture.md)
