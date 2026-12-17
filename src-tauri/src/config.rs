//! Windows-side configuration only. The webview never supplies a path.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};
use tempfile::NamedTempFile;

const MAX_BYTES: usize = 256 * 1024;
const CONFLICT: &str = "The file changed on disk. Copy any edits you want to keep, then reload.";
static SAVE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigFile {
    Wsl,
    Wslc,
}

impl ConfigFile {
    fn path(self, app: &AppHandle) -> Result<PathBuf, String> {
        match self {
            Self::Wsl => app.path().home_dir().map(|dir| dir.join(".wslconfig")),
            Self::Wslc => app
                .path()
                .local_data_dir()
                .map(|dir| dir.join("wslc").join("settings.yaml")),
        }
        .map_err(|e| e.to_string())
    }
}

#[derive(Serialize)]
pub struct ConfigDocument {
    text: String,
    // A missing file is distinct from a zero-byte file.
    revision: Option<String>,
}

fn revision(raw: &str) -> String {
    format!("{:x}", Sha256::digest(raw.as_bytes()))
}

fn document(raw: Option<&str>) -> ConfigDocument {
    let text = raw.unwrap_or_default();
    ConfigDocument {
        text: text
            .strip_prefix('\u{feff}')
            .unwrap_or(text)
            .replace("\r\n", "\n"),
        revision: raw.map(revision),
    }
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject junctions and other Windows reparse points as well as symlinks.
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

fn check_text(text: &str) -> io::Result<()> {
    if text.len() > MAX_BYTES {
        return Err(io::Error::other("Configuration exceeds 256 KiB."));
    }
    if text.contains('\0') {
        return Err(io::Error::other("Expected UTF-8 text without NUL bytes."));
    }
    Ok(())
}

fn read_raw(path: &Path) -> io::Result<Option<String>> {
    let parent = path.parent().expect("fixed config path has a parent");
    for entry in [parent, path] {
        match fs::symlink_metadata(entry) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
            Ok(meta) if is_link(&meta) => {
                return Err(io::Error::other(
                    "Linked configuration paths are unsupported.",
                ))
            }
            Ok(meta) if entry == path && !meta.is_file() => {
                return Err(io::Error::other("Expected a regular configuration file."))
            }
            Ok(_) => {}
        }
    }
    let mut raw = String::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut raw)?;
    check_text(&raw)?;
    Ok(Some(raw))
}

fn save(path: &Path, expected: Option<&str>, text: &str) -> io::Result<ConfigDocument> {
    check_text(text)?;
    let _guard = SAVE_LOCK
        .lock()
        .map_err(|_| io::Error::other("Configuration lock unavailable."))?;
    let original = read_raw(path)?;
    if original.as_deref().map(revision).as_deref() != expected {
        return Err(io::Error::other(CONFLICT));
    }

    // Textareas expose LF. Retain the original BOM and newline convention.
    let old = original.as_deref().unwrap_or_default();
    let mut raw = text.replace("\r\n", "\n");
    if !old.contains('\n') || old.contains("\r\n") {
        raw = raw.replace('\n', "\r\n");
    }
    if old.starts_with('\u{feff}') {
        raw.insert(0, '\u{feff}');
    }
    check_text(&raw)?;

    let parent = path.parent().expect("fixed config path has a parent");
    fs::create_dir_all(parent)?;
    let mut staged = NamedTempFile::new_in(parent)?;
    staged.write_all(raw.as_bytes())?;
    staged.as_file().sync_all()?;
    // Recheck after staging so edits made while writing aren't silently lost.
    if read_raw(path)? != original {
        return Err(io::Error::other(CONFLICT));
    }
    if original.is_some() {
        staged.persist(path)?;
    } else {
        staged.persist_noclobber(path)?;
    }
    Ok(document(Some(&raw)))
}

#[tauri::command]
pub async fn read_config(app: AppHandle, file: ConfigFile) -> Result<ConfigDocument, String> {
    let path = file.path(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        read_raw(&path).map(|raw| document(raw.as_deref()))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_config(
    app: AppHandle,
    file: ConfigFile,
    revision: Option<String>,
    text: String,
) -> Result<ConfigDocument, String> {
    let path = file.path(&app)?;
    tauri::async_runtime::spawn_blocking(move || save(&path, revision.as_deref(), &text))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn only_accepts_known_file_selectors() {
        for name in ["wsl", "wslc"] {
            assert!(serde_json::from_value::<ConfigFile>(name.into()).is_ok());
        }
        for name in [
            "",
            ".wslconfig",
            "wslc/settings.yaml",
            "../other",
            "C:\\other",
        ] {
            assert!(serde_json::from_value::<ConfigFile>(name.into()).is_err());
        }
    }

    #[test]
    fn missing_files_are_independent_and_created_only_on_save() -> io::Result<()> {
        let root = tempdir()?;
        let ini = root.path().join(".wslconfig");
        let yaml = root.path().join("wslc/settings.yaml");
        assert!(read_raw(&ini)?.is_none());
        assert!(read_raw(&yaml)?.is_none());
        assert_eq!(fs::read_dir(root.path())?.count(), 0);
        let text = "session:\n  cpuCount: 4\n";
        let saved = save(&yaml, None, text)?;
        assert_eq!(saved.text, text);
        assert_eq!(fs::read_to_string(&yaml)?, "session:\r\n  cpuCount: 4\r\n");
        assert!(saved.revision.is_some());
        assert!(!ini.exists());
        save(&ini, None, "[wsl2]\nmemory=4GB")?;
        assert_eq!(
            document(read_raw(&yaml)?.as_deref()).revision,
            saved.revision
        );
        Ok(())
    }

    #[test]
    fn round_trip_keeps_comments_unknown_keys_and_utf8_conventions() -> io::Result<()> {
        let root = tempdir()?;
        for (name, original) in [
            (
                ".wslconfig",
                "\u{feff}# mémoire\r\n[wsl2]\r\nmemory=4GB\r\ncustom=on",
            ),
            (
                "settings.yaml",
                "# mémoire\nsession:\n  memorySize: 4GB # limit\nother: 'yes'\n",
            ),
        ] {
            let path = root.path().join(name);
            fs::write(&path, original)?;
            let loaded = document(read_raw(&path)?.as_deref());
            assert!(!loaded.text.contains(['\r', '\u{feff}']));
            let edited = loaded.text.replace("4GB", "8GB");
            let updated = save(&path, loaded.revision.as_deref(), &edited)?;
            assert_eq!(updated.text, edited);
            assert_ne!(updated.revision, loaded.revision);
            assert_eq!(fs::read_to_string(&path)?, original.replace("4GB", "8GB"));
        }
        assert_eq!(fs::read_dir(root.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn stale_saves_never_replace_external_edits_creations_or_deletions() -> io::Result<()> {
        let root = tempdir()?;
        let path = root.path().join(".wslconfig");
        fs::write(&path, "")?;
        assert_eq!(
            save(&path, None, "new").err().unwrap().to_string(),
            CONFLICT
        );
        let original = revision("");
        fs::write(&path, "# external")?;
        assert!(save(&path, Some(&original), "edit").is_err());
        assert_eq!(fs::read_to_string(&path)?, "# external");
        fs::remove_file(&path)?;
        assert!(save(&path, Some(&original), "edit").is_err());
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn refuses_binary_oversized_and_non_file_targets() -> io::Result<()> {
        let root = tempdir()?;
        let path = root.path().join(".wslconfig");
        assert!(read_raw(root.path()).is_err());
        assert!(save(&path, None, "bad\0text").is_err());
        assert!(save(&path, None, &"x".repeat(MAX_BYTES + 1)).is_err());
        assert!(!path.exists());
        fs::write(&path, [0xff, 0xfe, 0])?;
        assert!(read_raw(&path).is_err());
        assert!(save(&path, None, "text").is_err());
        assert_eq!(fs::read(&path)?, [0xff, 0xfe, 0]);
        Ok(())
    }
}
