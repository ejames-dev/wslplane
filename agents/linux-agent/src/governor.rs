//! The primary collector accepts one exact request for its most recent sample.
use crate::now_ms;
use serde::Serialize;
use std::io::{self, BufRead, Read};
use std::sync::mpsc::{sync_channel, Receiver};
use std::thread;

#[derive(Serialize, Debug)]
pub struct Ack {
    ts_ms: u64,
    error: Option<String>,
}

// A stalled or partial stdin frame must never block telemetry. Stop listening
// on EOF, an oversized frame or a pipe error, without stopping the sampler.
pub fn listen() -> Receiver<String> {
    let (tx, rx) = sync_channel(1);
    thread::spawn(move || {
        let mut input = io::stdin().lock();
        loop {
            let mut line = String::new();
            if input.by_ref().take(80).read_line(&mut line).is_err() || !line.ends_with('\n') {
                return;
            }
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    rx
}

pub fn request(line: &str, sample: u64) -> Ack {
    let result = apply(
        line,
        sample,
        now_ms,
        || unsafe { libc::sync() }, // SAFETY: sync has no preconditions.
        || std::fs::write("/proc/sys/vm/drop_caches", b"1\n"),
    );
    Ack {
        // An expired command must still acknowledge its own request ID.
        ts_ms: line
            .trim_end_matches(['\r', '\n'])
            .strip_prefix("drop-page-cache ")
            .and_then(|id| id.parse().ok())
            .unwrap_or(sample),
        error: result.err(),
    }
}

fn apply(
    line: &str,
    sample: u64,
    clock: impl Fn() -> u64,
    sync: impl FnOnce(),
    write: impl FnOnce() -> io::Result<()>,
) -> Result<(), String> {
    if line.trim_end_matches(['\r', '\n']) != format!("drop-page-cache {sample}") {
        return Err("Unrecognized or expired request".into());
    }
    let fresh = || clock().checked_sub(sample).is_some_and(|age| age <= 5000);
    if !fresh() {
        return Err("Sample expired before sync".into());
    }
    sync();
    if !fresh() {
        return Err("Sample expired during sync".into());
    }
    write().map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn invalid_command_returns_a_sample_bound_error() {
        let ack = request("invalid\n", 123);
        assert_eq!(ack.ts_ms, 123);
        assert!(ack.error.is_some());
        let expired = request("drop-page-cache 122\n", 123);
        assert_eq!(expired.ts_ms, 122);
        assert!(expired.error.is_some());
    }

    #[test]
    fn checks_identity_and_freshness_on_both_sides_of_sync() {
        let valid = "drop-page-cache 10000\r\n";
        for line in [
            "drop-all 10000",
            "drop-page-cache 9999",
            "drop-page-cache 10000; exit",
        ] {
            assert!(apply(line, 10000, || 10000, || panic!(), || panic!()).is_err());
        }
        for now in [9999, 15001] {
            assert!(apply(valid, 10000, || now, || panic!(), || panic!()).is_err());
        }
        let now = Cell::new(10000);
        assert!(apply(valid, 10000, || now.get(), || now.set(15001), || panic!()).is_err());
        assert!(apply(valid, 10000, || 15000, || (), || Ok(())).is_ok());
        assert!(apply(
            valid,
            10000,
            || 10000,
            || (),
            || Err(io::ErrorKind::PermissionDenied.into())
        )
        .is_err());
    }
}
