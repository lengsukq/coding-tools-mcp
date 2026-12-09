# Device-owner host terminal — implementation design

Status: host-wide AI terminal access is design only. The existing workspace execution boundary remains unchanged. The desktop project header now has a separate, user-initiated Open Local Terminal action (macOS Terminal, Windows Terminal/CMD, Linux graphical terminal). It opens the registered project directory without accepting arbitrary command text, and is not exposed as an MCP tool.

## Authorization and routing

- Host access is a separate, default-denied device capability. Workspace permission inheritance, including dangerous mode, never grants it.
- Only the target device owner's local UI or authenticated local administrative control plane can grant/revoke it. MCP arguments, metadata and forwarded requests cannot create a grant.
- Authenticate every host operation; for remote access require the target peer's verified identity, explicit target device and a separate owner-approved remote grant. Older peers remain workspace-only.
- Bind each terminal session to its device, authenticated principal and grant generation. Recheck authorization on creation, input and output access. Revocation invalidates the generation and terminates associated child processes.

## Execution and interfaces

- Keep the existing workspace request and resolver behavior. Introduce host scope only after authorization is enforced end to end. Resolve absolute and home-relative paths on the target device, never on the forwarding device.
- Use the target account's native shell and appropriate login/profile environment, without privilege escalation. Provide distinct direct-command and shell execution semantics.
- Implement a separate PTY-backed session manager (Unix PTY on macOS/Linux; ConPTY on Windows), bounded output, input, cancellation, timeout and process-tree cleanup. Do not reuse unbound workspace sessions.
- Declare scope and terminal capability only when implemented and supported; maintain the legacy workspace default.
- Display target device, actual grant status, scope, revocation and audit events in settings. Audit authorization changes, execution lifecycle and actor/device identifiers without collecting environment secrets or raw terminal output.

## Acceptance tests

Verify default denial, forged metadata denial, workspace isolation, grant/revoke races, cross-principal session denial, remote peer denial, target path resolution, login environment, interactive input and process-tree termination on all three supported operating systems. Do not advertise host scope until those checks pass.
