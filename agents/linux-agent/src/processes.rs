use crate::telemetry::{CgroupSummary, MemSource, Process};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

struct Stat<'a> {
    name: &'a str,
    ppid: u32,
    ticks: u64,
    start: u64,
}

fn stat(text: &str) -> Option<Stat<'_>> {
    // comm can itself contain whitespace and parentheses.
    let (_, rest) = text.split_once('(')?;
    let (name, tail) = rest.rsplit_once(')')?;
    let mut fields = tail.split_whitespace();
    let ppid = fields.nth(1)?.parse().ok()?; // field 4
    let user: u64 = fields.nth(9)?.parse().ok()?; // 14
    let system = fields.next()?.parse().ok()?; // 15
    let start = fields.nth(6)?.parse().ok()?; // 22
    Some(Stat {
        name,
        ppid,
        ticks: user.checked_add(system)?,
        start,
    })
}

fn cgroup(text: &str) -> &str {
    let mut fallback = "/";
    for line in text.lines() {
        let mut parts = line.trim().splitn(3, ':');
        if let (Some(id), Some(_), Some(path)) = (parts.next(), parts.next(), parts.next()) {
            if id == "0" {
                return if path.is_empty() { "/" } else { path };
            }
            if fallback == "/" && !path.is_empty() {
                fallback = path;
            }
        }
    }
    fallback
}

fn cmdline(raw: &[u8], fallback: &str) -> String {
    if raw.is_empty() {
        return fallback.into();
    }
    let mut result = String::new();
    for arg in raw.split(|b| *b == 0).filter(|arg| !arg.is_empty()) {
        if !result.is_empty() {
            result.push(' ');
        }
        result.push_str(&String::from_utf8_lossy(arg));
        if result.len() >= 256 && result.chars().count() >= 256 {
            break;
        }
    }
    result.chars().take(256).collect()
}

fn gpu_active(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir.join("fd")) else {
        return false;
    };
    entries
        .flatten()
        .filter_map(|fd| fs::read_link(fd.path()).ok())
        .any(|target| {
            let bytes = target.as_os_str().as_encoded_bytes();
            bytes.starts_with(b"/dev/dxg") || bytes.starts_with(b"/dev/nvidia")
        })
}

struct Memory {
    kb: u64,
    source: MemSource,
    dirty: Option<u64>,
    swap: Option<u64>,
}

fn memory(
    rollup: io::Result<String>,
    statm: impl FnOnce() -> Option<String>,
    page_kb: u64,
) -> Option<Memory> {
    let text = match rollup {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            let rss: u64 = statm()?.split_whitespace().nth(1)?.parse().ok()?;
            return (rss > 0).then_some(Memory {
                kb: rss.checked_mul(page_kb)?,
                source: MemSource::RssFallback,
                dirty: None,
                swap: None,
            });
        }
        Err(_) => return None, // process exited or has no address space
    };
    let mut pss = None;
    let mut dirty = 0;
    let mut swap = 0;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("Pss:") => pss = Some(fields.next()?.parse().ok()?),
            Some("Private_Dirty:") => dirty = fields.next()?.parse().ok()?,
            Some("SwapPss:") => swap = fields.next()?.parse().ok()?,
            _ => (),
        }
    }
    Some(Memory {
        kb: pss?,
        source: MemSource::Pss,
        dirty: Some(dirty),
        swap: Some(swap),
    })
}

// Start time distinguishes newly reused PIDs from the previous sample.
type Ticks = HashMap<(u32, u64), u64>;

pub struct Sampler {
    previous: Ticks,
    hz: f64,
    page_kb: u64,
}

impl Sampler {
    pub fn new() -> Self {
        // SAFETY: these sysconf selectors take no pointers.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        Self {
            previous: Ticks::new(),
            hz: hz.max(1) as f64,
            page_kb: page.max(1024) as u64 / 1024,
        }
    }

    fn read_process(
        &self,
        dir: &Path,
        pid: u32,
        dt: Duration,
        next: &mut Ticks,
    ) -> Option<Process> {
        let raw = fs::read(dir.join("stat")).ok()?;
        let text = String::from_utf8_lossy(&raw);
        let info = stat(&text)?;
        let mem = memory(
            fs::read_to_string(dir.join("smaps_rollup")),
            || fs::read_to_string(dir.join("statm")).ok(),
            self.page_kb,
        )?;
        let key = (pid, info.start);
        next.insert(key, info.ticks);
        let cpu_pct = self
            .previous
            .get(&key)
            .filter(|_| !dt.is_zero())
            .map(|prev| {
                let delta = info.ticks.saturating_sub(*prev);
                round(delta as f64 / self.hz / dt.as_secs_f64() * 100.0)
            });
        // Only a short label goes on the wire; do not allocate an entire
        // process's potentially multi-megabyte argv on every tick.
        let mut argv = Vec::new();
        if let Ok(file) = fs::File::open(dir.join("cmdline")) {
            let _ = file.take(4096).read_to_end(&mut argv);
        }
        Some(Process {
            pid,
            ppid: info.ppid,
            name: info.name.into(),
            cmdline: cmdline(&argv, info.name),
            cgroup: cgroup(&fs::read_to_string(dir.join("cgroup")).unwrap_or_default()).into(),
            mem_kb: mem.kb,
            mem_source: mem.source,
            private_dirty_kb: mem.dirty,
            swap_pss_kb: mem.swap,
            cpu_pct,
            gpu_active: gpu_active(dir),
        })
    }

    pub fn sample(
        &mut self,
        root: &Path,
        dt: Duration,
        top: usize,
    ) -> (Vec<Process>, Vec<CgroupSummary>) {
        let mut next = Ticks::new();
        let mut groups = HashMap::new();
        let mut procs = Vec::new();
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let Ok(pid) = entry.file_name().to_string_lossy().parse() else {
                    continue;
                };
                let Some(p) = self.read_process(&entry.path(), pid, dt, &mut next) else {
                    continue;
                };
                let group = groups
                    .entry(p.cgroup.clone())
                    .or_insert_with(|| CgroupSummary {
                        path: p.cgroup.clone(),
                        proc_count: 0,
                        mem_kb: 0,
                        cpu_pct: 0.0,
                        gpu_active: false,
                    });
                group.proc_count += 1;
                group.mem_kb += p.mem_kb;
                group.cpu_pct += p.cpu_pct.unwrap_or_default();
                group.gpu_active |= p.gpu_active;
                procs.push(p);
            }
        }
        self.previous = next;
        procs.sort_by_key(|p| std::cmp::Reverse(p.mem_kb));
        if top > 0 {
            procs.truncate(top);
        }
        let mut groups: Vec<_> = groups.into_values().collect();
        for g in &mut groups {
            g.cpu_pct = round(g.cpu_pct);
        }
        groups.sort_by(|a, b| b.mem_kb.cmp(&a.mem_kb).then(a.path.cmp(&b.path)));
        (procs, groups)
    }
}

fn round(value: f64) -> f64 {
    (value * 100.0).round_ties_even() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{vm, Snapshot};
    use std::os::unix::fs::symlink;

    #[test]
    fn falls_back_to_rss_only_on_permission_errors() {
        let m = memory(
            Err(io::ErrorKind::PermissionDenied.into()),
            || Some("1024 512".into()),
            4,
        )
        .unwrap();
        assert_eq!(
            (m.kb, m.source, m.dirty, m.swap),
            (2048, MemSource::RssFallback, None, None)
        );
        assert!(memory(Err(io::ErrorKind::NotFound.into()), || panic!(), 4).is_none());
        assert!(memory(Ok("Rss: 1 kB".into()), || panic!(), 4).is_none());
        assert!(stat("42 (broken) S 1").is_none());
        assert_eq!(cmdline(&[0xff; 512], ""), "�".repeat(256));
        assert_eq!(cgroup("12:memory:/legacy"), "/legacy");
    }

    #[test]
    fn matches_python_fixture_and_aggregates_before_top_limit() {
        let root = std::env::temp_dir().join(format!("wslplane-fixture-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (pid, name, ppid, smaps) in [
            (
                42,
                "Web (1)",
                1,
                "Pss: 2500 kB\nPrivate_Dirty: 1800 kB\nSwapPss: 64 kB",
            ),
            (43, "worker", 42, "Pss: 2048 kB"),
        ] {
            let dir = root.join(pid.to_string());
            fs::create_dir(&dir).unwrap();
            fs::write(
                dir.join("stat"),
                format!("{pid} ({name}) S {ppid} 0 0 0 0 0 0 0 0 0 250 50 0 0 20 0 4 0 987654"),
            )
            .unwrap();
            fs::write(dir.join("smaps_rollup"), smaps).unwrap();
            fs::write(dir.join("cgroup"), "12:memory:/legacy\n0::/demo\n").unwrap();
        }
        fs::write(root.join("42/cmdline"), b"web\0--test\0").unwrap();
        fs::create_dir(root.join("42/fd")).unwrap();
        symlink("/dev/dxg", root.join("42/fd/7")).unwrap();
        let mut sampler = Sampler {
            previous: HashMap::from([((42, 987654), 275), ((43, 1), 100)]),
            hz: 100.0,
            page_kb: 4,
        };
        let (processes, cgroups) = sampler.sample(&root, Duration::from_secs(1), 0);
        let (top, groups) = sampler.sample(&root, Duration::from_secs(1), 1);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(top.len(), 1);
        assert_eq!(groups[0].proc_count, 2);
        assert_eq!(groups[0].cpu_pct, 0.0);
        let frame = Snapshot {
            schema: 1,
            ts_ms: 10000,
            distro: "Fixture",
            is_root: true,
            root_fs: vm::usage(1000, 350, 4096, Some(8192)),
            vm: Some(vm::parse_metrics(
                include_str!("../fixtures/meminfo"),
                "some avg10=0.25\nfull avg10=0.00",
                4,
            )),
            processes,
            cgroups,
            governor_ack: None,
        };
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/schema-v1.json")).unwrap();
        assert_eq!(serde_json::to_value(frame).unwrap(), expected);
    }
}
