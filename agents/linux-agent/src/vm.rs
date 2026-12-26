use crate::telemetry::{PsiMemory, RootFilesystem, VmMetrics};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;

fn parse_psi(text: &str) -> Option<PsiMemory> {
    let mut psi = PsiMemory::default();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let slot = match fields.next() {
            Some("some") => &mut psi.some_avg10,
            Some("full") => &mut psi.full_avg10,
            _ => continue,
        };
        if let Some(value) = fields.find_map(|s| s.strip_prefix("avg10=")) {
            *slot = Some(value.parse().ok()?);
        }
    }
    (psi.some_avg10.is_some() || psi.full_avg10.is_some()).then_some(psi)
}

pub fn parse_metrics(text: &str, psi: &str, cpu_cores: u32) -> VmMetrics {
    let info: HashMap<_, u64> = text
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            Some((key.trim(), value.split_whitespace().next()?.parse().ok()?))
        })
        .collect();
    let kb = |key: &str| info.get(key).copied().unwrap_or(0);
    VmMetrics {
        cpu_cores,
        mem_total_kb: kb("MemTotal"),
        mem_available_kb: kb("MemAvailable"),
        app_anon_kb: kb("AnonPages"),
        shmem_kb: kb("Shmem"),
        reclaimable_cache_kb: kb("Cached").saturating_sub(kb("Shmem")) + kb("Buffers"),
        slab_reclaimable_kb: kb("SReclaimable"),
        slab_unreclaimable_kb: kb("SUnreclaim"),
        swap_total_kb: kb("SwapTotal"),
        swap_used_kb: kb("SwapTotal").saturating_sub(kb("SwapFree")),
        psi_memory: parse_psi(psi),
    }
}

pub fn metrics() -> io::Result<VmMetrics> {
    // SAFETY: sysconf takes a constant selector and no pointers.
    let cores = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) }.max(1) as u32;
    Ok(parse_metrics(
        &fs::read_to_string("/proc/meminfo")?,
        &fs::read_to_string("/proc/pressure/memory").unwrap_or_default(),
        cores,
    ))
}

fn root_sectors() -> Option<u64> {
    let dev = fs::metadata("/").ok()?.dev();
    let path = format!(
        "/sys/dev/block/{}:{}/size",
        libc::major(dev),
        libc::minor(dev)
    );
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

pub fn usage(blocks: u64, free: u64, size: u64, sectors: Option<u64>) -> Option<RootFilesystem> {
    let total_bytes = blocks.checked_mul(size)?;
    if total_bytes == 0 {
        return None;
    }
    Some(RootFilesystem {
        total_bytes,
        used_bytes: blocks.checked_sub(free)? * size,
        device_bytes: sectors
            .and_then(|n| n.checked_mul(512))
            .filter(|n| *n >= total_bytes),
    })
}

pub fn root_fs() -> Option<RootFilesystem> {
    let mut stat = std::mem::MaybeUninit::uninit();
    // SAFETY: the path is NUL-terminated and statvfs initializes the buffer on success.
    let stat = unsafe {
        if libc::statvfs(c"/".as_ptr(), stat.as_mut_ptr()) != 0 {
            return None;
        }
        stat.assume_init()
    };
    usage(stat.f_blocks, stat.f_bfree, stat.f_frsize, root_sectors())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_missing_psi_and_clamps_underflow() {
        let vm = parse_metrics("Shmem: 100\nCached: 1\nBuffers: 2\nSwapFree: 50", "", 4);
        assert_eq!(vm.reclaimable_cache_kb, 2);
        assert_eq!(vm.swap_used_kb, 0);
        assert_eq!(vm.psi_memory, None);
    }

    #[test]
    fn distinguishes_invalid_and_unavailable_root_measurements() {
        assert_eq!(usage(10, 11, 4096, None), None);
        assert_eq!(usage(0, 0, 4096, None), None);
        assert_eq!(usage(10, 1, 4096, Some(1)).unwrap().device_bytes, None);
        assert_eq!(usage(10, 1, 4096, None).unwrap().used_bytes, 36864);
    }
}
