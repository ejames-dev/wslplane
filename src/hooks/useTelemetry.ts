import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  EVENT_DISTRO_SNAPSHOT,
  EVENT_DISTRO_STOPPED,
  EVENT_HOST_METRICS,
  EVENT_PROVIDER_ERROR,
  type ActionResult,
  type DistroSnapshot,
  type DistroStoppedPayload,
  type HostMetrics,
  type KillSignal,
  type ProviderErrorPayload,
  type TelemetrySnapshot,
  type VmMetrics,
} from "../types/telemetry";

export interface ActionFeedback {
  kind: "success" | "error";
  message: string;
}

const EMPTY_HOST: HostMetrics = {
  ts_ms: 0,
  host_total_kb: 0,
  host_available_kb: 0,
  host_used_kb: 0,
  wsl_running: false,
  vmmem_pid: null,
  vmmem_name: null,
  vmmem_working_set_kb: 0,
  linux_held_kb: null,
  unreturned_balloon_kb: 0,
  running_distros: [],
};

function createSampleSnapshot(): TelemetrySnapshot {
  const now = Date.now();
  const vm: VmMetrics = {
    cpu_cores: 16,
    mem_total_kb: 16_384_000,
    mem_available_kb: 11_200_000,
    app_anon_kb: 2_940_000,
    shmem_kb: 180_000,
    reclaimable_cache_kb: 1_820_000,
    slab_reclaimable_kb: 210_000,
    slab_unreclaimable_kb: 145_000,
    swap_total_kb: 4_194_304,
    swap_used_kb: 12_400,
    psi_memory: {
      some_avg10: 0.12,
      full_avg10: 0.0,
    },
  };
  const linuxHeld =
    vm.app_anon_kb +
    vm.shmem_kb +
    vm.reclaimable_cache_kb +
    vm.slab_reclaimable_kb +
    vm.slab_unreclaimable_kb;

  return {
    host: {
      ts_ms: now,
      host_total_kb: 33_554_432,
      host_available_kb: 18_432_000,
      host_used_kb: 15_122_432,
      wsl_running: true,
      vmmem_pid: 6120,
      vmmem_name: "vmmemWSL",
      vmmem_working_set_kb: 6_291_456,
      linux_held_kb: linuxHeld,
      unreturned_balloon_kb: Math.max(0, 6_291_456 - linuxHeld),
      running_distros: ["Ubuntu"],
    },
    vm,
    last_error: null,
    distros: {
      Ubuntu: {
        schema: 1,
        ts_ms: now,
        distro: "Ubuntu",
        is_root: true,
        root_fs: { total_bytes: 1000 * 1024 ** 3, used_bytes: 22 * 1024 ** 3 },
        vm,
        cgroups: [
          {
            path: "/user.slice/user-1000.slice/session-1.scope",
            proc_count: 3,
            mem_kb: 1_785_600,
            cpu_pct: 16.2,
            gpu_active: true,
          },
          {
            path: "/system.slice/docker.service",
            proc_count: 2,
            mem_kb: 612_400,
            cpu_pct: 2.8,
            gpu_active: false,
          },
        ],
        processes: [
          {
            pid: 4821,
            ppid: 4800,
            name: "python3",
            cmdline: "python3 train.py --epochs 10 --device cuda",
            cgroup: "/user.slice/user-1000.slice/session-1.scope",
            mem_kb: 1_240_320,
            mem_source: "pss",
            private_dirty_kb: 1_210_400,
            swap_pss_kb: 0,
            cpu_pct: 11.8,
            gpu_active: true,
          },
          {
            pid: 4910,
            ppid: 4800,
            name: "node",
            cmdline: "node /home/dev/app/node_modules/.bin/vite --port 5173",
            cgroup: "/user.slice/user-1000.slice/session-1.scope",
            mem_kb: 412_800,
            mem_source: "pss",
            private_dirty_kb: 396_120,
            swap_pss_kb: 4_096,
            cpu_pct: 3.9,
            gpu_active: false,
          },
          {
            pid: 4800,
            ppid: 1,
            name: "zsh",
            cmdline: "-zsh",
            cgroup: "/user.slice/user-1000.slice/session-1.scope",
            mem_kb: 132_480,
            mem_source: "pss",
            private_dirty_kb: 118_000,
            swap_pss_kb: 0,
            cpu_pct: 0.5,
            gpu_active: false,
          },
          {
            pid: 1120,
            ppid: 1,
            name: "dockerd",
            cmdline: "/usr/bin/dockerd -H fd:// --containerd=/run/containerd/containerd.sock",
            cgroup: "/system.slice/docker.service",
            mem_kb: 420_000,
            mem_source: "pss",
            private_dirty_kb: 405_200,
            swap_pss_kb: 8_304,
            cpu_pct: 1.9,
            gpu_active: false,
          },
          {
            pid: 1188,
            ppid: 1120,
            name: "containerd",
            cmdline: "/usr/bin/containerd",
            cgroup: "/system.slice/docker.service",
            mem_kb: 192_400,
            mem_source: "pss",
            private_dirty_kb: 184_000,
            swap_pss_kb: 0,
            cpu_pct: 0.9,
            gpu_active: false,
          },
        ],
      },
    },
  };
}

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

export function useTelemetry() {
  const inTauri = isTauriRuntime();
  const [host, setHost] = useState<HostMetrics>(EMPTY_HOST);
  const [distros, setDistros] = useState<Record<string, DistroSnapshot>>({});
  const [vm, setVm] = useState<VmMetrics | null>(null);
  const [lastError, setLastError] = useState<string | null>(null);
  const [loading, setLoading] = useState<boolean>(inTauri);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<ActionFeedback | null>(null);
  const [previewSampleEnabled, setPreviewSampleEnabled] = useState<boolean>(false);

  const hydrate = useCallback(async () => {
    if (!inTauri) return;
    try {
      const snapshot = await invoke<TelemetrySnapshot>("get_telemetry_state");
      setHost(snapshot.host);
      setDistros(snapshot.distros);
      setVm(snapshot.vm);
      setLastError(snapshot.last_error);
    } catch (err) {
      setLastError(String(err));
    } finally {
      setLoading(false);
    }
  }, [inTauri]);

  useEffect(() => {
    if (!inTauri) return;

    let cancelled = false;
    const unlisteners: UnlistenFn[] = [];

    void hydrate();

    async function subscribe() {
      const listeners = await Promise.all([
        listen<HostMetrics>(EVENT_HOST_METRICS, (event) => {
          if (cancelled) return;
          setHost(event.payload);
          if (!event.payload.wsl_running) {
            setDistros({});
            setVm(null);
          }
        }),
        listen<DistroSnapshot>(EVENT_DISTRO_SNAPSHOT, (event) => {
          if (cancelled) return;
          const snap = event.payload;
          setDistros((prev) => ({ ...prev, [snap.distro]: snap }));
          if (snap.vm) {
            setVm(snap.vm);
          }
          setLastError(null);
        }),
        listen<DistroStoppedPayload>(EVENT_DISTRO_STOPPED, (event) => {
          if (cancelled) return;
          setDistros((prev) => {
            const next = { ...prev };
            delete next[event.payload.distro];
            if (Object.keys(next).length === 0) {
              setVm(null);
            }
            return next;
          });
        }),
        listen<ProviderErrorPayload>(EVENT_PROVIDER_ERROR, (event) => {
          if (cancelled) return;
          setLastError(`${event.payload.source}: ${event.payload.message}`);
        }),
      ]);

      if (cancelled) {
        listeners.forEach((unlisten) => unlisten());
      } else {
        unlisteners.push(...listeners);
      }
    }

    void subscribe();

    return () => {
      cancelled = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [inTauri, hydrate]);

  const togglePreviewSample = useCallback(() => {
    setPreviewSampleEnabled((prev) => {
      const next = !prev;
      if (next) {
        const sample = createSampleSnapshot();
        setHost(sample.host);
        setDistros(sample.distros);
        setVm(sample.vm);
        setLastError(null);
      } else {
        setHost({
          ...EMPTY_HOST,
          ts_ms: Date.now(),
          host_total_kb: 33_554_432,
          host_available_kb: 24_700_000,
          host_used_kb: 8_854_432,
        });
        setDistros({});
        setVm(null);
      }
      return next;
    });
  }, []);

  const runAction = useCallback(
    async (actionKey: string, executor: () => Promise<ActionResult>) => {
      setBusyAction(actionKey);
      try {
        const res = await executor();
        setFeedback({ kind: res.ok ? "success" : "error", message: res.message });
        return res;
      } catch (err) {
        const message = typeof err === "string" ? err : String(err);
        setFeedback({ kind: "error", message });
        return { ok: false, message };
      } finally {
        setBusyAction(null);
      }
    },
    [],
  );

  const killProcess = useCallback(
    (distro: string, pid: number, signal: KillSignal) => {
      if (!inTauri) {
        return runAction(`kill:${pid}`, async () => ({
          ok: true,
          message: `[Preview] Would send SIG${signal} to PID ${pid} in ${distro}`,
        }));
      }
      return runAction(`kill:${pid}`, () =>
        invoke<ActionResult>("kill_process", { distro, pid, signal }),
      );
    },
    [inTauri, runAction],
  );

  const reniceProcess = useCallback(
    (distro: string, pid: number, priority: number) => {
      if (!inTauri) {
        return runAction(`renice:${pid}`, async () => ({
          ok: true,
          message: `[Preview] Would renice PID ${pid} in ${distro} to ${priority}`,
        }));
      }
      return runAction(`renice:${pid}`, () =>
        invoke<ActionResult>("renice_process", { distro, pid, priority }),
      );
    },
    [inTauri, runAction],
  );

  const dropCaches = useCallback(
    (distro: string, level: 1 | 3) => {
      if (!inTauri) {
        return runAction(`drop:${level}`, async () => ({
          ok: true,
          message: `[Preview] Would write ${level} to /proc/sys/vm/drop_caches in ${distro}`,
        }));
      }
      return runAction(`drop:${level}`, () =>
        invoke<ActionResult>("drop_caches", { distro, level }),
      );
    },
    [inTauri, runAction],
  );

  return {
    inTauri,
    loading,
    host,
    distros,
    vm,
    lastError,
    busyAction,
    feedback,
    previewSampleEnabled,
    dismissFeedback: () => setFeedback(null),
    dismissError: () => setLastError(null),
    togglePreviewSample,
    refreshState: hydrate,
    killProcess,
    reniceProcess,
    dropCaches,
  };
}
