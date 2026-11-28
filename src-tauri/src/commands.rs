use crate::models::{ActionResult, KillSignal, TelemetrySnapshot};
use crate::providers::{is_valid_distro_name, wsl_command};
use crate::state::SharedState;
use serde::Serialize;
use std::process::Stdio;
use tauri::State;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CommandError {
    #[error("Invalid distro name: {0}")]
    InvalidDistro(String),
    #[error("Distro '{0}' is not currently running (refusing to wake a stopped VM)")]
    DistroNotRunning(String),
    #[error("Refusing to target protected PID {0}")]
    ProtectedPid(u32),
    #[error("Renice priority {0} out of valid range (-20..=19)")]
    InvalidPriority(i32),
    #[error("Invalid drop_caches level {0}; only 1 (page cache) or 3 (all caches) is allowed")]
    InvalidDropLevel(u8),
    #[error("Failed to execute wsl.exe: {0}")]
    ExecutionFailed(String),
}

impl Serialize for CommandError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

async fn ensure_running_distro(state: &SharedState, distro: &str) -> Result<(), CommandError> {
    if !is_valid_distro_name(distro) {
        return Err(CommandError::InvalidDistro(distro.to_string()));
    }

    let guard = state.inner.read().await;
    if !guard.host.wsl_running || !guard.host.running_distros.iter().any(|d| d == distro) {
        return Err(CommandError::DistroNotRunning(distro.to_string()));
    }
    Ok(())
}

fn validate_pid(pid: u32) -> Result<(), CommandError> {
    if pid <= 1 {
        return Err(CommandError::ProtectedPid(pid));
    }
    Ok(())
}

fn validate_priority(priority: i32) -> Result<(), CommandError> {
    if !(-20..=19).contains(&priority) {
        return Err(CommandError::InvalidPriority(priority));
    }
    Ok(())
}

fn validate_drop_level(level: u8) -> Result<(), CommandError> {
    if level != 1 && level != 3 {
        return Err(CommandError::InvalidDropLevel(level));
    }
    Ok(())
}

#[tauri::command]
pub async fn get_telemetry_state(
    state: State<'_, SharedState>,
) -> Result<TelemetrySnapshot, CommandError> {
    let guard = state.inner.read().await;
    Ok(guard.snapshot())
}

#[tauri::command]
pub async fn kill_process(
    state: State<'_, SharedState>,
    distro: String,
    pid: u32,
    signal: KillSignal,
) -> Result<ActionResult, CommandError> {
    ensure_running_distro(&state, &distro).await?;
    validate_pid(pid)?;

    let output = wsl_command()
        .args([
            "-d",
            &distro,
            "-u",
            "root",
            "--",
            "kill",
            signal.as_kill_flag(),
            &pid.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| CommandError::ExecutionFailed(e.to_string()))?;

    if output.status.success() {
        Ok(ActionResult {
            ok: true,
            message: format!("Sent {} to PID {} in {}", signal.label(), pid, distro),
        })
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(CommandError::ExecutionFailed(if stderr.is_empty() {
            format!("kill exited with {}", output.status)
        } else {
            stderr
        }))
    }
}

#[tauri::command]
pub async fn renice_process(
    state: State<'_, SharedState>,
    distro: String,
    pid: u32,
    priority: i32,
) -> Result<ActionResult, CommandError> {
    ensure_running_distro(&state, &distro).await?;
    validate_pid(pid)?;
    validate_priority(priority)?;

    let output = wsl_command()
        .args([
            "-d",
            &distro,
            "-u",
            "root",
            "--",
            "renice",
            "-n",
            &priority.to_string(),
            "-p",
            &pid.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| CommandError::ExecutionFailed(e.to_string()))?;

    if output.status.success() {
        Ok(ActionResult {
            ok: true,
            message: format!("Reniced PID {} in {} to priority {}", pid, distro, priority),
        })
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(CommandError::ExecutionFailed(if stderr.is_empty() {
            format!("renice exited with {}", output.status)
        } else {
            stderr
        }))
    }
}

#[tauri::command]
pub async fn drop_caches(
    state: State<'_, SharedState>,
    distro: String,
    level: u8,
) -> Result<ActionResult, CommandError> {
    ensure_running_distro(&state, &distro).await?;
    execute_drop_caches(&distro, level).await
}

pub async fn execute_drop_caches(distro: &str, level: u8) -> Result<ActionResult, CommandError> {
    if !is_valid_distro_name(distro) {
        return Err(CommandError::InvalidDistro(distro.to_string()));
    }
    validate_drop_level(level)?;

    let level_str = level.to_string();
    let output = wsl_command()
        .args([
            "-d",
            distro,
            "-u",
            "root",
            "--",
            "sh",
            "-c",
            "sync && printf '%s\n' \"$1\" > /proc/sys/vm/drop_caches",
            "_",
            &level_str,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| CommandError::ExecutionFailed(e.to_string()))?;

    if output.status.success() {
        let mode = if level == 1 {
            "page cache (1)"
        } else {
            "page cache, dentries, and inodes (3)"
        };
        Ok(ActionResult {
            ok: true,
            message: format!("Dropped {mode} via {distro}"),
        })
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(CommandError::ExecutionFailed(if stderr.is_empty() {
            format!("drop_caches exited with {}", output.status)
        } else {
            stderr
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_command_inputs() {
        assert!(validate_pid(0).is_err());
        assert!(validate_pid(1).is_err());
        assert!(validate_pid(2).is_ok());

        assert!(validate_priority(-21).is_err());
        assert!(validate_priority(-20).is_ok());
        assert!(validate_priority(19).is_ok());
        assert!(validate_priority(20).is_err());

        assert!(validate_drop_level(1).is_ok());
        assert!(validate_drop_level(3).is_ok());
        assert!(validate_drop_level(2).is_err());
        assert!(validate_drop_level(0).is_err());
    }
}
