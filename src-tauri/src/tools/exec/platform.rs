use std::io;
use std::path::Path;
use std::process::Stdio;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use tokio::process::Command;

#[cfg(unix)]
pub(super) struct PtyStdio {
    pub stdin: Stdio,
    pub stdout: Stdio,
    pub stderr: Stdio,
    pub reader: tokio::fs::File,
    pub writer: tokio::fs::File,
}

#[cfg(unix)]
pub(super) fn create_pty_stdio() -> io::Result<PtyStdio> {
    use std::ffi::CStr;
    use std::fs::File;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    // SAFETY: each returned descriptor is immediately placed in an OwnedFd.
    let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) };
    if master_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let master = unsafe { OwnedFd::from_raw_fd(master_fd) };
    if unsafe { libc::grantpt(master.as_raw_fd()) } != 0
        || unsafe { libc::unlockpt(master.as_raw_fd()) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    let name_ptr = unsafe { libc::ptsname(master.as_raw_fd()) };
    if name_ptr.is_null() {
        return Err(io::Error::last_os_error());
    }
    let name = unsafe { CStr::from_ptr(name_ptr) };
    let slave_fd = unsafe { libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY) };
    if slave_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let slave = unsafe { OwnedFd::from_raw_fd(slave_fd) };
    let size = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    if unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &size) } != 0 {
        return Err(io::Error::last_os_error());
    }

    let master_reader = File::from(master.try_clone()?);
    let master_writer = File::from(master);
    let slave_stdin = File::from(slave.try_clone()?);
    let slave_stdout = File::from(slave.try_clone()?);
    let slave_stderr = File::from(slave);
    Ok(PtyStdio {
        stdin: Stdio::from(slave_stdin),
        stdout: Stdio::from(slave_stdout),
        stderr: Stdio::from(slave_stderr),
        reader: tokio::fs::File::from_std(master_reader),
        writer: tokio::fs::File::from_std(master_writer),
    })
}

#[cfg(unix)]
pub(super) fn attach_controlling_terminal(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: only async-signal-safe libc calls are made between fork and exec.
    unsafe {
        command.as_std_mut().pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::ioctl(libc::STDIN_FILENO, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

pub(super) fn native_shell_command(script: &str, persistent: bool) -> Command {
    #[cfg(unix)]
    {
        let shell = std::env::var_os("SHELL")
            .filter(|s| Path::new(s).is_absolute() && Path::new(s).is_file())
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    "/bin/zsh".into()
                } else {
                    "/bin/bash".into()
                }
            });
        let mut command = Command::new(shell);
        if persistent {
            command.args(["-l", "-i"]);
        } else {
            command.args(["-l", "-i", "-c", script]);
        }
        command
    }
    #[cfg(windows)]
    {
        let shell = which::which("pwsh")
            .or_else(|_| which::which("powershell"))
            .unwrap_or_else(|_| "powershell.exe".into());
        let mut command = Command::new(shell);
        if persistent {
            command.args(["-NoLogo", "-NoExit", "-Command", "-"]);
        } else {
            command.args(["-NoLogo", "-Command", script]);
        }
        command.creation_flags(windows_hidden_creation_flags());
        command
    }
}

#[cfg(windows)]
pub(super) fn windows_hidden_creation_flags() -> u32 {
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
}

pub(super) fn command_for_program(program: &str, args: &[String]) -> Command {
    #[cfg(windows)]
    {
        let extension = Path::new(program)
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some("bat") | Some("cmd") => {
                let mut command = Command::new("cmd.exe");
                command.args(["/d", "/s", "/c"]);
                command
                    .as_std_mut()
                    .raw_arg(windows_batch_command_line(program, args));
                command.creation_flags(windows_hidden_creation_flags());
                return command;
            }
            Some("ps1") => {
                let shell = which::which("pwsh")
                    .or_else(|_| which::which("powershell"))
                    .unwrap_or_else(|_| std::path::PathBuf::from("powershell.exe"));
                let mut command = Command::new(shell);
                command
                    .args([
                        "-NoLogo",
                        "-NoProfile",
                        "-NonInteractive",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-File",
                        windows_command_path(program).as_str(),
                    ])
                    .args(args);
                command.creation_flags(windows_hidden_creation_flags());
                return command;
            }
            _ => {}
        }
    }

    let mut command = Command::new(program);
    command.args(args);
    #[cfg(windows)]
    command.creation_flags(windows_hidden_creation_flags());
    command
}

#[cfg(windows)]
pub(super) fn windows_batch_command_line(program: &str, args: &[String]) -> String {
    let mut command_line = String::from("call ");
    command_line.push_str(&windows_batch_token(&windows_command_path(program)));
    for arg in args {
        command_line.push(' ');
        command_line.push_str(&windows_batch_token(arg));
    }
    command_line
}

#[cfg(windows)]
fn windows_batch_token(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

pub(super) fn platform_command_path(path: &Path) -> std::path::PathBuf {
    #[cfg(windows)]
    {
        std::path::PathBuf::from(windows_command_path(&path.to_string_lossy()))
    }
    #[cfg(not(windows))]
    path.to_path_buf()
}

#[cfg(windows)]
fn windows_command_path(path: &str) -> String {
    path.strip_prefix("\\\\?\\").unwrap_or(path).to_string()
}

#[cfg(test)]
mod native_shell_tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn native_shell_uses_login_interactive_profile_for_one_shot_commands() {
        let command = native_shell_command("printf native-shell-ok", false);
        let args = command
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(args, ["-l", "-i", "-c", "printf native-shell-ok"]);
    }

    #[cfg(unix)]
    #[test]
    fn native_shell_keeps_a_persistent_interactive_process_when_requested() {
        let command = native_shell_command("ignored initial command", true);
        let args = command
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(args, ["-l", "-i"]);
    }
}
