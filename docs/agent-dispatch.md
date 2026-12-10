# 通过 MCP 把任务交给本地 CLI
首版适用于 macOS / Linux。网页或其他 MCP 客户端只负责派单；设备上有人确认后，CLI 才启动。本机已登录的 CLI 继续使用原供应商的登录和配额。不会代装 CLI、代登录或自动发版。

## 配置（每台执行设备一次）
1. 先在设备上安装并登录要用的 CLI。用 `coding-tools-mcp agent config-path` 查看设备侧模板文件的位置。
2. 用 `coding-tools-mcp agent preset codex /absolute/path/to/codex` 生成一个模板。另有 `claude` 和 `gemini`。Codex 预设尝试以 workspace-write 运行；Claude Code 和 Gemini 模板默认使用各自的计划/只读模式。CLI 版本不支持预设参数时会报错，不会退回到高权限模式。
3. 在该位置新建 JSON，填入模板，并且只列出要启用的已注册工作区。路径必须是工作区的规范绝对路径（macOS 上请注意符号链接）。

```json
{
  "workspaces": {
    "/absolute/path/to/project": ["codex", "my-cli"]
  },
  "templates": {
    "codex": {
      "program": "/absolute/path/to/codex",
      "args": ["--ask-for-approval", "never", "exec", "--sandbox", "workspace-write", "--json", "-"],
      "timeout_seconds": 600
    },
    "my-cli": {
      "program": "/absolute/path/to/my-agent",
      "args": ["run", "--prompt", "{task}"],
      "timeout_seconds": 600
    }
  }
}
```

自定义模板要使用项目之外、由设备所有者信任的可执行程序。最多允许一个独立的 `{task}` 参数；不填则从 stdin 传入任务。不会通过 shell 解析或展开命令。不继承 API Key 等环境变量；如需认证，请采用 CLI 自带的本机登录。自定义工具的实际隔离能力取决于那个 CLI 与本机设置，启动不等于授予本程序新的沙箱能力。

## 派单和检查
1. MCP 客户端选定项目后，调用 `agent_dispatch(action="list")`。客户端无需知道二进制位置。
2. 使用 `agent_dispatch(action="submit", executor="codex", objective="给 README 增补本地开发说明")`。请求会返回待确认的运行 ID，一小时后过期；同一工作区同一时间只有一个待确认或运行中的任务。
3. 在执行设备的项目根目录运行 `coding-tools-mcp agent run <run-id>`，读完项目、程序与任务详情后输入完整 ID。取消待确认任务用 `agent reject <run-id>`；运行中按 Ctrl+C。按需用 `agent status` 查看本地最新任务。如果运行器异常退出后仍显示运行中，先在设备上确认旧进程已退出，再运行 `agent recover <run-id>` 标记失败。通过 MCP 查询用 `agent_dispatch(action="status", run_id="...")`。
4. stdout / stderr 仅在确认执行的本机终端显示，且各自最多采集 32 KiB。检查输出和代码 diff 后，可用 `coding-tools-mcp agent summary <run-id> "<已审阅的说明>"` 把简短结果发布到该 MCP 任务。退出码 0 不等于正确、已测试、已提交或已推送；请单独查看 diff 并运行测试。

只读工具档位不能派单。首版执行限定 Direct 模式且不能覆盖进行中的 Harness 活动任务。排队与执行状态写入设备侧，关键阶段写入操作记录；它不替代计划和验收。不要把自动化 CLI 模板当成命令执行权限的替代品。

本地确认是交互护栏，不是操作系统权限边界。对于不可信的工作区或客户端，请不要启用模板，也不要授予它们可写入设备配置或启动任意宿主进程的权限。

启动前会重新确认派单时的工作区注册仍有效、路径未变且工具档位允许写入。旧版待确认任务如果没有注册 ID，需要取消后重新派单。运行中同一工作区的 MCP 修改和新 Harness 任务会返回忙碌，已运行的 MCP 后台命令也会阻止 CLI 启动。查询可继续，最近 24 条记录（含当前任务）按各自运行 ID 保留。这个锁协调 Coding Tools MCP 的操作，不会锁住外部编辑器。
