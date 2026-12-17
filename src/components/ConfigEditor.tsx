import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { files, inspectConfig, type ConfigDocument, type ConfigFile } from "../config";

// Browser preview lasts until the tab reloads and never invokes desktop commands.
const samples: Record<ConfigFile, ConfigDocument> = {
  wsl: {
    text: "# Shared by WSL 2 distros\n" + files.wsl.example + "swap=2GB\n",
    revision: "preview",
  },
  wslc: { text: "session:\n  memorySize: 4GB\n  cpuCount: 2\n", revision: "preview" },
};

function useConfig(file: ConfigFile, preview: boolean) {
  const [source, setSource] = useState<ConfigDocument | null>(null);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState<"loading" | "saving" | null>("loading");
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const [confirm, setConfirm] = useState<"reload" | "clear" | null>(null);
  const dirty = source !== null && source.text !== draft;
  const inspection = useMemo(() => inspectConfig(file, draft), [file, draft]);

  const load = useCallback(
    async (signal?: AbortSignal) => {
      setBusy("loading");
      setError("");
      setSaved(false);
      setConfirm(null);
      try {
        const next = preview
          ? samples[file]
          : await invoke<ConfigDocument>("read_config", { file });
        if (signal?.aborted) return;
        setSource(next);
        setDraft(next.text);
      } catch (err) {
        if (!signal?.aborted) setError(String(err));
      } finally {
        if (!signal?.aborted) setBusy(null);
      }
    },
    [file, preview],
  );

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  function edit(value: string) {
    setDraft(value);
    setConfirm(null);
    setError("");
    setSaved(false);
  }

  function reload() {
    if (dirty && confirm !== "reload") setConfirm("reload");
    else void load();
  }

  const canSave = dirty && !busy && !inspection.error;
  async function save() {
    if (!source || !canSave) return;
    if (!draft.trim() && confirm !== "clear") {
      setConfirm("clear");
      return;
    }
    setError("");
    setConfirm(null);
    setBusy("saving");
    try {
      const next = preview
        ? { text: draft, revision: "preview" }
        : await invoke<ConfigDocument>("save_config", {
            file,
            revision: source.revision,
            text: draft,
          });
      if (preview) samples[file] = next;
      setSource(next);
      setDraft(next.text);
      setSaved(true);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(null);
    }
  }

  return {
    file,
    source,
    draft,
    dirty,
    inspection,
    error,
    busy,
    saved,
    edit,
    reload,
    save,
    canSave,
    confirm,
    cancel: () => setConfirm(null),
  };
}

function ConfigPane({ editor }: { editor: ReturnType<typeof useConfig> }) {
  const { file, source, draft, inspection, busy, dirty, saved, confirm, error } = editor;
  const info = files[file];
  const missing = source?.revision === null;
  function status() {
    if (busy === "loading") return "Loading…";
    if (busy === "saving") return "Saving…";
    if (!source) return "Unavailable";
    if (dirty) return "Unsaved";
    if (saved) return "Saved";
    return missing ? "New file" : "Loaded";
  }

  return (
    <section className="config-pane" aria-label={info.title}>
      <div className="config-heading">
        <h3 className="card-title">{info.title}</h3>
        <span
          role="status"
          className={`pill ${dirty ? "pill-warn" : saved ? "pill-active" : "pill-muted"}`}
        >
          {status()}
        </span>
      </div>
      <label className="mono muted" htmlFor={file}>
        {info.path}
      </label>
      <div className="config-values">
        <span>
          Memory{" "}
          <strong>{!source || inspection.error ? "—" : inspection.memory || "Default"}</strong>
        </span>
        <span>
          Processors{" "}
          <strong>{!source || inspection.error ? "—" : inspection.cpu || "Default"}</strong>
        </span>
      </div>
      <textarea
        id={file}
        className="mono"
        value={draft}
        disabled={!source || !!busy}
        spellCheck={false}
        autoComplete="off"
        wrap="off"
        aria-invalid={!!inspection.error}
        aria-describedby={`${file}-help`}
        placeholder={missing ? "Type settings or insert an example." : ""}
        onChange={(e) => editor.edit(e.target.value)}
        onKeyDown={(e) => {
          if (e.ctrlKey && e.key.toLowerCase() === "s") {
            e.preventDefault();
            if (!confirm) void editor.save();
          }
        }}
      />
      <div id={`${file}-help`} className="config-help">
        {error || inspection.error ? (
          <span role="alert" className="accent-amber">
            {error || inspection.error}
          </span>
        ) : (
          info.hint
        )}
      </div>
      <div className="config-actions">
        {confirm ? (
          <>
            <button className="btn" onClick={editor.cancel}>
              Cancel
            </button>
            <button
              className="btn btn-warn"
              onClick={confirm === "reload" ? editor.reload : editor.save}
            >
              {confirm === "reload" ? "Discard edits and reload" : "Save empty file"}
            </button>
          </>
        ) : (
          <>
            {source && !draft ? (
              <button
                className="btn btn-ghost"
                disabled={!!busy}
                onClick={() => editor.edit(info.example)}
              >
                Insert example
              </button>
            ) : (
              <span className="mono muted">{info.format}</span>
            )}
            <button className="btn" disabled={!!busy} onClick={editor.reload}>
              Reload
            </button>
            <button className="btn btn-emerald" disabled={!editor.canSave} onClick={editor.save}>
              {missing ? "Create file" : "Save"}
            </button>
          </>
        )}
      </div>
    </section>
  );
}

export default function ConfigEditor({
  preview,
  onClose,
}: {
  preview: boolean;
  onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const wsl = useConfig("wsl", preview);
  const wslc = useConfig("wslc", preview);
  const dirty = wsl.dirty || wslc.dirty;
  const saving = wsl.busy === "saving" || wslc.busy === "saving";
  const [closing, setClosing] = useState(false);

  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);

  useEffect(() => {
    if (!dirty) {
      setClosing(false);
      return;
    }
    if (preview) {
      const warn = (event: BeforeUnloadEvent) => {
        event.preventDefault();
        event.returnValue = true;
      };
      window.addEventListener("beforeunload", warn);
      return () => window.removeEventListener("beforeunload", warn);
    }
    // Closing the main window normally destroys the entire webview.
    const unlisten = getCurrentWindow().onCloseRequested((event) => {
      event.preventDefault();
      setClosing(true);
    });
    return () => {
      void unlisten.then((stop) => stop());
    };
  }, [dirty, preview]);

  function requestClose() {
    if (saving) return;
    if (dirty) setClosing(true);
    else onClose();
  }

  return (
    <dialog
      ref={dialog}
      className="config-dialog card"
      aria-labelledby="config-title"
      onCancel={(event) => {
        event.preventDefault();
        requestClose();
      }}
    >
      <div className="config-heading">
        <div>
          <h2 className="brand-title" id="config-title">
            Configuration
          </h2>
          <p className="card-subtitle">
            {preview
              ? "Preview only. Changes stay in this tab until you reload it."
              : "Save each file separately. WSLPlane won’t start or stop any sessions."}
          </p>
        </div>
        <button className="btn" disabled={saving} onClick={requestClose}>
          Close
        </button>
      </div>
      <div className="config-grid">
        <ConfigPane editor={wsl} />
        <ConfigPane editor={wslc} />
      </div>
      {closing && dirty ? (
        <div className="config-actions" role="alert">
          <strong className="accent-amber">Discard unsaved changes?</strong>
          <button className="btn" onClick={() => setClosing(false)}>
            Keep editing
          </button>
          <button className="btn btn-danger-outline" disabled={saving} onClick={onClose}>
            Discard and close
          </button>
        </div>
      ) : (
        <p className="card-subtitle">
          Ctrl+S saves the focused file. Syntax checks don’t verify every setting or value.
        </p>
      )}
    </dialog>
  );
}
