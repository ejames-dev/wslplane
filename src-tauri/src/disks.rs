//! Passive, read-only inspection of registered WSL 2 disks. No caller-supplied paths.
use serde::Serialize;
use std::fs;
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    GetLastError, SetLastError, ERROR_SHARING_VIOLATION, ERROR_SUCCESS,
};
use windows_sys::Win32::Storage::{FileSystem::*, Vhd::*};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

#[derive(Default, Serialize)]
struct Disk {
    distro: String,
    path: Option<PathBuf>,
    file_bytes: Option<u64>,
    allocated_bytes: Option<u64>,
    sparse: Option<bool>,
    virtual_bytes: Option<u64>,
    kind: Option<&'static str>,
    warnings: Vec<String>,
}

#[derive(Default, Serialize)]
pub struct Scan {
    disks: Vec<Disk>,
    warnings: Vec<String>,
}

fn disk_path(base: &Path, filename: &str) -> io::Result<PathBuf> {
    let mut parts = base.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(io::Error::other("Missing Windows drive"));
    };
    let drive = match prefix.kind() {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
        _ => return Err(io::Error::other("Network and device paths are unsupported")),
    };
    if parts.next() != Some(Component::RootDir)
        || parts.any(|part| !matches!(part, Component::Normal(s) if !s.to_string_lossy().contains([':', '\0'])))
        || filename.contains(['/', '\\', ':', '\0'])
        || !filename.to_ascii_lowercase().ends_with(".vhdx")
    {
        return Err(io::Error::other("Invalid VHDX registration"));
    }
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: root is a NUL-terminated UTF-16 drive root.
    if !matches!(
        unsafe { GetDriveTypeW(root.as_ptr()) },
        DRIVE_FIXED | DRIVE_REMOVABLE
    ) {
        return Err(io::Error::other("Only local drives are inspected"));
    }
    Ok(base.join(filename))
}

fn allocation(path: &[u16]) -> io::Result<u64> {
    let mut high = 0;
    // SAFETY: callers supply a terminated path and high is writable. The low
    // word may legitimately be 0xffffffff, so disambiguate using last error.
    let low = unsafe {
        SetLastError(ERROR_SUCCESS);
        let low = GetCompressedFileSizeW(path.as_ptr(), &mut high);
        if low == INVALID_FILE_SIZE && GetLastError() != ERROR_SUCCESS {
            return Err(io::Error::last_os_error());
        }
        low
    };
    Ok((u64::from(high) << 32) | u64::from(low))
}

fn open_info(path: &[u16]) -> io::Result<OwnedHandle> {
    let storage = VIRTUAL_STORAGE_TYPE {
        DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_VHDX,
        VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT,
    };
    let params = OPEN_VIRTUAL_DISK_PARAMETERS {
        Version: OPEN_VIRTUAL_DISK_VERSION_2,
        Anonymous: OPEN_VIRTUAL_DISK_PARAMETERS_0 {
            Version2: OPEN_VIRTUAL_DISK_PARAMETERS_0_1 {
                GetInfoOnly: 1,
                ReadOnly: 1,
                ..Default::default()
            },
        },
    };
    let mut handle = null_mut();
    // SAFETY: version matches the initialized union member. The metadata-only
    // handle is owned by the caller on success. Never attach or follow parents.
    unsafe {
        let result = OpenVirtualDisk(
            &storage,
            path.as_ptr(),
            VIRTUAL_DISK_ACCESS_NONE,
            OPEN_VIRTUAL_DISK_FLAG_NO_PARENTS,
            &params,
            &mut handle,
        );
        if result != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
        Ok(OwnedHandle::from_raw_handle(handle))
    }
}

fn info(
    handle: &OwnedHandle,
    version: GET_VIRTUAL_DISK_INFO_VERSION,
) -> io::Result<GET_VIRTUAL_DISK_INFO> {
    let mut data = GET_VIRTUAL_DISK_INFO {
        Version: version,
        ..Default::default()
    };
    let mut size = size_of::<GET_VIRTUAL_DISK_INFO>() as u32;
    // SAFETY: data and size describe a writable fixed-size query buffer.
    let result = unsafe {
        GetVirtualDiskInformation(handle.as_raw_handle(), &mut size, &mut data, null_mut())
    };
    if result != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    Ok(data)
}

fn measure(disk: &mut Disk, path: &Path) -> io::Result<()> {
    // Reject reparse points before traversing them, including links to WSL shares.
    let mut current = PathBuf::new();
    for part in path.components() {
        current.push(part);
        if !matches!(part, Component::Normal(_)) {
            continue;
        }
        let metadata = fs::symlink_metadata(&current)?;
        let attrs = metadata.file_attributes();
        if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("Linked disk paths are unsupported"));
        }
        if current == path {
            if !metadata.is_file() {
                return Err(io::Error::other("Expected a VHDX file"));
            }
            disk.file_bytes = Some(metadata.len());
            disk.sparse = Some(attrs & FILE_ATTRIBUTE_SPARSE_FILE != 0);
        }
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    match allocation(&wide) {
        Ok(bytes) => disk.allocated_bytes = Some(bytes),
        Err(err) => disk.warnings.push(format!("Allocation unavailable. {err}")),
    }
    let handle = open_info(&wide).map_err(|e| {
        if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) {
            io::Error::other(
                "Windows cannot read the VHDX type and capacity while the file is in use.",
            )
        } else {
            io::Error::other(format!("VHDX metadata unavailable. {e}"))
        }
    })?;
    let size = info(&handle, GET_VIRTUAL_DISK_INFO_SIZE)?;
    // SAFETY: each union field is selected by the corresponding successful query.
    disk.virtual_bytes = Some(unsafe { size.Anonymous.Size.VirtualSize });
    let subtype = info(&handle, GET_VIRTUAL_DISK_INFO_PROVIDER_SUBTYPE)?;
    disk.kind = match unsafe { subtype.Anonymous.ProviderSubtype } {
        2 => Some("fixed"),
        3 => Some("dynamic"),
        4 => Some("differencing"),
        _ => None,
    };
    Ok(())
}

fn registered_path(key: &RegKey) -> io::Result<PathBuf> {
    let base: String = key.get_value("BasePath")?;
    let name: String = match key.get_value("VhdFileName") {
        Err(e) if e.kind() == io::ErrorKind::NotFound => "ext4.vhdx".into(),
        result => result?,
    };
    disk_path(Path::new(&base), &name)
}

fn scan() -> io::Result<Scan> {
    let root = match RegKey::predef(HKEY_CURRENT_USER).open_subkey(LXSS) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Scan::default()),
        result => result?,
    };
    let mut report = Scan::default();
    for entry in root.enum_keys() {
        let key = match entry.and_then(|name| root.open_subkey(name)) {
            Ok(key) => key,
            Err(e) => {
                report
                    .warnings
                    .push(format!("Unable to read a registration. {e}"));
                continue;
            }
        };
        // Lxss can also contain keys unrelated to distro registrations.
        let Ok(distro) = key.get_value::<String, _>("DistributionName") else {
            continue;
        };
        if !matches!(key.get_value::<u32, _>("Version"), Ok(2)) {
            continue;
        }
        let mut disk = Disk {
            distro,
            ..Default::default()
        };
        let result = registered_path(&key).and_then(|path| {
            disk.path = Some(path.clone());
            measure(&mut disk, &path)
        });
        if let Err(err) = result {
            disk.warnings.push(err.to_string());
        }
        report.disks.push(disk);
    }
    report.disks.sort_by(|a, b| a.distro.cmp(&b.distro));
    Ok(report)
}

#[tauri::command]
pub async fn inspect_vhdx() -> Result<Scan, String> {
    tauri::async_runtime::spawn_blocking(scan)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Cannot inspect WSL registrations. {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_local_and_verbatim_drive_paths_with_custom_names() {
        for base in [r"C:\WSL\Ubuntu", r"\\?\C:\WSL\Ubuntu"] {
            let root = Path::new(base);
            for name in ["ext4.vhdx", "Imported disk.VHDX"] {
                assert_eq!(disk_path(root, name).unwrap(), root.join(name));
            }
        }
    }

    #[test]
    fn rejects_shares_devices_traversal_and_streams() {
        for base in [
            r"\\wsl.localhost\Ubuntu",
            r"\\?\UNC\host\share",
            r"\\.\PhysicalDrive0",
            r"C:relative",
            r"C:\WSL\..\other",
            r"C:\WSL:stream",
            "C:\\bad\0path",
        ] {
            assert!(disk_path(Path::new(base), "ext4.vhdx").is_err(), "{base}");
        }
        for name in [
            r"..\ext4.vhdx",
            "/disk.vhdx",
            "ext4.vhdx:alt.vhdx",
            "disk.img",
            "a\0.vhdx",
        ] {
            assert!(disk_path(Path::new(r"C:\WSL"), name).is_err(), "{name}");
        }
    }

    #[test]
    fn preserves_file_measurements_if_vhdx_metadata_cannot_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = disk_path(dir.path(), "ext4.vhdx").unwrap();
        let mut disk = Disk::default();
        assert!(measure(&mut disk, &path).is_err());
        assert!(!path.exists());
        assert_eq!(disk.allocated_bytes, None);
        let content = vec![7_u8; 65536];
        fs::write(&path, &content).unwrap();
        assert!(measure(&mut disk, &path).is_err());
        assert_eq!(disk.file_bytes, Some(65536));
        assert_eq!(disk.sparse, Some(false));
        assert!(disk.allocated_bytes.unwrap() > 0);
        assert_eq!(disk.virtual_bytes, None);
        assert_eq!(disk.kind, None);
        assert_eq!(fs::read(path).unwrap(), content);
    }

    #[test]
    #[ignore = "requires diskpart and fsutil on a disposable Windows runner"]
    fn native_dynamic_locked_and_sparse_fixtures() {
        use std::os::windows::fs::OpenOptionsExt;
        use std::process::Command;
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("test.vhdx");
        let script = dir.path().join("create.txt");
        // Create only this temporary file. Never select, mount or format a disk.
        fs::write(
            &script,
            format!(
                "create vdisk file=\"{}\" maximum=128 type=expandable\r\nexit\r\n",
                image.display()
            ),
        )
        .unwrap();
        assert!(Command::new("diskpart.exe")
            .arg("/s")
            .arg(script)
            .status()
            .unwrap()
            .success());
        let mut disk = Disk::default();
        measure(&mut disk, &image).unwrap();
        assert_eq!(disk.kind, Some("dynamic"));
        assert_eq!(disk.virtual_bytes, Some(128 << 20));
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&image)
            .unwrap();
        let mut locked = Disk::default();
        assert!(measure(&mut locked, &image).is_err());
        assert_eq!(locked.file_bytes, disk.file_bytes);
        assert_eq!(locked.allocated_bytes, disk.allocated_bytes);
        assert!(locked.kind.is_none() && locked.virtual_bytes.is_none());

        let sparse = dir.path().join("sparse.vhdx");
        let file = fs::File::create(&sparse).unwrap();
        assert!(Command::new("fsutil.exe")
            .args(["sparse", "setflag"])
            .arg(&sparse)
            .status()
            .unwrap()
            .success());
        file.set_len(32 << 20).unwrap();
        drop(file);
        let mut disk = Disk::default();
        assert!(measure(&mut disk, &sparse).is_err()); // not a valid VHDX
        assert_eq!(disk.sparse, Some(true));
        assert_eq!(disk.file_bytes, Some(32 << 20));
        assert!(disk.allocated_bytes.unwrap() < disk.file_bytes.unwrap());
    }

    #[test]
    #[ignore = "reads current user's WSL registration and file metadata"]
    fn inspect_local_registrations() {
        let report = scan().unwrap();
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }
}
