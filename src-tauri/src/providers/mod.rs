mod targets;
pub mod wsl_distro;

use crate::models::DistroSnapshot;
use std::future::Future;
use std::pin::Pin;
use tokio::process::Command;
use tokio::sync::mpsc;

/// Windows process creation flag preventing a flashing console window when
/// spawning `wsl.exe` from a GUI/tray application.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub enum ProviderEvent {
    DistroSnapshot(Box<DistroSnapshot>),
    DistroStopped { distro: String },
    Error { source: String, message: String },
}

/// Extensible workload provider boundary.
/// v0.1.0 ships `wsl_distro::WslDistroProvider`; v0.2.0 plugs `wslc.rs` beside it
/// without touching `tray.rs`, `watcher.rs`, or the top-level event bus.
pub trait WorkloadProvider: Send + Sync {
    fn id(&self) -> &'static str;

    fn sync_targets<'a>(
        &'a self,
        running_distros: &'a [String],
        tx: mpsc::UnboundedSender<ProviderEvent>,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    fn stop_all<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
}

/// Creates a `wsl.exe` `tokio::process::Command` with `WSL_UTF8=1` and
/// `CREATE_NO_WINDOW` applied on Windows.
pub fn wsl_command() -> Command {
    let mut cmd = Command::new("wsl.exe");
    cmd.env("WSL_UTF8", "1");

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd
}

/// Validates that a distro name contains only safe identifier characters.
pub fn is_valid_distro_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Decodes `wsl.exe --list --running --quiet` stdout, handling both UTF-8
/// (when `WSL_UTF8=1` is honored) and UTF-16LE (Windows default).
pub fn decode_wsl_list_output(bytes: &[u8]) -> Vec<String> {
    if bytes.is_empty() {
        return Vec::new();
    }

    let text = if bytes.starts_with(&[0xFF, 0xFE]) || bytes.contains(&0) {
        let slice = if bytes.starts_with(&[0xFF, 0xFE]) {
            &bytes[2..]
        } else {
            bytes
        };
        let utf16: Vec<u16> = slice
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&utf16)
    } else {
        let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        String::from_utf8_lossy(slice).into_owned()
    };

    text.lines()
        .map(|line| line.trim().trim_matches('\0'))
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_wsl_list() {
        let raw = b"Ubuntu\r\nDebian\n\n";
        assert_eq!(decode_wsl_list_output(raw), vec!["Ubuntu", "Debian"]);
    }

    #[test]
    fn decodes_utf16le_wsl_list_with_and_without_bom() {
        let text = "Ubuntu-24.04\r\nArch\r\n";
        let mut with_bom = vec![0xFFu8, 0xFEu8];
        let mut without_bom = Vec::new();
        for unit in text.encode_utf16() {
            let bytes = unit.to_le_bytes();
            with_bom.extend_from_slice(&bytes);
            without_bom.extend_from_slice(&bytes);
        }

        assert_eq!(
            decode_wsl_list_output(&with_bom),
            vec!["Ubuntu-24.04", "Arch"]
        );
        assert_eq!(
            decode_wsl_list_output(&without_bom),
            vec!["Ubuntu-24.04", "Arch"]
        );
    }

    #[test]
    fn validates_distro_names() {
        assert!(is_valid_distro_name("Ubuntu-24.04"));
        assert!(is_valid_distro_name("docker_desktop"));
        assert!(!is_valid_distro_name(""));
        assert!(!is_valid_distro_name("Ubuntu; rm -rf /"));
        assert!(!is_valid_distro_name("../escape"));
    }
}
