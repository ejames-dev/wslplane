mod governor;
mod processes;
#[path = "../../../shared/telemetry.rs"]
mod telemetry;
mod vm;

use serde::Serialize;
use std::env;
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use telemetry::{CgroupSummary, Process, RootFilesystem, VmMetrics};

#[derive(Serialize)]
struct Snapshot<'a> {
    schema: u32,
    ts_ms: u64,
    distro: &'a str,
    is_root: bool,
    root_fs: Option<RootFilesystem>,
    vm: Option<VmMetrics>,
    cgroups: Vec<CgroupSummary>,
    processes: Vec<Process>,
    #[serde(skip_serializing_if = "Option::is_none")]
    governor_ack: Option<governor::Ack>,
}

#[derive(Default)]
struct Options {
    interval: Duration,
    top: usize,
    no_vm: bool,
    governor: bool,
    once: bool,
    pretty: bool,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, &'static str> {
        let mut opts = Self {
            interval: Duration::from_millis(1500),
            ..Default::default()
        };
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--no-vm" => opts.no_vm = true,
                "--governor" => opts.governor = true,
                "--once" => opts.once = true,
                "--pretty" => opts.pretty = true,
                "--top" => {
                    opts.top = args
                        .next()
                        .and_then(|s| s.parse().ok())
                        .ok_or("expected --top N")?
                }
                "--interval" => {
                    opts.interval = args
                        .next()
                        .and_then(|s| s.parse().ok())
                        .and_then(|n| Duration::try_from_secs_f64(n).ok())
                        .ok_or("expected --interval SECONDS")?
                }
                "--help" | "-h" => {
                    println!("wslplane-collector [--interval SECONDS] [--top N] [--no-vm] [--governor] [--once] [--pretty]");
                    std::process::exit(0);
                }
                _ => return Err("unknown argument, see --help"),
            }
        }
        Ok(opts)
    }

    fn control_enabled(&self, root: bool) -> bool {
        self.governor && root && !self.no_vm && !self.once
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn run(opts: Options) -> io::Result<()> {
    let distro = env::var("WSL_DISTRO_NAME").unwrap_or_else(|_| "unknown".into());
    // SAFETY: geteuid has no preconditions.
    let is_root = unsafe { libc::geteuid() == 0 };
    let mut control =
        (opts.control_enabled(is_root) && !io::stdin().is_terminal()).then(governor::listen);
    let mut sampler = processes::Sampler::new();
    let mut previous = None;
    let mut ack = None;
    let mut out = io::BufWriter::new(io::stdout().lock());
    loop {
        let start = Instant::now();
        let dt = previous
            .replace(start)
            .map(|t| start.duration_since(t))
            .unwrap_or_default();
        let (processes, cgroups) = sampler.sample(Path::new("/proc"), dt, opts.top);
        let frame = Snapshot {
            schema: 1,
            ts_ms: now_ms(),
            distro: &distro,
            is_root,
            root_fs: vm::root_fs(),
            vm: (!opts.no_vm).then(vm::metrics).transpose()?,
            cgroups,
            processes,
            governor_ack: ack.take(),
        };
        if opts.pretty {
            serde_json::to_writer_pretty(&mut out, &frame)?;
        } else {
            serde_json::to_writer(&mut out, &frame)?;
        }
        out.write_all(b"\n")?;
        out.flush()?;
        if opts.once {
            return Ok(());
        }
        let wait = opts
            .interval
            .saturating_sub(start.elapsed())
            .max(Duration::from_millis(50));
        if let Some(rx) = &control {
            match rx.recv_timeout(wait) {
                Ok(line) => ack = Some(governor::request(&line, frame.ts_ms)),
                Err(RecvTimeoutError::Disconnected) => control = None,
                Err(RecvTimeoutError::Timeout) => (),
            }
        } else {
            std::thread::sleep(wait);
        }
    }
}

fn main() -> io::Result<()> {
    let opts = Options::parse(env::args().skip(1))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    match run(opts) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_requires_root_primary_stream_and_explicit_flag() {
        let mut opts = Options::default();
        assert!(!opts.control_enabled(true));
        opts.governor = true;
        assert!(!opts.control_enabled(false));
        assert!(opts.control_enabled(true));
        opts.no_vm = true;
        assert!(!opts.control_enabled(true));
        opts.no_vm = false;
        opts.once = true;
        assert!(!opts.control_enabled(true));
    }
}
