# Inspect VHDX storage (unreleased)

Expand **VHDX storage** on the dashboard. The dashboard scans the current user's registered WSL 2 disks when it opens, when the running distro list changes and once per minute while open. Choose **Refresh disks** after large changes. In browser preview, **Load Sample Snapshot** shows an example alert.

Compare **Windows allocated** with **Linux root used**. File length can include sparse regions. Virtual capacity describes how large the disk can grow. If Windows locks the VHDX, the panel shows the Linux root device capacity when available and leaves the VHDX type unknown. Stopped distros still show available Windows measurements. The scan never runs a WSL command or attaches a disk.

**Possible bloat** appears when Windows allocation exceeds live Linux root usage by both **4 GiB or more** and **at least 20% of allocation**. Filesystem and VHDX overhead contribute to the gap. Actual savings can be smaller or zero. The panel skips fixed and differencing disks and asks you to verify an unknown type before considering compaction.

The alert only suggests reviewing sparse mode when the Windows sparse file flag is off. Back up the distro before maintenance. Review Microsoft's [WSL disk space guide](https://learn.microsoft.com/en-us/windows/wsl/disk-space) and [compaction requirements](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/compact-vdisk). WSLPlane never changes sparse settings, shuts down WSL or compacts disks.

## Tauri commands

| Command | Arguments | Returns | Notes |
| --- | --- | --- | --- |
| `inspect_vhdx` | none | `DiskScan` | Reads local WSL 2 disk metadata on Windows. |

## VHDX storage

`DiskScan` contains `disks` and scan-level `warnings`. Each disk has a distro name, a list of warnings and nullable fields for measurements. An inaccessible registration or locked file does not invalidate other results.

```json
{
  "disks": [{
    "distro": "Ubuntu",
    "path": "C:\\WSL\\Ubuntu\\ext4.vhdx",
    "file_bytes": 68719476736,
    "allocated_bytes": 42949672960,
    "sparse": true,
    "virtual_bytes": 1099511627776,
    "kind": "dynamic",
    "warnings": []
  }],
  "warnings": []
}
```

The host enumerates the current user's Lxss registrations and resolves `BasePath` plus `VhdFileName` (default `ext4.vhdx`). Only local drive paths are supported. The scan rejects reparse points and accepts no caller-supplied paths. File length and the sparse attribute come from Windows file metadata. [GetCompressedFileSizeW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getcompressedfilesizew) reports allocation. A read-only [virtual disk query](https://learn.microsoft.com/en-us/windows/win32/api/virtdisk/ns-virtdisk-get_virtual_disk_info) supplies virtual capacity and kind (`dynamic`, `fixed` or `differencing`) when available.

The dashboard matches the exact running distro name. The allocation gap is `max(0, allocated_bytes - root_fs.used_bytes)`. Missing measurements, Linux samples older than 10 seconds and Windows scans older than 70 seconds suppress the comparison. The [storage guide](#inspect-vhdx-storage-unreleased) describes the alert thresholds.
