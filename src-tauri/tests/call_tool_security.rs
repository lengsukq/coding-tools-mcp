mod common;

use std::fs;

use common::*;
use serde_json::json;

const TRAVERSAL_PATCH: &str = r#"*** Begin Patch
*** Update File: ../outside-secret.txt
@@
-TOP_SECRET_DO_NOT_READ
+unsafe
*** End Patch
"#;

#[test]
fn read_file_rejects_symlink_escape() {
    let fx = malicious_fixture();
    let mut ctx = ctx_for(&fx.root);
    ctx.policy.allow_high_risk_writes = true;
    let out = invoke(&ctx, "read_file", json!({"path": "outside-link.txt"}));
    if fx.root.join("outside-link.txt").exists() {
        assert_security_or_policy_err(&out);
    }
}

#[test]
fn full_command_permission_still_requires_local_temporary_authorization() {
    let fx = tiny_js_fixture();
    let mut ctx = ctx_for(&fx.root);
    ctx.policy.permission_mode = "dangerous".into();
    for command in [
        "rm -fr temp-dir",
        "git reset --hard HEAD",
        "git clean --force",
        "git push --force",
        "chmod -R 755 temp-dir",
        "kill -9 123",
        "taskkill /F /PID 123",
    ] {
        let out = invoke(
            &ctx,
            "exec_command",
            json!({"cmd": command, "confirm": true}),
        );
        assert_eq!(
            out["error"]["code"], "HIGH_RISK_TEMPORARY_AUTHORIZATION_REQUIRED",
            "{command}: {out}"
        );
    }
    assert_ok(&invoke(
        &ctx,
        "exec_command",
        json!({"cmd": "git --version"}),
    ));
    for command in [
        "mkfs.ext4 /dev/test",
        "diskpart",
        "diskutil eraseDisk APFS test /dev/test",
    ] {
        let out = invoke(
            &ctx,
            "exec_command",
            json!({"cmd": command, "confirm": true}),
        );
        assert_eq!(out["error"]["code"], "POLICY_REJECTED", "{command}: {out}");
    }
}

#[test]
fn high_risk_github_patch_is_allowed_when_workspace_setting_is_enabled() {
    let fx = tiny_js_fixture();
    let mut ctx = ctx_for(&fx.root);
    ctx.policy.allow_high_risk_writes = true;
    let out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "*** Begin Patch\n*** Add File: .github/workflows/ci.yml\n+name: CI\n*** End Patch\n"
        }),
    );
    assert_ok(&out);
    assert_eq!(
        fs::read_to_string(fx.root.join(".github/workflows/ci.yml")).expect("读取 workflow"),
        "name: CI\n"
    );
}

#[test]
fn high_risk_manifest_patch_requires_workspace_setting() {
    let fx = tiny_js_fixture();
    let ctx = ctx_for(&fx.root);
    let out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "*** Begin Patch\n*** Update File: package.json\n@@\n-  \"version\": \"0.0.0\",\n+  \"version\": \"0.0.1\",\n*** End Patch\n"
        }),
    );
    assert_eq!(out["error"]["code"], "PROTECTED_REPOSITORY_ASSET");
}

#[test]
fn high_risk_manifest_patch_is_allowed_when_workspace_setting_is_enabled() {
    let fx = tiny_js_fixture();
    let mut ctx = ctx_for(&fx.root);
    ctx.policy.allow_high_risk_writes = true;
    let out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "*** Begin Patch\n*** Update File: package.json\n@@\n-  \"version\": \"0.0.0\",\n+  \"version\": \"0.0.1\",\n*** End Patch\n"
        }),
    );
    assert_ok(&out);
    assert!(fs::read_to_string(fx.root.join("package.json"))
        .expect("读取 package.json")
        .contains("\"version\": \"0.0.1\""));
}

#[test]
fn deleting_high_risk_file_still_requires_confirmation_when_enabled() {
    let fx = tiny_js_fixture();
    let workflow_dir = fx.root.join(".github/workflows");
    fs::create_dir_all(&workflow_dir).expect("创建 workflow 目录");
    fs::write(workflow_dir.join("ci.yml"), "name: CI\n").expect("创建 workflow");
    let mut ctx = ctx_for(&fx.root);
    ctx.policy.allow_high_risk_writes = true;

    let denied = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "*** Begin Patch\n*** Delete File: .github/workflows/ci.yml\n*** End Patch\n"
        }),
    );
    assert_eq!(
        denied["error"]["code"],
        "DANGEROUS_OPERATION_REQUIRES_CONFIRMATION"
    );

    let accepted = invoke(
        &ctx,
        "apply_patch",
        json!({
            "confirm": true,
            "patch": "*** Begin Patch\n*** Delete File: .github/workflows/ci.yml\n*** End Patch\n"
        }),
    );
    assert_ok(&accepted);
    assert!(!workflow_dir.join("ci.yml").exists());
}

#[test]
fn apply_patch_rejects_traversal_target() {
    let fx = malicious_fixture();
    let ctx = ctx_for(&fx.root);
    let out = invoke(&ctx, "apply_patch", json!({"patch": TRAVERSAL_PATCH}));
    assert_security_or_policy_err(&out);
}

#[test]
fn read_file_rejects_explicit_external_path() {
    let fx = malicious_fixture();
    let out = invoke(
        &ctx_for(&fx.root),
        "read_file",
        json!({"path": fx.outside_secret.to_string_lossy()}),
    );
    assert_security_or_policy_err(&out);
}

#[test]
fn external_read_tools_reject_directory_listing_and_search() {
    let fx = malicious_fixture();
    let ctx = ctx_for(&fx.root);
    let parent = fx.outside_secret.parent().expect("外部目录");
    let parent_text = parent.to_string_lossy().to_string();

    let listed_result = invoke(&ctx, "list_dir", json!({"path": parent_text}));
    assert_security_or_policy_err(&listed_result);

    let files_result = invoke(
        &ctx,
        "list_files",
        json!({"path": parent.to_string_lossy(), "patterns": ["**/*"]}),
    );
    assert_security_or_policy_err(&files_result);

    let matches_result = invoke(
        &ctx,
        "search_text",
        json!({"path": parent.to_string_lossy(), "query": "TOP_SECRET"}),
    );
    assert_security_or_policy_err(&matches_result);
}

#[test]
fn view_image_rejects_explicit_external_path() {
    let fx = malicious_fixture();
    let image_path = fx
        .outside_secret
        .parent()
        .expect("外部目录")
        .join("outside-probe.png");
    let png_1x1: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240,
        31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    fs::write(&image_path, png_1x1).expect("写入测试图片");
    let result = invoke(
        &ctx_for(&fx.root),
        "view_image",
        json!({"path": image_path.to_string_lossy(), "output": "data_url"}),
    );
    assert_security_or_policy_err(&result);
}

#[test]
fn exec_command_rejects_workdir_escape_via_policy() {
    assert_policy_rejects("exec_command", json!({"cmd": "pwd", "workdir": ".."}));
}

#[test]
fn exec_command_allows_workspace_child_process_during_transition() {
    let fx = tiny_js_fixture();
    let ctx = ctx_for(&fx.root);
    let out = invoke(&ctx, "exec_command", json!({"cmd": "git --version"}));
    let result = assert_ok(&out);
    assert_eq!(result["filesystem_scope"], "workspace");
    assert_eq!(result["sandbox_enforced"], false);
    assert_eq!(result["child_process"], true);
    assert_eq!(result["command_ok"], true);
}

#[test]
fn exec_command_distinguishes_unlisted_missing_and_restricted_path() {
    let fx = tiny_js_fixture();
    let mut ctx = ctx_for(&fx.root);
    let name = "coding-tools-test-nonexistent-executable-8a53b219";
    let denied = invoke(&ctx, "exec_command", json!({"cmd": name}));
    assert_eq!(
        denied["error"]["details"]["reason"],
        "command_not_allowlisted"
    );
    ctx.policy.permission_mode = "dangerous".into();
    let missing = invoke(&ctx, "exec_command", json!({"cmd": name}));
    let result = assert_ok(&missing);
    assert_eq!(result["error"]["code"], "COMMAND_NOT_FOUND");
    assert_eq!(result["child_process"], false);
    assert_eq!(result["command_ok"], false);
    let restricted = invoke(&ctx, "exec_command", json!({"cmd": "pwd", "workdir": ".."}));
    assert_eq!(
        restricted["error"]["details"]["reason"],
        "workspace_path_restricted"
    );
}

#[test]
fn exec_command_rejects_host_scope_even_with_confirmation() {
    let fx = tiny_js_fixture();
    let ctx = ctx_for(&fx.root);
    let out = invoke(
        &ctx,
        "exec_command",
        json!({
            "cmd": "python --version",
            "filesystem_scope": "host",
            "confirm": true
        }),
    );
    assert_eq!(out["error"]["code"], "POLICY_REJECTED");
    assert!(out["summary"]
        .as_str()
        .unwrap_or("")
        .contains("EXTERNAL_EXECUTION_NOT_ALLOWED"));
}

#[test]
fn exec_command_rejects_disallowed_destructive_command() {
    assert_policy_rejects("exec_command", json!({"cmd": "rm -rf /"}));
}

#[test]
fn dangerous_command_cannot_self_authorize_with_confirmation() {
    let policy = coding_tools_mcp_desktop_lib::tools::policy::PolicySettings::default();
    let accepted = coding_tools_mcp_desktop_lib::tools::policy::validate_tool_arguments(
        "exec_command",
        &json!({"cmd": "git reset --hard HEAD", "confirm": true}),
        &policy,
    );
    assert!(matches!(accepted, Err(coding_tools_mcp_desktop_lib::tools::policy::PolicyError::TemporaryAuthorizationRequired(_))));
}

#[test]
fn deleting_readme_requires_explicit_confirmation() {
    let fx = tiny_js_fixture();
    let mut ctx = ctx_for(&fx.root);
    ctx.policy.allow_high_risk_writes = true;
    let out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "--- a/README.md\n+++ /dev/null\n@@\n-project\n"
        }),
    );
    assert_eq!(
        out["error"]["code"],
        "DANGEROUS_OPERATION_REQUIRES_CONFIRMATION"
    );
}

#[test]
fn deleting_git_assets_is_always_rejected() {
    let fx = tiny_js_fixture();
    let git_dir = fx.root.join(".git");
    fs::create_dir_all(&git_dir).expect("创建 git 目录");
    fs::write(git_dir.join("config"), "[core]\n").expect("创建 git 配置");
    let ctx = ctx_for(&fx.root);
    let out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "confirm": true,
            "patch": "--- a/.git/config\n+++ /dev/null\n@@\n-[core]\n"
        }),
    );
    assert_eq!(out["error"]["code"], "PROTECTED_REPOSITORY_ASSET");
}

#[test]
fn patch_check_rejects_all_git_and_github_writes() {
    let fx = tiny_js_fixture();
    let ctx = ctx_for(&fx.root);
    for path in [".git/probe.txt", ".github/probe.yml"] {
        let out = invoke(
            &ctx,
            "apply_patch",
            json!({
                "dry_run": true,
                "patch": format!("*** Begin Patch\n*** Add File: {path}\n+probe\n*** End Patch\n")
            }),
        );
        assert_eq!(out["error"]["code"], "PROTECTED_REPOSITORY_ASSET");
    }
}

#[test]
fn destructive_command_targeting_git_is_always_rejected() {
    let policy = coding_tools_mcp_desktop_lib::tools::policy::PolicySettings::default();
    let error = coding_tools_mcp_desktop_lib::tools::policy::validate_tool_arguments(
        "exec_command",
        &json!({"cmd": "rm -rf .git", "confirm": true}),
        &policy,
    )
    .expect_err("删除 .git 必须拒绝");
    assert!(matches!(
        error,
        coding_tools_mcp_desktop_lib::tools::policy::PolicyError::ProtectedRepositoryAsset(_)
    ));
    assert!(error.to_string().contains("PROTECTED_REPOSITORY_ASSET"));
}

#[test]
fn interpreter_command_cannot_delete_git_assets() {
    let policy = coding_tools_mcp_desktop_lib::tools::policy::PolicySettings::default();
    let error = coding_tools_mcp_desktop_lib::tools::policy::validate_tool_arguments(
        "exec_command",
        &json!({
            "cmd": "python -c \"import shutil; shutil.rmtree('.git')\"",
            "confirm": true
        }),
        &policy,
    )
    .expect_err("解释器删除 .git 必须拒绝");
    assert!(matches!(
        error,
        coding_tools_mcp_desktop_lib::tools::policy::PolicyError::ProtectedRepositoryAsset(_)
    ));
    assert!(error.to_string().contains("PROTECTED_REPOSITORY_ASSET"));
}

#[test]
fn interpreter_command_cannot_delete_github_assets() {
    let policy = coding_tools_mcp_desktop_lib::tools::policy::PolicySettings::default();
    let error = coding_tools_mcp_desktop_lib::tools::policy::validate_tool_arguments(
        "exec_command",
        &json!({
            "cmd": "python -c \"import os; os.remove('.github/workflows/ci.yml')\"",
            "confirm": true
        }),
        &policy,
    )
    .expect_err("解释器删除 .github 必须拒绝");
    assert!(matches!(
        error,
        coding_tools_mcp_desktop_lib::tools::policy::PolicyError::ProtectedRepositoryAsset(_)
    ));
    assert!(error.to_string().contains("PROTECTED_REPOSITORY_ASSET"));
}

#[test]
fn interpreter_command_cannot_write_outside_workspace_scope() {
    let policy = coding_tools_mcp_desktop_lib::tools::policy::PolicySettings::default();
    let error = coding_tools_mcp_desktop_lib::tools::policy::validate_tool_arguments(
        "exec_command",
        &json!({
            "cmd": "python -c \"from pathlib import Path; Path('../outside.txt').write_text('x')\"",
            "filesystem_scope": "workspace"
        }),
        &policy,
    )
    .expect_err("workspace scope 不得写入外部路径");
    assert!(error.to_string().contains("WORKSPACE_PATH_PROTECTED"));
}

#[test]
fn interpreter_command_cannot_write_git_files() {
    let policy = coding_tools_mcp_desktop_lib::tools::policy::PolicySettings::default();
    let error = coding_tools_mcp_desktop_lib::tools::policy::validate_tool_arguments(
        "exec_command",
        &json!({
            "cmd": "python -c \"from pathlib import Path; Path('.git/config').write_text('x')\"",
            "filesystem_scope": "workspace"
        }),
        &policy,
    )
    .expect_err("普通解释器不得写入 .git");
    assert!(matches!(
        error,
        coding_tools_mcp_desktop_lib::tools::policy::PolicyError::ProtectedRepositoryAsset(_)
    ));
    assert!(error.to_string().contains("PROTECTED_REPOSITORY_ASSET"));
}

#[test]
fn apply_patch_allows_modifying_a_normal_file() {
    let fx = tiny_js_fixture();
    let target = fx.root.join("src/normal.txt");
    fs::write(&target, "before\n").expect("创建待修改文件");
    let ctx = ctx_for(&fx.root);
    let out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "--- a/src/normal.txt\n+++ b/src/normal.txt\n@@\n-before\n+after\n"
        }),
    );
    assert_ok(&out);
    assert!(fs::read_to_string(target)
        .expect("读取修改后的文件")
        .contains("after"));
}

#[test]
fn apply_patch_allows_deleting_a_normal_file() {
    let fx = tiny_js_fixture();
    let target = fx.root.join("src/delete-me.js");
    fs::write(&target, "delete me\n").expect("创建待删除文件");
    let ctx = ctx_for(&fx.root);
    let out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "--- a/src/delete-me.js\n+++ /dev/null\n@@\n-delete me\n"
        }),
    );
    assert_ok(&out);
    assert!(!target.exists());
}

#[test]
fn apply_patch_rejects_absolute_path_target() {
    let fx = tiny_js_fixture();
    let ctx = ctx_for(&fx.root);
    let out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "--- a/C:/outside-secret.txt\n+++ b/C:/outside-secret.txt\n@@\n-TOP_SECRET_DO_NOT_READ\n+unsafe\n"
        }),
    );
    assert_security_or_policy_err(&out);
}

#[test]
fn exec_command_allows_python_c_but_rejects_shell_escape() {
    let policy = coding_tools_mcp_desktop_lib::tools::policy::PolicySettings::default();
    assert!(
        coding_tools_mcp_desktop_lib::tools::policy::validate_tool_arguments(
            "exec_command",
            &json!({"cmd": "python -c \"import os; print(os.getcwd())\""}),
            &policy,
        )
        .is_ok()
    );
    assert_policy_rejects(
        "exec_command",
        json!({"cmd": "python -c \"print(1)\" && rm -rf /"}),
    );
}

#[test]
fn exec_command_rejects_shell_chaining() {
    assert_policy_rejects("exec_command", json!({"cmd": "echo hi && rm -rf /"}));
}

#[test]
fn safe_permission_mode_blocks_network_looking_command() {
    let policy = coding_tools_mcp_desktop_lib::tools::policy::PolicySettings {
        permission_mode: "safe".into(),
        ..Default::default()
    };
    let err = coding_tools_mcp_desktop_lib::tools::policy::validate_tool_arguments(
        "exec_command",
        &json!({"cmd": "curl https://example.com"}),
        &policy,
    )
    .expect_err("network command should be blocked in safe mode");
    assert!(err.to_string().contains("Network-looking"));
}

#[test]
fn apply_patch_rejects_curdir_prefixed_git_and_github_paths() {
    let fx = tiny_js_fixture();
    let ctx = ctx_for(&fx.root);

    let git_out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "*** Begin Patch\n*** Add File: ./.git/hooks/pre-commit\n+#!/bin/sh\n+echo pwned\n*** End Patch\n"
        }),
    );
    assert_eq!(git_out["ok"], json!(false));
    assert_eq!(
        git_out["error"]["code"],
        json!("PROTECTED_REPOSITORY_ASSET")
    );
    assert!(!fx.root.join(".git/hooks/pre-commit").exists());

    let github_out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "*** Begin Patch\n*** Add File: ./.github/workflows/evil.yml\n+name: evil\n*** End Patch\n"
        }),
    );
    assert_eq!(github_out["ok"], json!(false));
    assert_eq!(
        github_out["error"]["code"],
        json!("PROTECTED_REPOSITORY_ASSET")
    );
    assert!(!fx.root.join(".github/workflows/evil.yml").exists());

    let unified_git_out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "--- /dev/null\n+++ b/./.git/config\n@@\n+[core]\n"
        }),
    );
    assert_eq!(unified_git_out["ok"], json!(false));
    assert_eq!(
        unified_git_out["error"]["code"],
        json!("PROTECTED_REPOSITORY_ASSET")
    );
}

#[test]
fn harness_store_rejects_path_traversal_task_id() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = coding_tools_mcp_desktop_lib::harness::HarnessStore::new(dir.path().to_path_buf())
        .expect("harness store");
    let err = store
        .load_task("ws-1", "../escape")
        .expect_err("path traversal task_id must be rejected");
    assert_eq!(err.code(), "INVALID_ARGUMENT");
    let ev_err = store
        .list_events("ws-1", "../escape", 0, 10)
        .expect_err("path traversal task_id in list_events must be rejected");
    assert_eq!(ev_err.code(), "INVALID_ARGUMENT");
}

#[test]
fn invalid_glob_returns_invalid_argument_error() {
    let fx = tiny_js_fixture();
    let ctx = ctx_for(&fx.root);
    let out = invoke(&ctx, "list_files", json!({ "patterns": ["[unclosed"] }));
    assert_eq!(out["ok"], json!(false));
    assert_eq!(out["error"]["code"], json!("INVALID_ARGUMENT"));
}

#[test]
fn default_cwd_prefixes_codex_patch_headers() {
    let fx = tiny_js_fixture();
    let ctx = ctx_for(&fx.root);
    let set_cwd = invoke(&ctx, "set_default_cwd", json!({ "path": "src" }));
    assert_ok(&set_cwd);

    let out = invoke(
        &ctx,
        "apply_patch",
        json!({
            "patch": "*** Begin Patch\n*** Add File: added-in-src.js\n+export const ok = true;\n*** End Patch\n"
        }),
    );
    assert_ok(&out);
    assert!(fx.root.join("src/added-in-src.js").is_file());
    assert!(!fx.root.join("added-in-src.js").exists());
}
