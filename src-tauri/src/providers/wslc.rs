//! On-demand queries for existing WSL container sessions. An unqualified
//! container command can create the default session, even for a read.
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::time::timeout;

const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
const MAX_LOG: u64 = 128 * 1024;

// A log stream can be truncated safely; structured JSON must remain complete.
async fn read_stream(
    mut pipe: impl AsyncRead + Unpin,
    logs: bool,
    limit: u64,
) -> std::io::Result<Vec<u8>> {
    if !logs {
        return read_output(pipe, limit).await;
    }
    let limit = limit as usize;
    let mut tail = VecDeque::<u8>::with_capacity(limit);
    let mut chunk = [0; 8192];
    let mut truncated = false;
    loop {
        let n = pipe.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        let overflow = (tail.len() + n).saturating_sub(limit);
        truncated |= overflow > 0;
        let remove = overflow.min(tail.len());
        tail.drain(..remove);
        tail.extend(&chunk[overflow - remove..n]);
    }
    let mut bytes = Vec::new();
    if truncated {
        bytes.extend_from_slice(b"[earlier log output truncated]\n");
    }
    bytes.extend(tail);
    Ok(bytes)
}

async fn read_output(pipe: impl AsyncRead + Unpin, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.take(limit + 1).read_to_end(&mut bytes).await?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::other("wslc output exceeded the size limit"));
    }
    Ok(bytes)
}

// WSLCVirtualMachineHost sanitizes each UTF-16 code unit of the session
// display name before passing HostingProcessNameSuffix to Hyper-V.
fn suffix(name: &str) -> String {
    name.encode_utf16()
        .map(|unit| match u8::try_from(unit) {
            Ok(c) if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_') => {
                (c as char).to_ascii_lowercase()
            }
            _ => '_',
        })
        .collect()
}

fn vm_suffix(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let tail = lower
        .strip_suffix(".exe")
        .unwrap_or(&lower)
        .strip_prefix("vmmem")?;
    // Bare vmmem and vmmemWSL cannot establish that a container VM is running.
    (!tail.is_empty() && tail != "wsl" && tail == suffix(tail)).then(|| tail.to_string())
}

fn running_vms() -> Vec<String> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    sys.processes()
        .values()
        .filter_map(|p| vm_suffix(&p.name().to_string_lossy()))
        .collect()
}

fn confirmed(name: &str, vms: &[String]) -> bool {
    let id = suffix(name);
    vms.iter().filter(|vm| **vm == id).count() == 1
}

async fn run(args: &[&str], logs: bool) -> Result<String, String> {
    if let ["--session", session, ..] = args {
        require_vm(session, &running_vms())?;
    }
    let mut cmd = Command::new("wslc.exe");
    #[cfg(windows)]
    cmd.creation_flags(super::CREATE_NO_WINDOW);
    let mut child = cmd
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                "wslc.exe is unavailable. Container support requires WSL 2.9.3 or later.".into()
            }
            _ => format!("Could not start wslc.exe: {e}"),
        })?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (status, out, err) = timeout(Duration::from_secs(20), async {
        tokio::try_join!(
            child.wait(),
            read_stream(stdout, logs, if logs { MAX_LOG } else { MAX_OUTPUT }),
            read_stream(stderr, logs, MAX_LOG)
        )
    })
    .await
    .map_err(|_| "wslc timed out. Refresh to check the current state.")?
    .map_err(|e| e.to_string())?;
    let err = String::from_utf8_lossy(&err);
    if !status.success() {
        return Err(format!(
            "wslc failed ({status}) {}",
            err.trim().chars().take(500).collect::<String>()
        ));
    }
    let mut text = String::from_utf8_lossy(&out).into_owned();
    if logs && !err.is_empty() {
        text.push_str("\n[stderr]\n");
        text.push_str(&err);
    }
    Ok(text)
}

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Unexpected wslc JSON: {e}"))
}

fn rows<T: DeserializeOwned>(text: &str) -> Result<Vec<T>, String> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(parse)
        .collect()
}

fn validate_session(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.starts_with('-') || name.chars().any(char::is_control) {
        return Err("Invalid container session name".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn list_container_sessions() -> Result<Vec<String>, String> {
    if running_vms().is_empty() {
        return Ok(Vec::new());
    }
    // System info enumerates sessions without acquiring a container lease.
    let info = run(&["system", "info", "--format", "json"], false).await?;
    Ok(available_sessions(session_names(&info)?, &running_vms()))
}

fn available_sessions(names: Vec<String>, vms: &[String]) -> Vec<String> {
    let mut counts = HashMap::new();
    for name in &names {
        *counts.entry(suffix(name)).or_insert(0usize) += 1;
    }
    names
        .into_iter()
        .filter(|name| {
            validate_session(name).is_ok() && counts[&suffix(name)] == 1 && confirmed(name, vms)
        })
        .collect()
}

fn require_vm(session: &str, vms: &[String]) -> Result<(), String> {
    if confirmed(session, vms) {
        Ok(())
    } else {
        Err("Container VM not confirmed running. Queries paused.".into())
    }
}

async fn require_active(session: &str) -> Result<(), String> {
    validate_session(session)?;
    // A different session can keep discovery available after the selected one
    // stops. Don't launch even `system info` for a stale selection.
    require_vm(session, &running_vms())?;
    if list_container_sessions()
        .await?
        .iter()
        .any(|name| name == session)
    {
        Ok(())
    } else {
        Err("Session is stopped or ambiguous. Rescan active sessions.".into())
    }
}

fn session_names(info: &str) -> Result<Vec<String>, String> {
    let info: serde_json::Value = parse(info)?;
    let sessions = info
        .pointer("/Server/Sessions")
        .and_then(|s| s.as_array())
        .ok_or("Missing Server.Sessions in wslc output")?;
    Ok(sessions
        .iter()
        .filter_map(|s| s.get("Name")?.as_str())
        .map(String::from)
        .collect())
}

fn scoped_args<'a>(session: &'a str, args: &[&'a str]) -> Result<Vec<&'a str>, String> {
    validate_session(session)?;
    let mut scoped = vec!["--session", session];
    scoped.extend_from_slice(args);
    Ok(scoped)
}

async fn query(session: &str, args: &[&str]) -> Result<String, String> {
    let scoped = scoped_args(session, args)?;
    run(&scoped, args.starts_with(&["container", "logs"])).await
}

#[derive(Deserialize, Serialize)]
pub struct Container {
    #[serde(rename(deserialize = "ID"))]
    id: String,
    #[serde(rename(deserialize = "Names"))]
    name: String,
    #[serde(rename(deserialize = "Image"))]
    image: String,
    #[serde(rename(deserialize = "State"))]
    state: String,
    #[serde(skip_deserializing)]
    stats: Option<Stats>,
}

#[derive(Deserialize, Serialize)]
struct Stats {
    #[serde(rename = "ID", skip_serializing)]
    id: String,
    #[serde(rename(deserialize = "CPUPerc"))]
    cpu: String,
    #[serde(rename(deserialize = "MemUsage"))]
    memory: String,
    #[serde(rename(deserialize = "PIDs"))]
    pids: u64,
}

#[derive(Deserialize, Serialize)]
struct ContainerEvent {
    time: u64,
    id: String,
    #[serde(rename(deserialize = "Action"))]
    action: String,
}

#[derive(Serialize)]
pub struct ContainerSnapshot {
    containers: Vec<Container>,
    events: Vec<ContainerEvent>,
    warnings: Vec<String>,
}

async fn list(session: &str) -> Result<Vec<Container>, String> {
    let text = query(
        session,
        &[
            "container",
            "list",
            "--all",
            "--no-trunc",
            "--format",
            "json",
        ],
    )
    .await?;
    rows(&text)
}

fn snapshot(
    mut containers: Vec<Container>,
    stats: Result<String, String>,
    events: Result<String, String>,
) -> ContainerSnapshot {
    let mut warnings = Vec::new();
    match stats.and_then(|s| rows::<Stats>(&s)) {
        Ok(entries) => {
            let mut by_id: HashMap<_, _> = entries.into_iter().map(|s| (s.id.clone(), s)).collect();
            for container in &mut containers {
                container.stats = by_id.remove(&container.id);
            }
        }
        Err(e) => warnings.push(format!("Stats unavailable. {e}")),
    }
    let events = match events.and_then(|s| rows::<ContainerEvent>(&s)) {
        Ok(entries) => entries.into_iter().rev().take(20).collect(),
        Err(e) => {
            warnings.push(format!("Events unavailable. {e}"));
            Vec::new()
        }
    };
    ContainerSnapshot {
        containers,
        events,
        warnings,
    }
}

#[tauri::command]
pub async fn get_container_snapshot(session: String) -> Result<ContainerSnapshot, String> {
    require_active(&session).await?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let since = now.saturating_sub(300).to_string();
    let until = now.to_string();
    let event_args = [
        "events",
        "--since",
        &since,
        "--until",
        &until,
        "--filter",
        "type=container",
        "--format",
        "json",
    ];
    let (containers, stats, events) = tokio::join!(
        list(&session),
        query(
            &session,
            &["container", "stats", "--no-trunc", "--format", "json"]
        ),
        query(&session, &event_args)
    );
    Ok(snapshot(containers?, stats, events))
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum ContainerAction {
    Logs,
    Start,
    Stop,
    Restart,
}

impl ContainerAction {
    fn arguments(self, id: &str) -> Result<Vec<&str>, String> {
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Expected a full container ID".into());
        }
        Ok(match self {
            Self::Logs => vec!["container", "logs", "--tail", "100", id],
            Self::Start => vec!["container", "start", id],
            Self::Stop => vec!["container", "stop", id],
            Self::Restart => vec!["container", "restart", id],
        })
    }

    fn allowed(self, id: &str, containers: &[Container]) -> bool {
        containers.iter().any(|c| {
            c.id == id
                && match self {
                    Self::Logs => true,
                    Self::Start => matches!(c.state.as_str(), "exited" | "created"),
                    Self::Stop | Self::Restart => c.state == "running",
                }
        })
    }
}

#[tauri::command]
pub async fn container_action(
    session: String,
    id: String,
    action: ContainerAction,
) -> Result<String, String> {
    let args = action.arguments(&id)?;
    require_active(&session).await?;
    let containers = list(&session).await?;
    if !action.allowed(&id, &containers) {
        return Err("Container is unavailable or its state changed. Refresh and try again.".into());
    }
    query(&session, &args).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"{"ID":"abc","Names":"api","Image":"dev/api","State":"running","Command":"ignored"}
{"ID":"def","Names":"job","Image":"dev/job","State":"exited"}"#;

    #[test]
    fn only_targets_named_sessions() {
        let info = r#"{"Server":{"Sessions":[{"Name":"dev box"},{"Name":""},{"Name":"--help"}]}}"#;
        assert_eq!(
            available_sessions(session_names(info).unwrap(), &["dev_box".into()]),
            ["dev box"]
        );
        assert!(session_names("{}").is_err());
        assert!(session_names(r#"{"Server":{"Sessions":[]}}"#)
            .unwrap()
            .is_empty());
        for name in ["", " ", "-v", "bad\nname"] {
            assert!(scoped_args(name, &["events"]).is_err());
        }
        assert_eq!(
            scoped_args("dev box", &["container", "list"]).unwrap(),
            ["--session", "dev box", "container", "list"]
        );
    }

    #[test]
    fn joins_by_id_and_only_returns_display_fields() {
        let stats = r#"{"ID":"gone","CPUPerc":"90%","MemUsage":"4MiB / 1GiB","PIDs":1}
{"ID":"abc","CPUPerc":"3%","MemUsage":"2MiB / 1GiB","PIDs":5}"#;
        let events = (0..25)
            .map(|i| format!(r#"{{"id":"abc","Action":"start","time":{i},"Actor":{{}}}}"#))
            .collect::<Vec<_>>()
            .join("\r\n");
        let snap = snapshot(rows(LIST).unwrap(), Ok(stats.into()), Ok(events));
        let wire = serde_json::to_value(&snap).unwrap();
        assert_eq!(
            wire["containers"][0],
            serde_json::json!({
                "id":"abc", "name":"api", "image":"dev/api", "state":"running",
                "stats":{"cpu":"3%", "memory":"2MiB / 1GiB", "pids":5}
            })
        );
        assert!(snap.containers[1].stats.is_none());
        assert_eq!(snap.events.len(), 20);
        assert_eq!(
            wire["events"][0],
            serde_json::json!({"id":"abc","action":"start","time":24})
        );
        assert!(snap.warnings.is_empty());
    }

    #[test]
    fn distinguishes_empty_output_from_failed_or_malformed_queries() {
        assert!(rows::<Container>("\r\n").unwrap().is_empty());
        assert!(rows::<Container>("{}").is_err());
        let snap = snapshot(
            rows(LIST).unwrap(),
            Ok("bad json".into()),
            Err("timeout".into()),
        );
        assert_eq!(snap.containers.len(), 2);
        assert_eq!(snap.warnings.len(), 2);
        assert!(snap.events.is_empty());
    }

    #[test]
    fn limits_actions_to_current_targets_and_full_ids() {
        use ContainerAction::*;
        let containers = rows(LIST).unwrap();
        assert!(!Stop.allowed("def", &containers));
        assert!(!Logs.allowed("gone", &containers));
        assert!(!Start.allowed("abc", &containers));
        assert!(Restart.allowed("abc", &containers));
        assert!(Start.allowed("def", &containers));
        for id in ["", "--all", "abc", &"g".repeat(64)] {
            assert!(Stop.arguments(id).is_err());
        }
        let id = "a".repeat(64);
        assert_eq!(
            Logs.arguments(&id).unwrap(),
            ["container", "logs", "--tail", "100", &id]
        );
        assert!(parse::<ContainerAction>(r#""remove""#).is_err());
    }

    #[test]
    fn container_only_hosts_work_but_cold_and_ambiguous_sessions_are_not_queried() {
        for name in ["vmmem", "vmmemWSL.exe", "wsl.exe", "wslc.exe"] {
            assert_eq!(vm_suffix(name), None);
        }
        let vms = [vm_suffix("VmmemDev_Box").unwrap()];
        assert!(confirmed("dev box", &vms));
        assert!(!confirmed("dev", &vms));
        assert!(!confirmed("dev box", &[]));
        assert!(available_sessions(vec!["Dev Box".into(), "Dev_Box".into()], &vms).is_empty());
        assert_eq!(
            available_sessions(vec!["Dev Box".into(), "Idle".into()], &vms),
            ["Dev Box"]
        );
        assert!(!confirmed("dev box", &["dev_box".into(), "dev_box".into()]));
    }

    #[test]
    fn remaining_vm_does_not_authorize_discovery_for_a_stopped_selection() {
        let mut vms = vec!["first".into(), "second".into()];
        assert!(require_vm("Second", &vms).is_ok());
        vms.pop();
        assert!(require_vm("Second", &vms).is_err());
        assert!(require_vm("First", &vms).is_ok());
    }

    #[tokio::test]
    async fn oversized_logs_keep_the_tail_but_json_fails_closed() {
        let mut input = vec![b'x'; 20000];
        input.extend_from_slice(b"latest");
        assert_eq!(
            read_stream(input.as_slice(), true, 6).await.unwrap(),
            b"[earlier log output truncated]\nlatest"
        );
        assert!(read_stream(input.as_slice(), false, 6).await.is_err());
        assert_eq!(
            read_stream(&b"latest"[..], true, 6).await.unwrap(),
            b"latest"
        );
    }

    #[tokio::test]
    async fn bounds_output() {
        assert!(read_output(&b"1234"[..], 3).await.is_err());
        assert_eq!(read_output(&b"123"[..], 3).await.unwrap(), b"123");
    }
}
