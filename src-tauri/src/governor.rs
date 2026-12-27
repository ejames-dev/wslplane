//! One decision per host-pressure episode, with an independent cooldown.
//! This module cannot launch WSL. Only the current VM collector gets a request.
use crate::models::{DistroSnapshot, HostMetrics};
use crate::state::SharedState;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tauri::State;
use tokio::io::{AsyncWrite, AsyncWriteExt};

const MAX_AGE: Duration = Duration::from_secs(5);
const ACK_TIMEOUT: Duration = Duration::from_secs(15);
const RECOVERY_MARGIN: u8 = 3;
const MONITOR_ONLY: &str = "Monitoring only. The primary collector has no root control pipe.";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Off,
    DryRun,
    Automatic,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    mode: Mode,
    available_pct: u8,
    min_cache_mib: u32,
    hold_seconds: u32,
    cooldown_seconds: u32,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            available_pct: 10,
            min_cache_mib: 512,
            hold_seconds: 10,
            cooldown_seconds: 300,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Ack {
    ts_ms: u64,
    error: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
struct Decision {
    ts_ms: u64,
    distro: String,
    available_kb: u64,
    cache_kb: u64,
    result: String,
}

#[derive(Clone, Serialize)]
pub struct Status {
    rules: Rules,
    reason: String,
    last: Option<Decision>,
}

#[derive(Default)]
pub struct Governor {
    rules: Rules,
    reason: String,
    // A hold belongs to one uninterrupted stream of qualifying VM samples.
    hold: Option<(String, Instant)>,
    last_vm: Option<Instant>,
    uncontrolled: Option<String>,
    simulated: bool,
    latched: bool,
    cooldown_until: Option<Instant>,
    pending: Option<(u64, Instant)>,
    last: Option<Decision>,
}

fn fresh(now_ms: u64, sample_ms: u64) -> bool {
    sample_ms != 0
        && now_ms
            .checked_sub(sample_ms)
            .is_some_and(|age| age <= MAX_AGE.as_millis() as u64)
}

impl Governor {
    fn status(&self) -> Status {
        Status {
            rules: self.rules,
            reason: if self.rules.mode == Mode::Off {
                "Automatic reclaim is disabled.".into()
            } else {
                self.reason.clone()
            },
            last: self.last.clone(),
        }
    }

    fn configure(&mut self, rules: Rules, confirmed: bool) -> Result<Status, String> {
        if !(1..=30).contains(&rules.available_pct)
            || !(64..=65536).contains(&rules.min_cache_mib)
            || !(5..=120).contains(&rules.hold_seconds)
            || !(60..=3600).contains(&rules.cooldown_seconds)
        {
            return Err("Governor settings are outside the allowed range.".into());
        }
        if rules.mode == Mode::Automatic && !confirmed {
            return Err("Confirm automatic page-cache reclaim first.".into());
        }
        // Editing rules must not bypass a real attempt's cooldown.
        if self.simulated && rules.mode != Mode::DryRun {
            self.latched = false;
            self.cooldown_until = None;
            self.simulated = false;
        }
        self.rules = rules;
        self.pause("Waiting for fresh samples.");
        Ok(self.status())
    }

    fn pause(&mut self, reason: &str) {
        self.hold = None;
        self.reason = reason.into();
    }

    fn finish(&mut self, message: String) {
        self.pending = None;
        if let Some(last) = &mut self.last {
            last.result = message;
        }
    }

    fn delivery_failed(&mut self, sample_ms: u64) {
        if self.pending.is_some_and(|(id, _)| id == sample_ms) {
            self.finish("Collector pipe unavailable. Reclaim unconfirmed.".into());
        }
    }

    // Observe every host poll, even if a collector stalls or WSL shuts down.
    pub fn observe_host(&mut self, host: &HostMetrics, now: Instant, now_ms: u64) -> bool {
        if self
            .pending
            .is_some_and(|(_, sent)| now.duration_since(sent) >= ACK_TIMEOUT)
        {
            self.finish("No collector response. Reclaim unconfirmed.".into());
        }
        if self.rules.mode == Mode::Off {
            return false;
        }
        if self
            .hold
            .as_ref()
            .is_some_and(|(name, _)| !host.running_distros.contains(name))
        {
            self.pause("Waiting for a running VM collector.");
        }
        if self
            .last_vm
            .map_or(true, |at| now.duration_since(at) > MAX_AGE)
        {
            self.uncontrolled = None;
            self.pause("Waiting for fresh VM telemetry.");
        }
        if !fresh(now_ms, host.ts_ms)
            || host.host_total_kb == 0
            || host.host_available_kb > host.host_total_kb
        {
            self.pause("Waiting for fresh Windows memory data.");
            return false;
        }
        let available = host.host_available_kb as u128 * 100;
        let threshold = |pct: u8| host.host_total_kb as u128 * pct as u128;
        let recovery = self.rules.available_pct + RECOVERY_MARGIN;
        if available >= threshold(recovery) {
            self.latched = false;
        }
        if !host.wsl_running || host.running_distros.is_empty() {
            self.uncontrolled = None;
            self.pause("Waiting for a running WSL distro.");
            return false;
        }
        if self
            .uncontrolled
            .as_ref()
            .is_some_and(|name| host.running_distros.contains(name))
        {
            self.pause(MONITOR_ONLY);
        } else if self.pending.is_some() {
            self.pause("Waiting for the collector to confirm reclaim.");
        } else if let Some(until) = self.cooldown_until.filter(|end| *end > now) {
            self.pause(&format!(
                "Cooldown · {} s left",
                (until - now).as_millis().div_ceil(1000)
            ));
        } else if self.latched {
            self.pause(&format!(
                "Waiting for Windows available RAM to recover to {recovery}%."
            ));
        } else if available > threshold(self.rules.available_pct) {
            self.pause("Windows available RAM is above the trigger.");
        } else {
            return true;
        }
        false
    }

    /// Called only by the primary collector. A returned request goes exclusively
    /// to that collector's existing stdin, never to a new distro process.
    fn on_sample(
        &mut self,
        host: &HostMetrics,
        sample: &DistroSnapshot,
        now: Instant,
        now_ms: u64,
    ) -> Option<String> {
        if let (Some((id, _)), Some(ack), Some(last)) =
            (self.pending, &sample.governor_ack, &self.last)
        {
            if ack.ts_ms == id && sample.distro == last.distro {
                self.finish(match &ack.error {
                    Some(err) => format!("Reclaim failed. {err}"),
                    None => "Page-cache drop completed.".into(),
                });
            }
        }
        self.uncontrolled = None;
        if !self.observe_host(host, now, now_ms) {
            return None;
        }
        // The host binds this name to a running collector. It never enters the request.
        if !sample.is_root
            || sample.distro.trim().is_empty()
            || !host.running_distros.contains(&sample.distro)
        {
            self.pause("Waiting for a running distro with a root collector.");
            return None;
        }
        let Some(vm) = sample.vm.as_ref().filter(|vm| {
            fresh(now_ms, sample.ts_ms)
                && vm.mem_total_kb > 0
                && vm.reclaimable_cache_kb <= vm.mem_total_kb
        }) else {
            self.pause("Waiting for fresh VM telemetry.");
            return None;
        };
        self.last_vm = Some(now);
        if vm.reclaimable_cache_kb < u64::from(self.rules.min_cache_mib) * 1024 {
            self.pause("Reclaimable cache is below the minimum.");
            return None;
        }
        if self
            .hold
            .as_ref()
            .map_or(true, |(name, _)| *name != sample.distro)
        {
            self.hold = Some((sample.distro.clone(), now));
        }
        let elapsed = now.duration_since(self.hold.as_ref()?.1).as_secs();
        if elapsed < u64::from(self.rules.hold_seconds) {
            self.reason = format!(
                "Low Windows memory · {elapsed} of {} s",
                self.rules.hold_seconds
            );
            return None;
        }
        self.hold = None;
        self.latched = true;
        self.cooldown_until = Some(now + Duration::from_secs(self.rules.cooldown_seconds.into()));
        let live = self.rules.mode == Mode::Automatic;
        self.simulated = !live;
        self.last = Some(Decision {
            ts_ms: now_ms,
            distro: sample.distro.clone(),
            available_kb: host.host_available_kb,
            cache_kb: vm.reclaimable_cache_kb,
            result: if live {
                "Page-cache drop requested."
            } else {
                "Dry run · would drop page cache."
            }
            .into(),
        });
        self.reason = "Cooldown started.".into();
        if live {
            self.pending = Some((sample.ts_ms, now));
            Some(format!("drop-page-cache {}\n", sample.ts_ms))
        } else {
            None
        }
    }
}

/// Fallback telemetry is real, but the default-user launch has no control pipe.
/// Keep this separate from on_sample so it can never register a reclaim attempt.
pub(crate) async fn observe_uncontrolled(state: &SharedState, sample: &DistroSnapshot) {
    let mut guard = state.inner.write().await;
    let governor = &mut guard.governor;
    if sample.vm.is_some() && fresh(crate::watcher::now_ms(), sample.ts_ms) {
        governor.last_vm = Some(Instant::now());
        governor.uncontrolled = Some(sample.distro.clone());
        governor.pause(MONITOR_ONLY);
    } else {
        governor.uncontrolled = None;
        governor.pause("Waiting for fresh VM telemetry.");
    }
}

pub(crate) async fn process_sample(
    state: &SharedState,
    sample: &DistroSnapshot,
    pipe: &mut (impl AsyncWrite + Unpin),
) {
    let request = {
        let mut guard = state.inner.write().await;
        if state.is_exit_allowed() {
            return;
        }
        let crate::state::AppState { governor, host, .. } = &mut *guard;
        governor.on_sample(host, sample, Instant::now(), crate::watcher::now_ms())
    };
    if let Some(line) = request {
        let sent =
            tokio::time::timeout(Duration::from_secs(1), pipe.write_all(line.as_bytes())).await;
        if !matches!(sent, Ok(Ok(()))) {
            state
                .inner
                .write()
                .await
                .governor
                .delivery_failed(sample.ts_ms);
        }
    }
}

#[tauri::command]
pub async fn get_governor(state: State<'_, SharedState>) -> Result<Status, String> {
    Ok(state.inner.read().await.governor.status())
}

#[tauri::command]
pub async fn set_governor(
    state: State<'_, SharedState>,
    rules: Rules,
    confirmed: bool,
) -> Result<Status, String> {
    state
        .inner
        .write()
        .await
        .governor
        .configure(rules, confirmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::VmMetrics;

    struct Replay {
        start: Instant,
        governor: Governor,
        host: HostMetrics,
        sample: DistroSnapshot,
    }

    impl Replay {
        fn new(mode: Mode) -> Self {
            let mut governor = Governor::default();
            governor
                .configure(
                    Rules {
                        mode,
                        ..Rules::default()
                    },
                    true,
                )
                .unwrap();
            Self {
                start: Instant::now(),
                governor,
                host: HostMetrics {
                    host_total_kb: 10_000_000,
                    host_available_kb: 1_000_000,
                    running_distros: vec!["Ubuntu".into()],
                    wsl_running: true,
                    ..Default::default()
                },
                sample: DistroSnapshot {
                    schema: 1,
                    ts_ms: 0,
                    distro: "Ubuntu".into(),
                    is_root: true,
                    vm: Some(VmMetrics {
                        mem_total_kb: 4_000_000,
                        reclaimable_cache_kb: 512 * 1024,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            }
        }

        fn tick(&mut self, seconds: u64) -> Option<String> {
            let ms = 100_000 + seconds * 1000;
            self.host.ts_ms = ms;
            self.sample.ts_ms = ms;
            self.governor.on_sample(
                &self.host,
                &self.sample,
                self.start + Duration::from_secs(seconds),
                ms,
            )
        }

        fn pressure(&mut self, start: u64) -> Option<String> {
            for t in (start..start + 10).step_by(2) {
                assert!(self.tick(t).is_none());
            }
            self.tick(start + 10)
        }
    }

    #[test]
    fn recovery_during_shutdown_rearms_only_after_cooldown() {
        let mut r = Replay::new(Mode::Automatic);
        assert!(r.pressure(0).is_some());
        r.host.wsl_running = false;
        r.host.host_available_kb = 2_000_000;
        assert!(r.tick(30).is_none());
        assert!(!r.governor.latched);
        r.host.wsl_running = true;
        r.host.host_available_kb = 1_000_000;
        assert!(r.pressure(40).is_none());
        assert!(r.pressure(310).is_some());
    }

    #[test]
    fn off_by_default_and_rejects_unconfirmed_or_invalid_rules() {
        let mut g = Governor::default();
        let rules = Rules {
            mode: Mode::Automatic,
            ..Rules::default()
        };
        assert!(g.configure(rules, false).is_err());
        for bad in [
            Rules {
                available_pct: 31,
                ..rules
            },
            Rules {
                min_cache_mib: 0,
                ..rules
            },
            Rules {
                hold_seconds: 4,
                ..rules
            },
            Rules {
                cooldown_seconds: 0,
                ..rules
            },
        ] {
            assert!(g.configure(bad, true).is_err());
        }
        assert_eq!(g.rules.mode, Mode::Off);
        let mut r = Replay::new(Mode::Off);
        assert!(r.pressure(0).is_none());
        assert!(r.governor.last.is_none());
    }

    #[test]
    fn registered_distro_with_spaces_can_use_its_existing_pipe() {
        let mut r = Replay::new(Mode::Automatic);
        r.sample.distro = "My Ubuntu".into();
        r.host.running_distros = vec![r.sample.distro.clone()];
        assert_eq!(r.pressure(0).as_deref(), Some("drop-page-cache 110000\n"));
    }

    #[tokio::test]
    async fn fallback_reports_missing_pipe_without_a_decision() {
        let state = SharedState::new();
        let mut r = Replay::new(Mode::Automatic);
        r.sample.ts_ms = crate::watcher::now_ms();
        r.sample.is_root = false;
        state.inner.write().await.governor.rules = r.governor.rules;
        observe_uncontrolled(&state, &r.sample).await;
        let mut guard = state.inner.write().await;
        r.host.host_available_kb = 4_000_000;
        r.host.ts_ms = r.sample.ts_ms;
        assert!(!guard
            .governor
            .observe_host(&r.host, Instant::now(), r.sample.ts_ms));
        assert!(guard
            .governor
            .status()
            .reason
            .contains("no root control pipe"));
        assert!(guard.governor.hold.is_none() && guard.governor.last.is_none());
    }

    #[test]
    fn dry_run_records_once_and_never_writes() {
        let mut r = Replay::new(Mode::DryRun);
        assert!(r.pressure(0).is_none());
        let first = r.governor.last.clone().unwrap();
        assert!(first.result.contains("Dry run"));
        assert_eq!(first.cache_kb, 512 * 1024);
        assert!(r.pressure(320).is_none());
        assert_eq!(r.governor.last, Some(first));
        assert!(r.governor.pending.is_none());
    }

    #[test]
    fn requires_fresh_continuous_pressure_and_a_running_root_collector() {
        for condition in 0..10 {
            let mut r = Replay::new(Mode::Automatic);
            assert!(r.tick(0).is_none());
            assert!(r.tick(5).is_none());
            let ms = 110_000;
            r.host.ts_ms = ms;
            r.sample.ts_ms = ms;
            match condition {
                0 => r.host.wsl_running = false,
                1 => r.host.running_distros.clear(),
                2 => r.sample.is_root = false,
                3 => r.sample.vm = None,
                4 => r.sample.vm.as_mut().unwrap().reclaimable_cache_kb -= 1,
                5 => r.host.host_available_kb += 1,
                6 => r.host.ts_ms -= 5001,
                7 => r.sample.ts_ms -= 5001,
                8 => r.sample.distro = "Stopped".into(),
                _ => r.host.host_total_kb = 0,
            }
            assert!(r
                .governor
                .on_sample(&r.host, &r.sample, r.start + Duration::from_secs(10), ms)
                .is_none());
            assert!(r.governor.hold.is_none());
            assert!(r.governor.last.is_none());
        }
        let mut r = Replay::new(Mode::Automatic);
        assert!(r.tick(0).is_none());
        assert!(r.tick(10).is_none()); // collector stalled
        assert!(r.tick(15).is_none());
        r.host.host_available_kb += 1;
        r.governor
            .observe_host(&r.host, r.start + Duration::from_secs(16), 116_000);
        r.host.host_available_kb -= 1;
        assert_eq!(r.pressure(17).as_deref(), Some("drop-page-cache 127000\n"));
    }

    #[test]
    fn live_attempt_requires_matching_ack_cooldown_and_recovery() {
        let mut r = Replay::new(Mode::Automatic);
        assert_eq!(r.pressure(0).as_deref(), Some("drop-page-cache 110000\n"));
        r.sample.governor_ack = Some(Ack {
            ts_ms: 100_000,
            error: None,
        });
        assert!(r.tick(11).is_none());
        assert!(r.governor.pending.is_some());
        r.sample.governor_ack = Some(Ack {
            ts_ms: 110_000,
            error: None,
        });
        assert!(r.tick(12).is_none());
        assert!(r
            .governor
            .last
            .as_ref()
            .unwrap()
            .result
            .contains("completed"));
        r.host.host_available_kb = 1_299_999;
        assert!(r.tick(310).is_none());
        r.host.host_available_kb = 1_000_000;
        assert!(r.pressure(311).is_none());
        r.host.host_available_kb = 1_300_000;
        assert!(r.tick(322).is_none());
        r.host.host_available_kb = 1_000_000;
        assert!(r.pressure(323).is_some());
    }

    #[test]
    fn failures_and_mode_toggles_cannot_bypass_cooldown() {
        for (failure, expected) in [
            ("timeout", "No collector response"),
            ("pipe", "pipe unavailable"),
            ("permission", "permission denied"),
        ] {
            let mut r = Replay::new(Mode::Automatic);
            assert!(r.pressure(0).is_some());
            match failure {
                "pipe" => r.governor.delivery_failed(110_000),
                "permission" => {
                    r.sample.governor_ack = Some(Ack {
                        ts_ms: 110_000,
                        error: Some("permission denied".into()),
                    })
                }
                _ => {}
            }
            r.host.host_available_kb = 2_000_000;
            assert!(r.tick(26).is_none());
            assert!(r.governor.pending.is_none());
            assert!(r.governor.last.as_ref().unwrap().result.contains(expected));
            let live = r.governor.rules;
            r.governor.configure(Rules::default(), false).unwrap();
            r.governor.configure(live, true).unwrap();
            r.host.host_available_kb = 1_000_000;
            assert!(r.pressure(30).is_none());
            assert!(r.pressure(310).is_some());
        }
    }

    #[tokio::test]
    async fn only_a_live_confirmed_governor_writes_to_the_collector_pipe() {
        for (mode, running, quitting, expect_write) in [
            (Mode::Automatic, false, false, false),
            (Mode::Automatic, true, true, false),
            (Mode::DryRun, true, false, false),
            (Mode::Off, true, false, false),
            (Mode::Automatic, true, false, true),
        ] {
            let state = SharedState::new();
            let mut r = Replay::new(mode);
            let mut pipe = Vec::new();
            if quitting {
                state.allow_exit();
            }
            let mut guard = state.inner.write().await;
            r.host.wsl_running = running;
            r.host.ts_ms = crate::watcher::now_ms();
            r.sample.ts_ms = r.host.ts_ms;
            guard.host = r.host.clone();
            guard.governor.rules = r.governor.rules;
            guard.governor.hold = Some(("Ubuntu".into(), Instant::now() - Duration::from_secs(11)));
            guard.governor.last_vm = Some(Instant::now());
            drop(guard);
            process_sample(&state, &r.sample, &mut pipe).await;
            if expect_write {
                assert_eq!(
                    pipe,
                    format!("drop-page-cache {}\n", r.sample.ts_ms).as_bytes()
                );
                let before = pipe.len();
                process_sample(&state, &r.sample, &mut pipe).await;
                assert_eq!(pipe.len(), before);
            } else {
                assert!(pipe.is_empty());
            }
        }
    }
}
