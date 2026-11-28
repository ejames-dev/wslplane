import { useMemo, useState } from "react";
import {
  formatKb,
  formatPct,
  shortCgroupLabel,
  type CgroupSummary,
  type DistroSnapshot,
  type Process,
  type SelectedProcess,
} from "../types/telemetry";

interface WorkloadTreeProps {
  distros: Record<string, DistroSnapshot>;
  activeDistro: string | null;
  onSelectDistro: (distro: string) => void;
  selected: SelectedProcess | null;
  onSelectProcess: (selection: SelectedProcess) => void;
}

type SortKey = "mem" | "cpu" | "pid";

interface GroupedCgroup {
  summary: CgroupSummary;
  processes: Process[];
}

export function WorkloadTree({
  distros,
  activeDistro,
  onSelectDistro,
  selected,
  onSelectProcess,
}: WorkloadTreeProps) {
  const [query, setQuery] = useState("");
  const [gpuOnly, setGpuOnly] = useState(false);
  const [sortBy, setSortBy] = useState<SortKey>("mem");
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});

  const distroNames = useMemo(() => Object.keys(distros).sort(), [distros]);
  const snapshot = activeDistro ? distros[activeDistro] ?? null : null;

  const grouped = useMemo<GroupedCgroup[]>(() => {
    if (!snapshot) return [];

    const needle = query.trim().toLowerCase();
    const procsByCgroup = new Map<string, Process[]>();

    for (const proc of snapshot.processes) {
      if (gpuOnly && !proc.gpu_active) continue;
      if (needle) {
        const hay = `${proc.pid} ${proc.name} ${proc.cmdline} ${proc.cgroup}`.toLowerCase();
        if (!hay.includes(needle)) continue;
      }
      const list = procsByCgroup.get(proc.cgroup) ?? [];
      list.push(proc);
      procsByCgroup.set(proc.cgroup, list);
    }

    const sortProcs = (items: Process[]) =>
      [...items].sort((a, b) => {
        if (sortBy === "cpu") return (b.cpu_pct ?? -1) - (a.cpu_pct ?? -1);
        if (sortBy === "pid") return a.pid - b.pid;
        return b.mem_kb - a.mem_kb;
      });

    const summaryMap = new Map<string, CgroupSummary>(
      snapshot.cgroups.map((cg) => [cg.path, cg]),
    );

    const groups: GroupedCgroup[] = [];
    for (const [path, procs] of procsByCgroup.entries()) {
      const existing = summaryMap.get(path);
      const summary: CgroupSummary = existing ?? {
        path,
        proc_count: procs.length,
        mem_kb: procs.reduce((acc, p) => acc + p.mem_kb, 0),
        cpu_pct: procs.reduce((acc, p) => acc + (p.cpu_pct ?? 0), 0),
        gpu_active: procs.some((p) => p.gpu_active),
      };
      groups.push({ summary, processes: sortProcs(procs) });
    }

    groups.sort((a, b) => {
      if (sortBy === "cpu") return b.summary.cpu_pct - a.summary.cpu_pct;
      return b.summary.mem_kb - a.summary.mem_kb;
    });

    return groups;
  }, [snapshot, query, gpuOnly, sortBy]);

  const toggleGroup = (path: string) => {
    setCollapsed((prev) => ({ ...prev, [path]: !prev[path] }));
  };

  const setAllCollapsed = (value: boolean) => {
    const next: Record<string, boolean> = {};
    for (const group of grouped) {
      next[group.summary.path] = value;
    }
    setCollapsed(next);
  };

  const totalVisibleProcs = grouped.reduce((acc, g) => acc + g.processes.length, 0);

  return (
    <section className="card workload-card" aria-label="Cgroup Workload Tree">
      <div className="workload-header">
        <div className="distro-tabs" role="tablist" aria-label="Running WSL distros">
          {distroNames.map((name) => {
            const snap = distros[name];
            const isActive = name === activeDistro;
            return (
              <button
                key={name}
                type="button"
                role="tab"
                aria-selected={isActive}
                className={`distro-tab ${isActive ? "distro-tab-active" : ""}`}
                onClick={() => onSelectDistro(name)}
              >
                <span>{name}</span>
                <span className="tab-badge mono">{snap.processes.length}</span>
                {!snap.is_root && (
                  <span className="tab-warn" title="Collector running non-root (RSS fallback)">
                    RSS
                  </span>
                )}
              </button>
            );
          })}
        </div>

        <div className="workload-toolbar">
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filter PID, command, or cgroup…"
            className="search-input"
            aria-label="Filter processes"
          />

          <button
            type="button"
            className={`btn btn-sm ${gpuOnly ? "btn-gpu-active" : "btn-ghost"}`}
            onClick={() => setGpuOnly((v) => !v)}
            title="Show only processes holding /dev/dxg or /dev/nvidia* file descriptors"
          >
            GPU Only
          </button>

          <select
            value={sortBy}
            onChange={(e) => setSortBy(e.target.value as SortKey)}
            className="sort-select"
            aria-label="Sort processes by"
          >
            <option value="mem">Sort: Memory (PSS)</option>
            <option value="cpu">Sort: CPU %</option>
            <option value="pid">Sort: PID</option>
          </select>

          <button
            type="button"
            className="btn btn-ghost btn-sm"
            onClick={() => setAllCollapsed(false)}
          >
            Expand
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-sm"
            onClick={() => setAllCollapsed(true)}
          >
            Collapse
          </button>
        </div>
      </div>

      {!snapshot ? (
        <div className="empty-table">Waiting for distro telemetry snapshot…</div>
      ) : grouped.length === 0 ? (
        <div className="empty-table">
          No processes match your current filter ({snapshot.processes.length} total in{" "}
          {snapshot.distro}).
        </div>
      ) : (
        <div className="cgroup-list">
          <div className="table-meta-bar">
            <span>
              Showing <strong className="mono">{totalVisibleProcs}</strong> processes across{" "}
              <strong className="mono">{grouped.length}</strong> cgroups in{" "}
              <strong>{snapshot.distro}</strong>
            </span>
            <span className="muted">
              {snapshot.is_root
                ? "Root collector active • PSS via smaps_rollup"
                : "Non-root collector • RSS fallback where restricted"}
            </span>
          </div>

          {grouped.map(({ summary, processes }) => {
            const isCollapsed = Boolean(collapsed[summary.path]);
            return (
              <div key={summary.path} className="cgroup-block">
                <button
                  type="button"
                  className="cgroup-row"
                  onClick={() => toggleGroup(summary.path)}
                  aria-expanded={!isCollapsed}
                >
                  <span className="cgroup-left">
                    <span className="chevron mono">{isCollapsed ? "▸" : "▾"}</span>
                    <span className="cgroup-path mono" title={summary.path}>
                      {shortCgroupLabel(summary.path)}
                    </span>
                    <span className="pill pill-muted mono">{processes.length} proc</span>
                    {summary.gpu_active && (
                      <span className="badge-gpu" title="Holds /dev/dxg or /dev/nvidia* FD">
                        GPU /dev/dxg
                      </span>
                    )}
                  </span>

                  <span className="cgroup-right mono">
                    <span>{formatKb(summary.mem_kb)}</span>
                    <span className="muted">{formatPct(summary.cpu_pct)} CPU</span>
                  </span>
                </button>

                {!isCollapsed && (
                  <div className="proc-table-wrap">
                    <table className="proc-table">
                      <thead>
                        <tr>
                          <th style={{ width: "76px" }}>PID</th>
                          <th>Process / Command</th>
                          <th className="num" style={{ width: "136px" }}>
                            Memory
                          </th>
                          <th className="num" style={{ width: "110px" }}>
                            Priv Dirty
                          </th>
                          <th className="num" style={{ width: "92px" }}>
                            Swap
                          </th>
                          <th className="num" style={{ width: "80px" }}>
                            CPU
                          </th>
                          <th style={{ width: "72px" }}>GPU</th>
                        </tr>
                      </thead>
                      <tbody>
                        {processes.map((proc) => {
                          const isSelected =
                            selected?.distro === snapshot.distro &&
                            selected.process.pid === proc.pid;
                          return (
                            <tr
                              key={proc.pid}
                              className={isSelected ? "proc-row-selected" : "proc-row"}
                              onClick={() =>
                                onSelectProcess({ distro: snapshot.distro, process: proc })
                              }
                            >
                              <td className="mono muted">{proc.pid}</td>
                              <td className="cmd-cell" title={proc.cmdline}>
                                <span className="proc-name">{proc.name}</span>
                                <span className="proc-cmd mono">{proc.cmdline}</span>
                              </td>
                              <td className="num mono">
                                <span>{formatKb(proc.mem_kb)}</span>{" "}
                                <span
                                  className={`src-tag ${
                                    proc.mem_source === "pss" ? "src-pss" : "src-rss"
                                  }`}
                                  title={
                                    proc.mem_source === "pss"
                                      ? "Proportional Set Size (smaps_rollup)"
                                      : "Resident Set Size fallback (statm)"
                                  }
                                >
                                  {proc.mem_source === "pss" ? "PSS" : "RSS"}
                                </span>
                              </td>
                              <td className="num mono muted">
                                {formatKb(proc.private_dirty_kb)}
                              </td>
                              <td className="num mono muted">
                                {proc.swap_pss_kb && proc.swap_pss_kb > 0
                                  ? formatKb(proc.swap_pss_kb)
                                  : "0"}
                              </td>
                              <td className="num mono">{formatPct(proc.cpu_pct)}</td>
                              <td>
                                {proc.gpu_active ? (
                                  <span className="badge-gpu badge-gpu-sm">GPU</span>
                                ) : (
                                  <span className="muted">—</span>
                                )}
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}
