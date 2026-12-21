<p align="center">
  <img src="src-tauri/icons/128x128.png" width="96" alt="Coding Tools MCP 图标">
</p>

<h1 align="center">Coding Tools MCP</h1>

<p align="center">
  一个 MCP，连接你的 AI、所有设备、所有项目和开发工具。
</p>

<p align="center">
  <a href="https://github.com/lengsukq/coding-tools-mcp/releases/latest"><img src="https://img.shields.io/github/v/release/lengsukq/coding-tools-mcp?label=Release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/Windows-x64-0078D4?logo=windows" alt="Windows x64">
  <img src="https://img.shields.io/badge/macOS-Universal-000000?logo=apple" alt="macOS Universal">
  <img src="https://img.shields.io/badge/Linux-Desktop%20%26%20Headless%20(x64%2Farm64)-FCC624?logo=linux&logoColor=black" alt="Linux Desktop and Headless">
  <a href="https://www.apache.org/licenses/LICENSE-2.0"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="README.md">中文</a> · <a href="README.en.md">English</a> · <a href="https://github.com/lengsukq/coding-tools-mcp/releases/latest">下载最新版</a>
</p>

> **求职 / Open to work** · 杭州或远程 / Hangzhou or remote · AI 应用、Agent、全栈开发 / AI apps, agents & full-stack · [个人介绍与作品 / About & work](https://blog.lengsu.top/about)

Coding Tools MCP 是面向开发者的 **跨设备 AI 开发工作台与统一 MCP 网关**。

你不需要换掉正在使用的 AI，也不需要为每台电脑重新配置一套开发助手。把 ChatGPT、Codex、Claude Code、Cursor、Gemini 等兼容 MCP 的客户端连接到同一个入口，就能让 AI 在你授权的电脑和服务器上读取项目、修改代码、运行测试、查看 Git，并继续上一次开发任务。

**用你喜欢的 AI，开发你所有设备上的项目。**

本项目源自 [xyTom 的 Coding Tools MCP](https://github.com/xyTom/coding-tools-mcp)，基于 [mybolide 的 Rust/Tauri 桌面版](https://github.com/mybolide/coding-tools-mcp) 继续开发，是社区维护的下游版本，非官方发行版。感谢两位上游作者及所有贡献者；参见 [上游文档](https://coding-tools-mcp.github.io/docs/)、[LICENSE](LICENSE) 和 [NOTICE](NOTICE)。

[快速开始](#五分钟开始使用) · [多设备开发](#一次连接开发所有设备上的项目) · [MCP 聚合](#一个入口聚合所有外部-mcp支持一键接管) · [版本对比](#不同版本怎么选) · [Linux 无头部署](docs/linux-headless.md) · [接入指南](docs/harness-connectors.md)

## 为什么需要它

| 你遇到的问题 | Coding Tools MCP 如何解决 |
| --- | --- |
| 在网页或手机上和 AI 聊代码，AI 却看不到本机仓库、不能运行测试 | 让支持远程 MCP 的 AI 客户端调用真实文件、命令、Git 和测试工具，不再手动复制代码与日志。 |
| Mac、Windows、Linux 项目分散，来回 SSH、切换桌面或重新配置 AI | 一个 MCP 连接访问已配对设备上的多个授权工作区，操作在目标设备执行。 |
| 换一个 AI 客户端就要重装或重新配置 GitHub、数据库等 MCP | 外部 MCP 集中配置、统一管理，所有兼容客户端复用同一入口。 |
| MCP 装得越多，工具列表越长，AI 选工具越来越困难 | 高频工具直接调用，低频工具按需检索；两种方式可以混合使用，减少无关工具占用上下文。 |
| 对话过长或换模型后，AI 忘记已完成事项和下一步 | 将进度、决策和验证证据保存到项目，按需恢复和搜索，而不是依赖某个聊天平台的历史。 |
| AI 说“改好了”，但不知道改了什么、测试是否通过 | 通过 Git Diff、任务验收、Quality Gate 和调用记录检查实际成果。 |
| 想让网页 AI 或同事临时访问本地开发页面，每次都要手工配置穿透 | 授权后由 AI 自主管理临时 HTTP 预览，复用公网入口，自动到期回收。 |

## 30 秒看懂怎么用

1. [下载安装桌面应用](https://github.com/lengsukq/coding-tools-mcp/releases/latest)，跟随首次启动引导选择项目目录。
2. 打开左侧「连接 AI 客户端」，启动 MCP 服务。
3. 点击「检测本机客户端」，预览并确认配置。网页 AI 则按需设置 HTTPS 公网入口。
4. 在 AI 对话中发送「请调用 workspace_list，列出我的项目」，确认后开始开发。

本机连接无需公网隧道；高级配置默认折叠。支持检测 **Codex、Claude Code、Claude Desktop、Cursor、Gemini CLI、Antigravity、OpenCode** 的现有配置文件，预览后增量添加连接并自动备份。未检测到配置时可以手动生成配置片段。

> 本文介绍 main 分支当前能力；已发布的安装包可能暂未包含最新的接入向导和动态端口功能，请以对应 [Release](https://github.com/lengsukq/coding-tools-mcp/releases) 为准。

[完整安装步骤](#五分钟开始使用) · [ChatGPT 配置](#mcp-connector) · [本机客户端接入](docs/harness-connectors.md)

## 核心能力

### 一套开发环境，不绑定某个 AI

Coding Tools MCP 不内置模型、不要求将项目迁移到某个 IDE，也不是另一个需要单独购买模型额度的 AI 编程客户端。**推理由你现有的 AI 客户端负责，项目、工具、执行环境和开发进度由 Coding Tools MCP 统一组织。**

兼容客户端可通过原生 Rust stdio 桥接或 Streamable HTTP 接入；支持远程 MCP 的网页客户端可使用 HTTPS。具体可用工具、调用限制和订阅额度取决于客户端，项目不会增加或绕过平台额度。

## 一次连接，开发所有设备上的项目

<p align="center">
  <img src="docs/images/mcp-federation.svg" alt="多个 AI 客户端通过统一入口访问本机、远程电脑与 Linux 服务器" width="920">
</p>

这是与传统单工作区 MCP 的核心区别：**一个 Global MCP 入口，可以路由到不同设备、不同项目，而不必为每个项目暴露一个独立 MCP 服务。**

假设你在 MacBook 上使用 Codex，家里有一台 Mac mini，还有 Windows 测试机和 Linux 云服务器：

| 设备 | AI 可以通过统一入口做什么 |
| --- | --- |
| MacBook | 开发日常项目、检查代码变更 |
| Mac mini | 修改授权项目，构建 macOS / iOS 应用 |
| Windows | 执行 Windows 平台构建及测试 |
| Linux | 管理授权的后端项目、运行测试、查看工作区日志 |

你可以在同一个 AI 对话中说：“先修改 Mac mini 上的项目，再去 Windows 运行测试，最后检查 Linux 上的后端项目。”

每个请求都可以显式指定工作区和设备，真实文件与命令在目标设备执行。无需复制整个仓库，也无需在每台执行设备单独安装同一个 AI Harness。

Linux 支持独立的 x64 / ARM64 无头二进制、仓库自动发现、systemd 常驻和一键安装，服务器不需要桌面环境。[Linux 部署指南](docs/linux-headless.md)

> 跨设备开发要求设备在线、完成配对并授权工作区，可通过局域网或可信 overlay 网络连接。只有经 MCP 调用的工具会远程路由；客户端自带 Shell 和编辑器不会自动接管为远程工具。

## 一个入口，聚合所有外部 MCP（支持一键接管）

<p align="center">
  <img src="docs/images/mcp-aggregation.svg" alt="统一网关聚合 Stdio、Streamable HTTP 与 Legacy SSE 外部 MCP" width="920">
</p>

**配置一次 MCP，多个 AI 客户端都能使用。** 不再为每个客户端维护重复的 MCP 配置、环境变量和访问凭据。

- **兼容三种主流传输**：Stdio（npx、uvx、本地二进制）、Streamable HTTP、Legacy SSE。
- **直出与懒加载混合**：常用工具直接出现在工具列表，低频工具通过专属代理入口按需搜索和调用；也可以在代理模式中置顶常用工具，减少上下文负担。
- **集中治理**：统一启停、测试、单工具过滤、凭据隔离和调用审计；各上游连接独立，并支持工具列表变更通知。

### 聚合并替换：已有配置也能迁移

<p align="center">
  <img src="docs/images/mcp-takeover-flow.svg" alt="扫描客户端配置、预览修改、备份与还原" width="920">
</p>

普通一键接入只新增 Coding Tools MCP。若希望进一步把现有外部 MCP 收口，在聚合中心选择「导入已有 MCP → 聚合并替换原客户端配置」：预览 Diff 后只替换选中的条目，自动保存原文件，随时还原。支持上述七类本机客户端；CLI 和详细配置见 [Harness 接入指南](docs/harness-connectors.md)。

## 从需求到交付，跨会话持续开发

<p align="center">
  <img src="docs/images/mcp-workflow.svg" alt="目标规划、执行、质量验证和历史归档工作流" width="920">
</p>

- **小修改直接做，大任务先规划**：Direct / Plan / Goal 按复杂度选择，不强制所有开发任务走重型流程。
- **交付可验证**：真实的文件变更、Git Diff、Quality Gate 执行证据与人工验收，避免把 AI 的完成声明当成实际结果。
- **真实设备交互**：在 macOS 上可按需授权原生 Computer Use，让 AI 观察屏幕、操作鼠标和键盘，辅助图形界面验证；保留操作审计和紧急暂停。
- **进度跟着项目走**：项目内 History 保存检查点、决策和下一步，换模型或新建对话也可恢复；只有 AI 实际调用历史工具时才会保存，不会在后台录制聊天。

## 从代码到可访问的预览

AI 启动本地开发服务后，可以使用 `port_tunnel` 创建临时 HTTPS 预览链接，不需要再启动额外的穿透进程或逐个填写端口。一次明确授权后，AI 可自行选择开发端口，关闭旧映射并创建新映射。

同一入口最多 **5 条活动映射**，默认 **10 分钟**，有效期上限可配置至 24 小时；到期自动关闭。配对设备需单独授权，保留常见敏感端口保护和访问凭证。链接持有者可访问服务，只用于可信开发环境，具体 SPA/HMR 限制见 [端口穿透指南](docs/port-tunnel.md)。

## 不同版本怎么选

三者有共同的开源基础，但解决问题的侧重点不同，并非简单的版本升级关系。

| 版本 | 最适合 | 主要优势 | 取舍 |
| --- | --- | --- | --- |
| [xyTom 原版](https://github.com/xyTom/coding-tools-mcp/tree/9f37c8313344d7a3e4486dacbd36bb0c3a59b48d) | 单仓库、CLI、容器化或嵌入式运行 | Python MCP 核心、单工作区边界、默认 safe 权限、公开合规与真实任务评测、Docker/云沙箱方案 | 更聚焦执行内核，不以跨设备桌面管理为主要目标。 |
| [mybolide 桌面版](https://github.com/mybolide/coding-tools-mcp/tree/a90e49ab27a9778773a5f4fa386035507c910548) | 希望用图形界面管理项目、远程接入及历史进度 | Rust/Tauri 桌面端、多工作区管理、项目历史、FRP/Cloudflare、ChatGPT MCP 和 GPT Actions | 公开文档中的连接与公网地址以工作区为中心。 |
| **[lengsukq 本项目](https://github.com/lengsukq/coding-tools-mcp)** | 多电脑、多项目、多 AI 客户端的日常开发 | 单入口多工作区路由、跨设备联邦、Linux Headless、外部 MCP 聚合与迁移、动态端口预览、渐进式接入引导 | 功能更多，跨平台维护与授权管理更复杂；尚不提供 GPT Actions 网关或整机 AI 终端授权。 |

对比依据为 2026-12-09 查阅的两份上游 main 源码目录与 README（链接固定到所查阅提交），以及本项目当前源码。未进行统一性能、资源占用或安全基准测试，不宣称任何分支全面优于其他分支。原版的执行边界及评测工程、mybolide 的桌面化与项目历史都是值得保留和尊重的基础。

## 五分钟开始使用

### 1. 安装客户端（桌面端或 Linux 无头服务器）

打开 [Releases](https://github.com/lengsukq/coding-tools-mcp/releases/latest) 并下载对应安装包，或直接在 Linux 服务器上使用一键安装脚本：

| 系统与形态 | 安装方式 / 安装包 |
| --- | --- |
| Windows 10/11 x64 | `Coding.Tools.MCP_*_x64-setup.exe` |
| macOS（Intel + Apple Silicon） | `Coding.Tools.MCP_*_universal.dmg` |
| Linux 桌面端（x64） | `*.deb` / `*.AppImage` |
| Linux 无头服务器（x64 / ARM64，零 GTK 依赖） | `coding-tools-mcp-v*-linux-*-headless.tar.gz` 或下方一键脚本 |

macOS 安装包目前未签名。如果系统阻止首次打开，请在“系统设置 → 隐私与安全性”中确认打开。

#### Linux 服务器一键安装（无头模式）

```bash
# 1) 一键安装无头二进制（自动识别 x86_64 / aarch64）
curl -fsSL https://raw.githubusercontent.com/lengsukq/coding-tools-mcp/main/scripts/install-linux.sh | bash

# 2) 一键安装 + systemd 开机常驻 + 开启跨设备联邦 + 自动纳管 ~/code 下全部 .git 仓库 + 打印 6 位配对码
curl -fsSL https://raw.githubusercontent.com/lengsukq/coding-tools-mcp/main/scripts/install-linux.sh | \
  bash -s -- --service --lan --auto-root ~/code --pair-pin
```

- 以 `sudo bash -s -- --service ...` 执行时自动安装 **root 系统级 systemd**（`/etc/systemd/system/coding-tools-mcp.service`）；普通用户自动安装 **`systemd --user`**。
- 国内网络可附加 `--mirror https://gh-proxy.com/`；如需从最新源码直接编译可附加 `--from-source`。
- 完整 CLI 子命令、systemd 日志、跨网段组网与排障说明见：[Linux 无头模式与服务器部署指南](docs/linux-headless.md)。

### 2. 添加项目工作区

1. 在首次启动向导或左侧「我的项目」点击添加项目。
2. 选择项目根目录，应用自动创建工作区。
3. 工作区长期保留在左侧列表中，可在项目设置中调整名称。首次引导可以跳过，后续在工作台继续。

### 3. 配置公网隧道或本地连接

- **本机客户端（推荐）**：打开左侧「连接 AI 客户端」，选择「本机连接」，无需公网隧道。支持本地回环 HTTP 或原生 `mcp-stdio` 桥接。
- **跨设备局域网协同**：在左侧「设备管理」中发现并配对设备，通过 6 位配对码安全握手，使用 `{device_id}:{workspace_id}` 访问目标设备上的授权项目。
- **公网远程访问（ChatGPT / Gemini 网页版 / claude.ai / Grok）**：在「连接 AI 客户端」选择网页与远程连接，再展开高级连接配置：
  - **零门槛推荐：Cloudflare Quick Tunnel**。选择 Cloudflare 快速模式，无需账号即可生成 `https://<随机>.trycloudflare.com` 公网地址，并支持在面板中一键强制重启隧道；长期使用建议 FRP 固定子域名或外部反向代理。
  - 在 **「应用设置 → 网络与工具」** 中安装或识别 `frpc` / `cloudflared`。
  - 在 **「应用设置 → MCP 连接 → FRP 服务器配置」** 中保存服务器、端口和 Token，再回到 Global MCP 连接选择 FRP 并填写唯一子域名。

如果还没有可用的 FRPS 服务端，可以参考：[FRPS 服务端安装教程（微信公众号）](https://mp.weixin.qq.com/s/kmpQhHsvmHlaLfj4rw3A0Q)。安装完成后，把服务端地址、端口和 Token 填入客户端的“FRP 配置”即可。

### 4. 启动 MCP

在「连接 AI 客户端」点击「启动 MCP 服务」。客户端会显示：

- 唯一本地 MCP 地址，例如 `http://127.0.0.1:28765/mcp`；
- 公网 HTTPS MCP 地址；
- ChatGPT / Gemini 连接所需的认证与桥接信息；
- 实时日志和健康检查结果（支持分别检查本地与公网端点、OAuth 元数据和 MCP 受保护资源，并在桌面端直接查看最近的 MCP 请求日志，确认工具列表、历史与检查点调用是否真正到达服务端）。

### 5. 连接 AI 客户端

**本机一键接入：** 支持检测 Codex、Claude Code、Claude Desktop、Cursor、Gemini CLI、Antigravity 和 OpenCode 已有配置文件。点击「检测本机客户端 → 预览并配置 → 确认添加并备份」。不会移除原有 MCP；发现同名冲突、配置异常或预览后文件变化时拒绝写入。未检测到配置文件时，展开「手动接入其他客户端」生成配置片段。备份可在 MCP 聚合中心还原。具体客户端兼容性以实际版本为准。

除 ChatGPT 外，claude.ai、Grok、Gemini 等支持远程 MCP Connector 的网页客户端都可以接入同一工作区：[网页 Chat 客户端接入矩阵](docs/web-chat-connectors.md) 提供逐客户端配置、认证选择和排查表。

支持 MCP 的客户端使用界面中的公网 MCP URL。OAuth 当前支持 Authorization Code + PKCE S256、Dynamic Client Registration（`/register`）和 Refresh Token。支持动态注册的客户端可以直接读取服务端 metadata 并注册自己的 Client；不支持 DCR 的旧客户端仍可继续使用桌面端配置的静态 Client ID / Secret。

首次连接建议先明确选择 Workspace；历史初始化不再是必需步骤：

```text
workspace_list
workspace_select(workspace_id=...)
server_info
git_status
```

这样 Agent 不需要依赖聊天上下文猜测当前项目。如果客户端不能稳定保留 MCP Session，单次跨 Workspace 操作可以改用 `workspace_invoke(workspace_id=..., tool=..., arguments=...)`，而不是反复切换或猜测目录。需要显式创建或恢复历史目标时，再使用 History 能力。

## ChatGPT 接入方式

### MCP Connector

配置前请先确认：

1. Global MCP 服务和公网隧道均处于运行状态。
2. “健康检查”中的公网 MCP 检查通过；如果使用 OAuth，再确认 OAuth 受保护资源和授权元数据检查通过。
3. 从桌面端“GPT 配置”卡片复制“公网 MCP 地址”。使用 OAuth 时需要授权口令；只有客户端不支持动态注册时才需要额外填写静态 Client ID / Secret。

> ChatGPT 必须使用公网 HTTPS `/mcp` 地址，不能使用 `http://127.0.0.1:28766/mcp` 之类的本地地址。ChatGPT 的菜单名称可能随版本和语言设置略有变化。

#### 1. 开启 ChatGPT 开发人员模式

打开 ChatGPT 设置，进入“账户安全与登录”，开启“开发人员模式”。该开关允许添加未经验证的 MCP 连接器。

![在 ChatGPT 中开启开发人员模式](docs/images/gpt-config-1.png)

*开发人员模式具有较高权限，只应连接你自己部署或明确可信的 MCP 服务。*

#### 2. 创建 MCP 插件

在 ChatGPT 左侧进入“插件”，点击右上角的 `+` 新建插件，然后选择 MCP（测试版）并填写：

| ChatGPT 字段 | 填写内容 |
| --- | --- |
| 名称 | 自定义一个容易识别的名称，例如 `Coding Tools MCP` |
| 描述 | 简要说明它连接的项目或用途 |
| 连接 | 粘贴桌面端“GPT 配置”中的公网 MCP 地址，URL 应以 `/mcp` 结尾 |
| 身份验证 | 与桌面端保持一致；截图以 OAuth 为例 |

![在 ChatGPT 中新建 MCP 插件并填写连接信息](docs/images/gpt-config-2-detail.png)

使用 OAuth 时，优先让支持 Dynamic Client Registration 的客户端根据 metadata 自动注册；若当前客户端只支持静态 OAuth，则继续填写桌面端提供的 Client ID 和 Client Secret。保存或连接后会进入授权页面，输入桌面端“GPT 配置”卡片中的授权口令完成授权。

> Client Secret、授权口令和 Bearer Token 都属于敏感信息，不要粘贴到对话、Issue 或公开截图中。若桌面端使用 Bearer 或不启用认证，请在 ChatGPT 中选择当前界面提供的对应认证方式。

#### 3. 验证连接

创建一个启用了该插件的新对话，并发送：

```text
请使用 Coding Tools MCP 先调用 workspace_list，选择 coding-tools-mcp 工作区，
然后调用 server_info 和 git_status，告诉我当前 Workspace、MCP 状态和 Git 状态。
```

如果能够返回当前项目的信息，说明“桌面端 → 公网隧道 → OAuth → ChatGPT → MCP 工具”链路已经打通。当前会话默认允许记录检查点；旧会话是否注入由工作区的“历史上下文”面板多选控制。

如果 ChatGPT 仍显示旧的工具列表，请断开并重新连接插件，或创建一个新对话后再次验证。

#### 常见问题

| 现象 | 优先检查 |
| --- | --- |
| ChatGPT 无法连接 | 是否使用公网 HTTPS `/mcp` 地址，而不是 `127.0.0.1`；桌面端公网 MCP 健康检查是否通过 |
| OAuth 授权失败 | Client ID、Client Secret 和授权口令是否来自同一个工作区；OAuth 元数据检查是否通过 |
| 看不到新增工具 | 断开并重新连接插件，然后创建一个新对话 |
| 工具调用失败 | 打开桌面端“日志”和“健康检查”，确认请求是否到达 MCP 服务 |

## 让项目记住每次对话

普通聊天记录适合回看交流内容，但不适合作为长期开发交接。Coding Tools MCP 将会话进度写入当前项目的 `docs/history-session/`，让上下文跟随项目，而不是困在某一个聊天窗口里。

历史上下文面板提供当前会话记录开关、历史会话多选、预览和清除选择。应用选择后会刷新 MCP 上下文，只注入会话索引、最近检查点、关键文件和精选片段；每个会话最多 3 条片段、每条最多 512 字节。完整 Markdown 历史仍保存在 `docs/history-session/`，需要时再用搜索和分页读取工具恢复。

默认 `compact` profile 通过 Stable Tool API v2 的 `history_manage` 聚合入口访问历史能力；`core` / `advanced` 兼容 profile 仍保留以下五个旧工具名：

| 工具 | 作用 |
| --- | --- |
| `history_session_bootstrap` | 兼容或手动初始化/恢复项目会话；compact 模式只返回有界索引，不返回全量历史 |
| `history_session_checkpoint` | 当前会话默认按需追加结构化进度；可省略 `session_key` 和 `expected_path`，服务端会懒初始化目标 |
| `history_session_validate` | 检查历史编号、文件和会话映射；必要时重建派生索引，不删除已有历史 |
| `history_session_search` | 按确定性关键词搜索长期 Markdown 档案，返回有界的命中位置和短片段 |
| `history_session_read` | 按编号或搜索结果位置，无损、UTF-8 安全地分页读取一份原始 Markdown 档案；默认每页 `16 KiB`，最多 `64 KiB`，根据 `next_cursor` 继续读取 |

典型效果：

```text
对话 1：分析项目 → 修改代码 → 运行测试 → 保存检查点
                                      ↓
对话 2：读取有界当前状态 → 搜索并精读需要的旧档案 → 从上次进度继续 → 保存新检查点
```

历史档案使用可读的 Markdown 格式，可以随项目备份或纳入 Git，也方便开发者直接审阅和修订。`memory/state.json` 是有界当前状态投影，`memory/manifest.json` 只保存位置、哈希与关键词，不复制正文；Markdown 才是长期、无损的事实来源。若手动调用 bootstrap，首次输入可作为 `initial_user_input` 传入；每轮检查点使用 `raw_user_input`，服务端无法读取未传入的远程聊天文本。检查点采用幂等追加，同一 `turn_id` 内容变化时保留 revision 与 supersedes 证据，并要求返回成功且会话目标一致后才确认保存成功。

> 历史持久化由 AI 调用 MCP 工具完成，并非桌面端在后台录制聊天内容。若客户端未触发工具调用，服务端无法凭空感知新的对话或任务进度。

## Agent 可以做什么

默认 `compact` profile 提供一组稳定、可组合的开发工具；`core` 和 `advanced` 作为 legacy 兼容 profile 保留：

| 类别 | 主要工具 |
| --- | --- |
| 文件读取 | `read_file`、`list_dir`、`list_files`、`search_text`、`grep_text`、`view_image` |
| 文件修改 | `apply_patch` |
| 命令执行 | `exec_command`、`write_stdin`、`read_output`、`kill_session` |
| Git | `git_status`、`git_diff`、`git_log`、`git_show`、`git_blame` |
| Workspace 路由 | `workspace_list`、`workspace_current`、`workspace_select`、`workspace_invoke` |
| 运行时 | `server_info` |
| 状态管理 | `history_manage`、`planning_manage`；Stable Tool API v2 继续提供聚合式生命周期接口 |
| 上游 MCP 聚合 | 直出 `{alias}__{tool}` 或懒加载代理元工具 `mcp_upstream_list`、`mcp_upstream_tools`、`mcp_upstream_call` |

聚合工具通过 `action` 参数完成生命周期操作，例如 `history_manage(action=search)` 或 `planning_manage(action=update_plan)`。这样新增生命周期行为时不需要持续扩大顶层 MCP Tool Schema；兼容 profile 仍可保留旧工具名。

长运行命令现在归属于 Workspace Runtime，而不是某一次 MCP transport 连接。`exec_command` 返回稳定 `command_id`，重新连接或从同一 Workspace 的另一运行入口仍可继续 `read_output` / `write_stdin` / `kill_session`；旧 `session_id` 参数继续兼容。stdout/stderr 在内存中保留固定预算的 Head + Tail 作为低延迟预览，同时完整原始输出会写入应用缓存目录；因此普通同步命令结束并从 SessionStore 回收后，稳定 `output_ref` 仍可分页读取中间内容。`read_output` 还支持 `query` / `regex` / `case_sensitive` 的受限日志搜索，完整日志不直接塞回模型上下文。

`exec_command(action=quality_gate)` 复用同一 Tool Surface 自动发现项目已有的 lint/check/typecheck/test/build/format 检查，支持 `dry_run`、`checks` 过滤和 `stop_on_failure`。每个派生检查都会重新经过现有命令策略，并返回紧凑的 `PASS/WARN/FAIL`、耗时、关键错误/警告计数及独立 `output_ref`；不会自动安装依赖、deploy 或 publish。

`server_info` 的 `runtime` 元数据包含 `runtime_id`、启动时间、应用版本、构建身份以及当前 Tool Profile 的 `tool_schema_version` / `tool_schema_hash`。客户端可以回传 `known_schema_hash`，在工具 Schema 已变化时得到 `schema_changed` / `reconnect_recommended`，避免继续误用旧 Runtime 或旧工具定义。

典型开发过程：

```text
打开 Workspace
  → 理解项目和 Git 状态
  → 搜索并读取代码
  → 事务化应用 Patch
  → 运行命令和测试
  → 检查 diff 并提交
```

高级 profile 还保留项目状态、操作记录等 Harness 能力，但普通文件修改和命令执行不要求先创建 Task。

## 权限与恢复模型

全局默认可信命令（`trusted`），新工作区默认继承全局策略；已有用户主动设置不重置。全命令权限（`dangerous`）无需普通命令白名单，但仍有工作区和危险操作检查。使用 `check_exec_environment` 或 `server_info` 查看生效模式。当前 `filesystem_scope` 仅支持 `workspace`；桌面「打开本机终端」是用户手动入口，并非 AI 整机终端授权，后者仍处于 [设计阶段](docs/host-terminal-design.md)。

高风险命令需要设备所有者在桌面端主动开启临时授权，默认 1 分钟、最长 10 分钟；MCP 的 `confirm=true` 不能代替该授权。到期、撤销或重启后失效，并请求终止关联直接子进程，不回滚已发生的操作。无头运行时暂不提供开启入口；命令策略不是操作系统沙箱。

项目采用 Workspace-first 权限模型：

- Workspace 内普通文件可以读取、创建、修改、删除和执行。
- Workspace 外允许完整只读：`read_file`、`list_dir`、`list_files`、`search_text`、`view_image`。
- Workspace 外写入、删除和执行会被阻止。
- `.git/**` 永久禁止写入。高风险文件（包括 `.github/**`、`.gitignore`、`Cargo.toml` / `Cargo.lock`、`package.json` / lockfile、`tauri.conf.json`、`vite.config.*`、`pyproject.toml`、README/LICENSE）默认禁止 Patch 写入，可在单个 Workspace 的“设置 → 仓库保护 → 允许 AI 修改高风险文件”中开启。即使开启，删除高风险文件仍需显式确认，命令级危险操作继续受原有策略保护。
- Patch 在单次操作内进行预检和失败恢复；长期恢复统一使用 Git，不创建全量 Workspace Snapshot。

> Windows 子进程目前仍是 `policy_only` 执行边界，返回中的 `sandbox_enforced: false` 是真实状态。静态命令策略不能等同于完整的操作系统文件系统沙箱。

## AI 自主管理临时端口穿透

在「应用设置 → 展开高级设置 → 权限与命令白名单 → 临时端口穿透」选择目标设备及有效期上限，确认授权即可，无需手填端口。AI 使用 `port_tunnel` 的 `create/list/status/close/capabilities` 管理临时链接：同一入口最多 5 条活动映射，默认 10 分钟（不超过设置上限），最长 24 小时。关闭或到期后可创建新映射，无需再次批准端口；新映射生成新链接，重复创建不会续期。远端需独立批准配对设备。保留认证、常见敏感端口拦截、审计和撤销；链接持有者可访问服务，仅用于可信开发环境。公网地址变化、网关停止或重启会使旧映射失效。详见 [端口穿透指南](docs/port-tunnel.md)。

## 本地开发

环境要求：Node.js 20+、Rust stable，以及当前系统的 [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/)。

```bash
npm install
npm run desktop
```

常用验证命令：

```bash
npm run test:workspace
npm run test:release
npm run check
npm run build
cd src-tauri && cargo test
cd src-tauri && cargo clippy --all-targets -- -D warnings
```

`npm run test:workspace` 专门运行真实 Workspace 生命周期回归，包括旧/损坏 Planning、Plan/Goal 门禁、History/Harness 内部状态和真实外部修改检测。`npm run test:release` 是本地发布前的统一 dogfood 入口，会串联版本检查、前端检查/构建和全部 Rust test targets。

Windows 也可以双击 `dev-desktop.cmd`。不要只用 `npm run dev` 验证桌面应用，它只启动 Vite，不会启动 Tauri 外壳。

## 项目结构

| 路径 | 作用 |
| --- | --- |
| `src-tauri/src/cli/` & `src-tauri/src/bin/coding-tools-mcp.rs` | 零 GTK 无头守护进程 `serve`、终端联邦配对、工作区自动发现与 `systemd` 服务管理 CLI |
| `scripts/install-linux.sh` | Linux 无头版一键安装、升级、systemd 集成与卸载脚本 |
| `src-tauri/src/tools/` | 统一 Tool 内核、Schema、Policy、文件/Git/Exec/History/Planning/Skill |
| `src-tauri/src/mcp/` | Global MCP Streamable HTTP 服务、OAuth/Review 路由与 `mcp-stdio` 无头桥接 |
| `src-tauri/src/upstream_mcp/` & `upstream_mcp.rs` | 全局 MCP 聚合引擎（Stdio / Streamable HTTP / Legacy SSE 客户端、直出/代理混合网关、客户端扫描与「聚合并替换」无损接管/备份还原） |
| `src-tauri/src/lan_peer/` & `lan_peer.rs` | 跨平台局域网设备发现、6 位配对码握手、HMAC 对等 RPC 与公网隔离 |
| `src-tauri/src/computer/` & `computer.rs` | macOS 原生 Computer Use（ScreenCaptureKit 截图观察、受控输入与权限门控） |
| `src-tauri/src/tool_audit/` & `tool_audit.rs` | 工具调用隐私安全审计、日期分区 JSONL 存储与过期轮转 |
| `src-tauri/src/review/` & `review.rs` | 工作区/会话/跨设备变更快照生成与 Unified/Split Diff 服务 |
| `src-tauri/src/tunnel/` | FRP / Cloudflare 隧道下载、配置与进程监督 |
| `src-tauri/tests/fixtures/` | 当前 Rust 集成测试使用的隔离 fixture |
| `src/` | Vue 3 + Vue Router + Tailwind CSS 4 桌面界面与多主题设计系统 |

## 致谢
感谢 [Linux.do](https://linux.do/) 社区对项目推广与反馈的支持。

## License

[Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0)
