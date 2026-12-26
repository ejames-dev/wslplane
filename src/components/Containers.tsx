import { invoke } from "@tauri-apps/api/core";
import { Fragment, useEffect, useState } from "react";

interface Container {
  id: string;
  name: string;
  image: string;
  state: string;
  stats: { cpu: string; memory: string; pids: number } | null;
}

interface Snapshot {
  containers: Container[];
  events: { time: number; id: string; action: string }[];
  warnings: string[];
}

type Action = "start" | "stop" | "restart" | "logs";

function sample(): Snapshot {
  const api = "ac32".repeat(16);
  const job = "be17".repeat(16);
  const now = Math.floor(Date.now() / 1000);
  return {
    containers: [
      {
        id: api,
        name: "api",
        image: "node:22",
        state: "running",
        stats: { cpu: "2.41%", memory: "184 MiB / 2 GiB", pids: 11 },
      },
      { id: job, name: "worker", image: "python:3.12", state: "exited", stats: null },
    ],
    events: [
      { time: now - 24, id: job, action: "die" },
      { time: now - 118, id: api, action: "start" },
    ],
    warnings: [],
  };
}

export function Containers({ preview }: { preview: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <section className="card" aria-label="WSL containers">
      <button
        className="container-toggle card-title"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <span aria-hidden="true">{open ? "▾" : "▸"}</span> WSL containers
        <span className="card-subtitle">{open ? "Hide" : "Inspect existing sessions"}</span>
      </button>
      {open && <Sessions preview={preview} />}
    </section>
  );
}

function Sessions({ preview }: { preview: boolean }) {
  const [sessions, setSessions] = useState<string[] | null>(null);
  const [selected, setSelected] = useState("");
  const [error, setError] = useState("");
  const [scan, setScan] = useState(0);

  useEffect(() => {
    let active = true;
    const result = preview
      ? Promise.resolve(["Sample session"])
      : invoke<string[]>("list_container_sessions");
    result
      .then((names) => {
        if (!active) return;
        setSessions(names);
        setSelected((prev) => (names.includes(prev) ? prev : (names[0] ?? "")));
      })
      .catch((err) => {
        if (active) setError(String(err));
      });
    return () => {
      active = false;
    };
  }, [preview, scan]);

  return (
    <>
      <div className="container-tools">
        {error ? (
          <span role="alert" className="accent-amber">
            {error}
          </span>
        ) : !sessions ? (
          "Looking for existing sessions…"
        ) : !sessions.length ? (
          "No active container sessions."
        ) : (
          <label>
            Session{" "}
            <select
              className="btn btn-sm"
              value={selected}
              onChange={(e) => setSelected(e.target.value)}
            >
              {sessions.map((s) => (
                <option key={s}>{s}</option>
              ))}
            </select>
          </label>
        )}
        <button
          className="btn btn-sm"
          disabled={!sessions && !error}
          onClick={() => {
            setSessions(null);
            setError("");
            setScan(scan + 1);
          }}
        >
          Rescan sessions
        </button>
      </div>
      {sessions && selected && <SessionView key={selected} session={selected} preview={preview} />}
    </>
  );
}

function SessionView({ session, preview }: { session: string; preview: boolean }) {
  const [data, setData] = useState<Snapshot | null>(() => (preview ? sample() : null));
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [logs, setLogs] = useState<{ id: string; text: string } | null>(null);
  const [pending, setPending] = useState<{ target: Container; action: Action } | null>(null);

  useEffect(() => {
    if (preview || busy) return;
    let active = true;
    let timer: number;
    async function poll() {
      try {
        const next = await invoke<Snapshot>("get_container_snapshot", { session });
        if (!active) return;
        setData(next);
        setPending((p) =>
          p &&
          next.containers.some(
            (c) => c.id === p.target.id && c.state === p.target.state && c.name === p.target.name,
          )
            ? p
            : null,
        );
      } catch (err) {
        if (!active) return;
        setError(String(err));
        setData(null);
        setPending(null);
        return;
      }
      timer = window.setTimeout(poll, 5000);
    }
    void poll();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [preview, session, busy]);

  async function execute(target: Container, action: Action) {
    setPending(null);
    setLogs(null);
    setBusy(true);
    setMessage("");
    try {
      if (preview) {
        if (action === "logs") {
          setLogs({
            id: target.id,
            text:
              "[Preview] " +
              (target.state === "running" ? "Listening on port 3000" : "Job completed"),
          });
        } else {
          setMessage(`[Preview] Would ${action} ${target.name}.`);
        }
        return;
      }
      const text = await invoke<string>("container_action", { session, id: target.id, action });
      if (action === "logs") setLogs({ id: target.id, text });
      else setMessage(`${target.name} · ${action} completed.`);
    } catch (err) {
      setMessage(String(err));
    } finally {
      setBusy(false);
    }
  }

  if (error)
    return (
      <p className="accent-amber" role="alert">
        {error} Rescan sessions to retry.
      </p>
    );
  if (!data) return <p className="muted">Reading container stats…</p>;

  return (
    <>
      {data.warnings.map((w) => (
        <p key={w} className="accent-amber">
          {w}
        </p>
      ))}
      {data.containers.length === 0 ? (
        <p className="muted">No containers in this session.</p>
      ) : (
        <div className="proc-table-wrap">
          <table className="proc-table container-table" aria-label="Containers">
            <thead>
              <tr>
                <th>Container</th>
                <th>State</th>
                <th className="num">CPU</th>
                <th className="num">Memory / limit</th>
                <th className="num">PIDs</th>
                <th>Actions</th>
              </tr>
            </thead>
            <tbody>
              {data.containers.map((c) => (
                <Fragment key={c.id}>
                  <tr>
                    <td title={c.id}>
                      <strong>{c.name}</strong>
                      <div className="muted mono">{c.image}</div>
                    </td>
                    <td>
                      <span
                        className={`pill ${c.state === "running" ? "pill-active" : "pill-idle"}`}
                      >
                        {c.state}
                      </span>
                    </td>
                    <td className="num mono">{c.stats?.cpu ?? "—"}</td>
                    <td className="num mono">{c.stats?.memory ?? "—"}</td>
                    <td className="num mono">{c.stats?.pids ?? "—"}</td>
                    <td>
                      <div className="confirm-group">
                        <button
                          className="btn btn-sm"
                          disabled={busy}
                          onClick={() =>
                            logs?.id === c.id ? setLogs(null) : void execute(c, "logs")
                          }
                        >
                          {logs?.id === c.id ? "Close logs" : "Logs"}
                        </button>
                        {c.state === "running" && (
                          <>
                            <button
                              className="btn btn-sm"
                              disabled={busy}
                              onClick={() => setPending({ target: c, action: "restart" })}
                            >
                              Restart
                            </button>
                            <button
                              className="btn btn-sm btn-warn"
                              disabled={busy}
                              onClick={() => setPending({ target: c, action: "stop" })}
                            >
                              Stop
                            </button>
                          </>
                        )}
                        {["created", "exited"].includes(c.state) && (
                          <button
                            className="btn btn-sm btn-emerald"
                            disabled={busy}
                            onClick={() => setPending({ target: c, action: "start" })}
                          >
                            Start
                          </button>
                        )}
                      </div>
                    </td>
                  </tr>
                  {pending?.target.id === c.id && (
                    <tr>
                      <td colSpan={6}>
                        <div className="confirm-group">
                          <span>
                            Confirm {pending.action} for <strong>{c.name}</strong> (
                            {c.id.slice(0, 12)})?
                          </span>
                          <button
                            className="btn btn-sm btn-warn"
                            onClick={() => void execute(c, pending.action)}
                          >
                            Confirm {pending.action}
                          </button>
                          <button className="btn btn-sm" onClick={() => setPending(null)}>
                            Cancel
                          </button>
                        </div>
                      </td>
                    </tr>
                  )}
                  {logs?.id === c.id && (
                    <tr>
                      <td colSpan={6}>
                        <strong>{c.name} · last 100 log lines</strong>
                        <pre className="container-logs mono">{logs.text || "No log output."}</pre>
                      </td>
                    </tr>
                  )}
                </Fragment>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {(busy || message) && <p role="status">{busy ? "Waiting for wslc…" : message}</p>}
      <details className="container-events">
        <summary>
          Recent events · last 5 minutes (
          {data.events.length === 20 ? "latest 20" : data.events.length})
        </summary>
        {data.events.map((event, i) => (
          <div key={i}>
            <time className="mono muted">{new Date(event.time * 1000).toLocaleTimeString()}</time>{" "}
            <strong>
              {data.containers.find((c) => c.id === event.id)?.name ?? event.id.slice(0, 12)}
            </strong>{" "}
            {event.action}
          </div>
        ))}
      </details>
    </>
  );
}
