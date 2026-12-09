<p align="center">
  <img src="src-tauri/icons/128x128.png" width="96" alt="Coding Tools MCP icon">
</p>

<h1 align="center">Coding Tools MCP</h1>

<p align="center">
  One MCP gateway for your AI clients, devices, projects and development tools.
</p>

<p align="center">
  <a href="https://github.com/lengsukq/coding-tools-mcp/releases/latest"><img src="https://img.shields.io/github/v/release/lengsukq/coding-tools-mcp?label=Release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/Windows-x64-0078D4?logo=windows" alt="Windows x64">
  <img src="https://img.shields.io/badge/macOS-Universal-000000?logo=apple" alt="macOS Universal">
  <img src="https://img.shields.io/badge/Linux-Desktop%20%26%20Headless%20(x64%2Farm64)-FCC624?logo=linux&logoColor=black" alt="Linux Desktop and Headless">
  <a href="https://www.apache.org/licenses/LICENSE-2.0"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="Apache-2.0"></a>
</p>

<p align="center">
  <a href="README.md">中文</a> · <a href="README.en.md">English</a> · <a href="https://github.com/lengsukq/coding-tools-mcp/releases/latest">Download latest</a>
</p>

Coding Tools MCP is a **cross-device AI development workbench and unified MCP gateway** for developers.

Keep the AI clients you already use. Instead of configuring a coding assistant on every machine, connect compatible clients such as ChatGPT, Codex, Claude Code, Cursor or Gemini to one gateway. They can read authorized projects, edit code, run tests, inspect Git changes and resume previous development work across your computers and servers.

**Use the AI you prefer. Develop on every device you own.**

This community-maintained downstream originates from [Coding Tools MCP by xyTom](https://github.com/xyTom/coding-tools-mcp) and builds on [mybolide's Rust/Tauri desktop version](https://github.com/mybolide/coding-tools-mcp). It is not an official distribution. Thanks to both upstream authors and all contributors; see [upstream documentation](https://coding-tools-mcp.github.io/docs/), [LICENSE](LICENSE) and [NOTICE](NOTICE).

[Quick start](#get-started-in-five-minutes) · [Multi-device development](#connect-once-develop-across-your-devices) · [MCP aggregation](#aggregate-all-external-mcps-behind-one-endpoint) · [Compare versions](#which-version-should-you-choose) · [Linux headless](docs/linux-headless.md) · [Client setup](docs/harness-connectors.md)

## Why use it

| The problem | How Coding Tools MCP helps |
| --- | --- |
| Your web or mobile AI can discuss code but cannot access your local repository or run tests | Compatible remote MCP clients can call real file, command, Git and test tools instead of relying on copied code and logs. |
| Projects are scattered across Mac, Windows and Linux machines | One MCP connection reaches authorized workspaces on paired devices; operations run on the target device. |
| Each AI client needs another copy of your GitHub, database or other MCP configuration | Configure external MCP servers centrally and reuse the same gateway across compatible clients. |
| Too many MCP tools make discovery and context management difficult | Expose frequent tools directly and discover the rest on demand, with hybrid direct and lazy proxy modes. |
| Long chats or model switches lose decisions and progress | Store checkpoints and evidence in the project, with searchable, on-demand context recovery. |
| An AI claims a task is done, but you cannot tell what changed or whether tests ran | Inspect real Git diffs, quality-gate evidence, task acceptance and audit records. |
| Sharing a local development page requires manual tunnel configuration | After approval, AI manages temporary HTTP previews through the existing public gateway, with automatic expiry. |

## Understand the workflow in 30 seconds

1. [Install the desktop app](https://github.com/lengsukq/coding-tools-mcp/releases/latest) and select a project in the first-run guide.
2. Open **Connect AI Clients** and start MCP.
3. Detect local clients, preview the addition and confirm. Configure public HTTPS only when needed for remote web clients.
4. Ask the AI to call `workspace_list`, confirm your project and start developing.

Local connections require no public tunnel. Advanced settings are collapsed by default. Existing configuration files for **Codex, Claude Code, Claude Desktop, Cursor, Gemini CLI, Antigravity and OpenCode** can be detected and incrementally updated after preview and confirmation, with automatic backup. Manual snippets are available when no config is detected.

> This README describes the current main branch. Released installers may not yet include the latest onboarding and dynamic port features; check the corresponding [Release](https://github.com/lengsukq/coding-tools-mcp/releases).

[Full setup](#get-started-in-five-minutes) · [ChatGPT configuration](#mcp-connector) · [Local client setup](docs/harness-connectors.md)

## Core capabilities

### One development environment, independent of your AI

Coding Tools MCP does not ship a model, require moving your project into another IDE, or sell a separate AI coding subscription. **Your existing AI client handles reasoning; Coding Tools MCP organizes projects, tools, execution and development progress.**

Compatible clients connect using the native Rust stdio bridge or Streamable HTTP; remote web clients can use HTTPS MCP where supported. Tool availability, usage limits and subscription quotas depend on the client. This project does not increase or bypass platform quotas.

## Connect once. Develop across your devices.

<p align="center">
  <img src="docs/images/mcp-federation.svg" alt="Multiple AI clients reach local, peer and Linux workspaces through one gateway" width="920">
</p>

A key distinction from a single-workspace MCP runtime: **one Global MCP endpoint routes to projects across different devices, without a separate MCP service per project.**

Imagine using Codex on your MacBook with a Mac mini at home, a Windows test machine and a Linux server:

| Device | What AI can do through one gateway |
| --- | --- |
| MacBook | Develop everyday projects and inspect changes |
| Mac mini | Edit authorized projects and build macOS / iOS apps |
| Windows | Run Windows builds and platform-specific tests |
| Linux | Work on authorized backend projects, run tests and inspect workspace logs |

In one conversation, ask the AI to update a project on the Mac mini, run Windows tests, and inspect the backend project on Linux. Requests can explicitly identify the workspace and device; actual file and command operations happen on the target machine. No repository copy or duplicate AI harness installation is necessary on each execution device.

Linux supports standalone x64 / ARM64 headless binaries, repository discovery, systemd and one-line installation, without a desktop environment. [Linux deployment guide](docs/linux-headless.md)

> Cross-device access requires online, paired devices and authorized workspaces, connected via LAN or a trusted overlay network. Only MCP tool calls are routed remotely; built-in client shells and editors are not automatically redirected.

## Aggregate all external MCPs behind one endpoint

<p align="center">
  <img src="docs/images/mcp-aggregation.svg" alt="Unified gateway aggregates Stdio, Streamable HTTP and Legacy SSE MCP servers" width="920">
</p>

**Configure your MCP servers once and reuse them across AI clients.** Stop duplicating configuration, environment variables and credentials for each client.

- **Three common transports:** Stdio (npx, uvx and local binaries), Streamable HTTP and Legacy SSE.
- **Hybrid direct and lazy proxy:** Expose frequent tools directly while searching and calling other tools through a per-server facade. Pin frequently used tools even in proxy mode to reduce context overhead.
- **Central management:** Start, stop, test, filter individual tools, isolate credentials and audit calls; upstream connections are independent and support tool-list change notifications.

### Aggregate & Replace: migrate existing configurations

<p align="center">
  <img src="docs/images/mcp-takeover-flow.svg" alt="Scan client configurations, preview changes, back up and restore" width="920">
</p>

Ordinary one-click connection only adds Coding Tools MCP. To consolidate existing external servers, choose Import Existing MCPs and opt into Aggregate & Replace: preview diffs, replace only selected entries, and back up original files for restoration. It supports the seven local clients listed above. See the [Harness setup guide](docs/harness-connectors.md) for CLI and detailed configuration.

## From intent to delivery, across conversations

<p align="center">
  <img src="docs/images/mcp-workflow.svg" alt="Goal planning, execution, verification and history workflow" width="920">
</p>

- **Match the workflow to the task:** Direct, Plan and Goal modes let small changes stay simple while larger work can use structured plans and acceptance criteria.
- **Verify delivery:** Inspect actual file changes, Git diffs, Quality Gate evidence and human acceptance instead of trusting a completion claim.
- **Interact with the real device:** On macOS, separately authorized native Computer Use enables screen observation and guarded mouse/keyboard input for GUI verification, with audits and emergency pause.
- **Keep progress with the project:** Project-local History stores checkpoints, decisions and next steps for recovery in a new chat or model. History requires actual AI tool calls; it does not record chats in the background.

## From code to a shareable preview

When AI starts a local development server, it can use `port_tunnel` to create a temporary HTTPS preview without another tunnel process or manually entering individual ports. After explicit approval, AI chooses development ports, closes old mappings and creates fresh ones.

Each gateway allows **five active mappings**, **ten minutes by default**, with an owner-configured maximum of 24 hours and automatic expiry. Paired devices require independent approval; common sensitive-port restrictions and capability links remain in place. Anyone holding a link can access its service, so use trusted development environments only. See the [port preview guide](docs/port-tunnel.md) for SPA/HMR limitations.

## Which version should you choose?

The three projects share an open-source lineage but focus on different problems, rather than forming a simple upgrade sequence.

| Version | Best for | Strengths | Trade-offs |
| --- | --- | --- | --- |
| [xyTom original](https://github.com/xyTom/coding-tools-mcp/tree/9f37c8313344d7a3e4486dacbd36bb0c3a59b48d) | Single repositories, CLI, containers and embedding | Python MCP core, single-workspace boundary, safe mode by default, public compliance and workload evaluations, Docker/cloud sandbox options | Focuses on execution infrastructure rather than cross-device desktop management. |
| [mybolide desktop](https://github.com/mybolide/coding-tools-mcp/tree/a90e49ab27a9778773a5f4fa386035507c910548) | Graphical project management, remote access and project history | Rust/Tauri desktop, multi-workspace management, project history, FRP/Cloudflare, ChatGPT MCP and GPT Actions | Public documentation centers connections and public addresses on individual workspaces. |
| **[lengsukq downstream](https://github.com/lengsukq/coding-tools-mcp)** | Daily development across computers, projects and AI clients | Unified workspace routing, device federation, Linux Headless, MCP aggregation and migration, dynamic previews, progressive onboarding | Broader feature set entails greater cross-platform and permission-management complexity; no GPT Actions gateway or host-wide AI terminal grant today. |

Comparison based on upstream README files and source trees inspected on December 9, 2026 (links pin the reviewed commits), plus the current downstream source. No shared performance, resource-use or security benchmark has been run; this is not a claim that any branch is universally better. The original project's execution-boundary and evaluation work and mybolide's desktop and history foundations remain valuable contributions.

## Get started in five minutes

### 1. Install the client (Desktop or Linux Headless Server)

Open [Releases](https://github.com/lengsukq/coding-tools-mcp/releases/latest) and download the package for your platform, or use the one-line installer on Linux servers:

| Platform | Package / Installer |
| --- | --- |
| Windows 10/11 x64 | `Coding.Tools.MCP_*_x64-setup.exe` |
| macOS (Intel + Apple Silicon) | `Coding.Tools.MCP_*_universal.dmg` |
| Linux Desktop (x64) | `*.deb` / `*.AppImage` |
| Linux Headless Server (x64 / ARM64, zero GTK) | `coding-tools-mcp-v*-linux-*-headless.tar.gz` or one-line script below |

The macOS build is currently unsigned. If macOS blocks the first launch, allow it from System Settings → Privacy & Security.

#### One-line Linux headless install

```bash
# Install the headless binary (auto-detects x86_64 / aarch64)
curl -fsSL https://raw.githubusercontent.com/lengsukq/coding-tools-mcp/main/scripts/install-linux.sh | bash

# Install + enable systemd daemon + LAN federation + auto-discover ~/code repos + print 6-digit PIN
curl -fsSL https://raw.githubusercontent.com/lengsukq/coding-tools-mcp/main/scripts/install-linux.sh | \
  bash -s -- --service --lan --auto-root ~/code --pair-pin
```

Run with `sudo bash -s -- --service ...` for a system-level `systemd` unit (`/etc/systemd/system/coding-tools-mcp.service`), pass `--from-source` to build the zero-GTK binary from `main`, or pass `--mirror <URL>` to use a GitHub download mirror. See [docs/linux-headless.md](docs/linux-headless.md) for the complete CLI and deployment reference.

### 2. Add a project workspace

1. Add a project from the first-run guide or the sidebar's **My Projects** section.
2. Select the project root directory; the app creates the workspace automatically.
3. The project remains available in the sidebar. Rename it in project settings. You can skip setup and resume it later from the Dashboard.

### 3. Configure local bridge, LAN pairing, or public tunnel

- **Local desktop clients (recommended)**: Open **Connect AI Clients** and choose the local connection mode. Use loopback HTTP or the built-in native `mcp-stdio` bridge; no public tunnel is required.
- **Cross-device LAN collaboration**: Discover and pair peers in **Device Management** using a six-digit PIN. Access authorized projects on the target device via `{device_id}:{workspace_id}`.
- **Public remote access (ChatGPT / Gemini web / claude.ai / Grok)**: Choose the web/remote connection mode and expand advanced connection settings:
  - **Zero-setup default: Cloudflare Quick Tunnel.** Select Cloudflare Quick Tunnel to generate a `https://<random>.trycloudflare.com` public URL without an account (supports one-click forced restart in the UI). For long-term use, prefer FRP with a fixed subdomain or an external reverse proxy.
  - Install or detect `frpc` / `cloudflared` from **Settings → Network & Tools**.
  - Save the server, port, and token under **Settings → MCP Connection → FRP Server Configuration**, then select that profile and one subdomain in Global MCP Connection.

If you do not have an FRPS server yet, follow this [FRPS server installation guide (Chinese, WeChat)](https://mp.weixin.qq.com/s/kmpQhHsvmHlaLfj4rw3A0Q). After deployment, enter the server address, port, and token under **FRP settings** in the desktop client.

### 4. Start MCP

Open **Connect AI Clients** and start the MCP service. The desktop client shows:

- the single local MCP URL such as `http://127.0.0.1:28765/mcp`;
- the public HTTPS MCP URL;
- authentication and bridge details for ChatGPT / Gemini;
- live logs and per-check health results (verifying local and public endpoints, OAuth metadata, and the MCP protected-resource document, with recent MCP request logs viewable directly in the desktop app).

### 5. Connect an AI client

**Local one-click setup:** Detect existing configuration files for Codex, Claude Code, Claude Desktop, Cursor, Gemini CLI, Antigravity and OpenCode. Preview the addition and confirm to create an automatic backup before writing. Existing MCP services are preserved; conflicting names, invalid configuration and stale previews are rejected. Generate a manual client-specific snippet when a file is missing. Restore backups in the MCP Aggregation Hub. Compatibility depends on the actual client version.

Beyond ChatGPT, any web client with a remote MCP connector can reach the same workspace — claude.ai, Grok, Gemini, and generic connectors included. See the [web chat connector matrix](docs/web-chat-connectors.md) for per-client configuration, authentication choices, and troubleshooting.

Use the public MCP URL shown by the app. OAuth now supports Authorization Code + PKCE S256, Dynamic Client Registration (`/register`), and Refresh Tokens. Clients with DCR support can register themselves from the server metadata; older clients can continue to use the static Client ID / Secret configured in the desktop app.

For a first connection, explicitly choose a Workspace first; history bootstrap is optional:

```text
workspace_list
workspace_select(workspace_id=...)
server_info
git_status
```

This keeps the agent from guessing the project from chat context. If a client cannot reliably preserve MCP Session state, use `workspace_invoke(workspace_id=..., tool=..., arguments=...)` for explicit one-off operations rather than repeatedly selecting or inferring a directory.

## Connect ChatGPT

### MCP Connector

Before configuring ChatGPT, make sure that:

1. Global MCP and the public tunnel are both running.
2. The public MCP endpoint passes the desktop health check. If OAuth is enabled, also verify the protected-resource document and authorization metadata.
3. You have copied the **Public MCP URL** from the desktop **GPT configuration** card. OAuth needs the authorization password; static Client ID / Secret values are only needed when the client does not support dynamic registration.

> ChatGPT must use the public HTTPS `/mcp` URL. A local address such as `http://127.0.0.1:28765/mcp` is not reachable from ChatGPT. After connecting, call `workspace_list` and `workspace_select` to choose the project context. Menu names may vary slightly by ChatGPT version and language.

#### 1. Enable ChatGPT developer mode

Open ChatGPT settings, go to **Account security and sign-in**, and enable **Developer mode**. This allows unverified MCP connectors to be added.

![Enable developer mode in ChatGPT](docs/images/gpt-config-1.png)

*Developer mode grants powerful access. Only connect MCP servers that you operate or explicitly trust.*

#### 2. Create the MCP plugin

Open **Plugins** from the ChatGPT sidebar, click the `+` button, select the MCP beta option, and enter:

| ChatGPT field | Value |
| --- | --- |
| Name | A recognizable name such as `Coding Tools MCP` |
| Description | A short description of the connected project or purpose |
| Connection | The public MCP URL from the desktop **GPT configuration** card; it should end in `/mcp` |
| Authentication | The same mode configured in the desktop app; the screenshot uses OAuth |

![Create an MCP plugin and enter its connection details](docs/images/gpt-config-2-detail.png)

For OAuth, prefer Dynamic Client Registration when the client supports it and let the client register from the server metadata. If the client only supports static OAuth credentials, use the Client ID and Client Secret shown by the desktop app. When the authorization page opens, enter the authorization password from the desktop **GPT configuration** card.

> Client Secrets, authorization passwords, and Bearer tokens are sensitive. Never paste them into chats, issues, or public screenshots. If the desktop app uses Bearer or no authentication, select the matching option currently offered by ChatGPT.

#### 3. Verify the connection

Start a new conversation with the plugin enabled and ask:

```text
Use Coding Tools MCP to call workspace_list, select the coding-tools-mcp Workspace,
then call server_info and git_status. Tell me the active Workspace, MCP state, and Git status.
```

If ChatGPT returns information from the current project, the desktop app, public tunnel, authentication, ChatGPT, and MCP tool chain are connected end to end. History can be initialized explicitly when a client or workflow needs a dedicated archived session, but it is not a prerequisite for normal development.

If ChatGPT still shows an old tool list, disconnect and reconnect the plugin or verify again in a new conversation.

#### Troubleshooting

| Symptom | Check first |
| --- | --- |
| ChatGPT cannot connect | Confirm that the URL is the public HTTPS `/mcp` endpoint rather than `127.0.0.1`, and that the public MCP health check passes |
| OAuth authorization fails | Confirm that the Client ID, Client Secret, and authorization password come from the same workspace, and check the OAuth metadata results |
| New tools are missing | Disconnect and reconnect the plugin, then start a new conversation |
| A tool call fails | Open **Logs** and **Health checks** in the desktop app and confirm that the request reached the MCP service |

## Let the project remember every conversation

Chat transcripts are useful for rereading a discussion, but they are a poor long-term development handoff. Coding Tools MCP stores progress in `docs/history-session/` under the current project, so context follows the repository instead of staying trapped in one chat window.

The History Context panel controls current-session recording, multi-selects older sessions, previews the selected context, and clears selections. Applying a selection refreshes MCP context with only a bounded session index, recent checkpoints, key files, and selected snippets; the full Markdown archives remain in `docs/history-session/` and are searched/read on demand when exact older context is required.

The default `compact` profile exposes history through the Stable Tool API v2 `history_manage` aggregate entry point. The five lifecycle-specific names below remain available in compatibility profiles:

| Tool | Purpose |
| --- | --- |
| `history_session_bootstrap` | Initialize or restore a project session; preserve verbatim `initial_user_input` and return a stable `session_key`, `current_path`, and bounded current state instead of all history |
| `history_session_checkpoint` | Append structured progress and verbatim `raw_user_input` to the stable target returned by bootstrap; reject mismatched targets instead of writing to another history file |
| `history_session_validate` | Validate numbering, history files, and session mappings; rebuild derived indexes when needed without deleting existing history |
| `history_session_search` | Search lossless Markdown archives by deterministic keywords and return a bounded page of locations and snippets |
| `history_session_read` | Read one original Markdown archive losslessly in UTF-8-safe pages by number or a search result path; pages default to `16 KiB`, are capped at `64 KiB`, and continue with `next_cursor` |

History uses readable Markdown that can be backed up or committed with the project. `memory/state.json` is a bounded current-state projection, while `memory/manifest.json` stores only archive locations, hashes, and keywords; Markdown remains the lossless source of truth. ChatGPT must pass verbatim first-turn and per-turn text as `initial_user_input` and `raw_user_input`, because the server cannot inspect remote chat text that was not provided as a tool argument. Checkpoints are idempotent, changed content for the same `turn_id` is retained as a revision with supersession evidence, and progress should only be reported as saved after the tool returns `ok=true` with the same session target.

> History persistence is performed when the AI calls the MCP tools; the desktop app does not record chat content in the background. If the client does not invoke a tool, the server cannot infer that a new conversation or task has happened.

## What an agent can do

The default `compact` profile provides a stable, composable development tool set; `core` and `advanced` remain available as legacy-compatible profiles:

| Category | Main tools |
| --- | --- |
| File reading | `read_file`, `list_dir`, `list_files`, `search_text`, `grep_text`, `view_image` |
| File modification | `apply_patch` |
| Command execution | `exec_command`, `write_stdin`, `read_output`, `kill_session` |
| Git | `git_status`, `git_diff`, `git_log`, `git_show`, `git_blame` |
| Workspace routing | `workspace_list`, `workspace_current`, `workspace_select`, `workspace_invoke` |
| Runtime | `server_info` |
| State management | `history_manage`, `planning_manage`; Stable Tool API v2 continues to provide aggregate lifecycle interfaces |
| Upstream MCP Hub | Direct `{alias}__{tool}` or lazy proxy meta-tools `mcp_upstream_list`, `mcp_upstream_tools`, `mcp_upstream_call` |

Aggregate tools use an `action` field, for example `history_manage(action=search)` or `planning_manage(action=update_plan)`. This keeps the top-level MCP schema stable as lifecycle behavior grows while compatibility profiles can retain legacy tool names.

Long-running commands are owned by the Workspace Runtime rather than one MCP transport connection. `exec_command` returns a stable `command_id`, so reconnecting or using another runtime entry point for the same Workspace can continue with `read_output`, `write_stdin`, or `kill_session`; legacy `session_id` arguments remain supported. stdout and stderr keep a bounded in-memory head and tail for low-latency previews while the complete raw streams are appended to the application cache. A stable `output_ref` therefore remains pageable after a normal synchronous command has completed and its SessionStore entry has been reclaimed. `read_output` also supports bounded `query` / `regex` / `case_sensitive` searches without injecting the entire raw log into model context.

`exec_command(action=quality_gate)` reuses the same Tool Surface to discover existing lint/check/typecheck/test/build/format checks. It supports `dry_run`, `checks` filtering, and `stop_on_failure`; every derived command is revalidated by the normal command policy and returns compact `PASS/WARN/FAIL` evidence, duration, key error/warning counts, and its own `output_ref`. The gate does not install dependencies, deploy, or publish.

`server_info.runtime` exposes a `runtime_id`, start time, application version, build identity, and the active Tool Profile's `tool_schema_version` / `tool_schema_hash`. A client can send `known_schema_hash` and receive `schema_changed` / `reconnect_recommended` when its cached Tool Schema is stale.

A typical development loop is:

```text
Open Workspace
  → understand project and Git state
  → search and read code
  → apply a transactional patch
  → run commands and tests
  → inspect the diff and commit
```

The advanced profile retains project-state and operation-history Harness capabilities, but normal edits and command execution do not require a Task.

## Permission and recovery model

The global default is trusted commands (`trusted`); new workspaces inherit that policy. Existing custom settings are not reset. Full command permissions (`dangerous`) bypass ordinary allowlists but retain workspace and dangerous-operation checks. Inspect the effective policy with `check_exec_environment` or `server_info`. Currently `filesystem_scope` only supports `workspace`. Open Local Terminal is a user-initiated desktop action, not host-wide AI terminal access, which remains a [design proposal](docs/host-terminal-design.md).

Classified high-risk commands require separate owner authorization in the desktop app: one minute by default, at most ten minutes. MCP `confirm=true` cannot grant it. Expiry, revocation or restart invalidates authorization and requests termination of associated direct child processes, without rolling back completed effects. Headless runtimes have no activation entry point yet. Command policy is not an OS sandbox.

The project uses a Workspace-first permission model:

- Normal files inside the Workspace can be read, created, modified, deleted, and executed.
- Outside the Workspace, `read_file`, `list_dir`, `list_files`, `search_text`, and `view_image` provide read-only access.
- Writes, deletes, and command execution outside the Workspace are blocked.
- `.git/**` is permanently protected. High-risk files (including `.github/**`, `.gitignore`, `Cargo.toml` / `Cargo.lock`, `package.json` / lockfiles, `tauri.conf.json`, `vite.config.*`, `pyproject.toml`, README / LICENSE) reject Patch writes by default and can be enabled from **Workspace → Settings → Repository protection → Allow AI to modify high-risk files**. Even when enabled, deleting high-risk files still requires explicit confirmation and destructive command policies remain in effect.
- Patch performs preflight validation and operation-local recovery; long-term recovery uses Git instead of full Workspace snapshots.

> Windows child-process execution currently uses a `policy_only` boundary. The honest runtime value is `sandbox_enforced: false`; static command policy is not a complete OS filesystem sandbox.

## AI-managed temporary port previews

In **Settings → Advanced Settings → Permissions and Command Allowlist → Temporary Port Preview**, select the target device and maximum lease duration, then approve dynamic port selection without entering individual ports. AI manages links using `port_tunnel` with `create/list/status/close/capabilities`. Each gateway supports at most five active mappings, ten minutes by default (bounded by the configured maximum), up to 24 hours. Closing or expiring a mapping frees a slot; new mappings get fresh links and duplicate creation does not renew an existing lease. Remote devices require separate owner approval. Authentication, common sensitive-port restrictions, auditing and revocation remain in place. Anyone holding a preview link can access its service; use only trusted development environments. Address changes, gateway shutdown and restarts invalidate existing mappings. See the [port preview guide](docs/port-tunnel.md).

## Local development

Requirements: Node.js 20+, Rust stable, and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform.

```bash
npm install
npm run desktop
```

Useful verification commands:

```bash
npm run test:workspace
npm run test:release
npm run check
npm run build
cd src-tauri && cargo test
cd src-tauri && cargo clippy --all-targets -- -D warnings
```

`npm run test:workspace` runs the real Workspace lifecycle regression suite, including legacy/corrupt Planning, Plan/Goal gates, managed History/Harness state, and real external-change detection. `npm run test:release` is the local pre-release dogfood entry point and runs version checks, frontend checks/build, and every Rust test target.

On Windows, you can also run `dev-desktop.cmd`. Do not use `npm run dev` alone to validate the desktop application; it starts Vite without the Tauri shell.

## Project layout

| Path | Purpose |
| --- | --- |
| `src-tauri/src/cli/` & `src-tauri/src/bin/coding-tools-mcp.rs` | Zero-GTK headless daemon (`serve`), terminal LAN pairing, `.git` auto-discovery, and `systemd` CLI |
| `scripts/install-linux.sh` | One-line Linux headless installer, in-place upgrader, systemd integration, and uninstaller |
| `src-tauri/src/tools/` | Shared file, Patch, Exec, Git, Planning, History, and Skill tool kernel |
| `src-tauri/src/mcp/` | Global MCP Streamable HTTP server, OAuth/Review routes, and `mcp-stdio` bridge |
| `src-tauri/src/upstream_mcp/` & `upstream_mcp.rs` | Global MCP aggregation hub (Stdio / Streamable HTTP / Legacy SSE clients, Direct/Proxy hybrid gateway, 7-client scanner & Aggregate & Replace takeover/backup/restore) |
| `src-tauri/src/lan_peer/` & `lan_peer.rs` | Cross-platform LAN discovery, 6-digit PIN pairing, HMAC peer RPC, and tunnel isolation |
| `src-tauri/src/computer/` & `computer.rs` | Native macOS Computer Use (`ScreenCaptureKit` capture, guarded input, and policy gates) |
| `src-tauri/src/tool_audit/` & `tool_audit.rs` | Privacy-safe tool-call auditing, daily JSONL storage, and retention rotation |
| `src-tauri/src/review/` & `review.rs` | Workspace/session/peer change snapshots and Unified/Split Diff service |
| `src-tauri/src/tunnel/` | FRP / Cloudflare tunnel download, config, and process supervision |
| `src-tauri/tests/fixtures/` | Isolated fixtures used by current Rust integration tests |
| `src/` | Vue 3 + Vue Router + Tailwind CSS 4 desktop UI and multi-theme design system |

## License

[Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0)
