import { isMap, parseDocument } from "yaml";

export type ConfigFile = "wsl" | "wslc";

export interface ConfigDocument {
  text: string;
  revision: string | null;
}

export const files = {
  wsl: {
    title: "WSL 2 virtual machine",
    path: "%USERPROFILE%\\.wslconfig",
    format: "INI",
    example: "[wsl2]\nmemory=8GB\nprocessors=4\n",
    hint: "Changes apply after WSL fully stops and starts again.",
  },
  wslc: {
    title: "Container sessions",
    path: "%LOCALAPPDATA%\\wslc\\settings.yaml",
    format: "YAML",
    example: "session:\n  memorySize: 8GB\n  cpuCount: 4\n",
    hint: "CPU and memory changes apply to new wslc sessions.",
  },
};

interface Inspection {
  memory?: string;
  cpu?: string;
  error?: string;
}

// Read settings for comparison only. Saving always uses the original editor text.
function inspectIni(text: string): Inspection {
  let section = "";
  const result: Inspection = {};
  for (const [i, line] of text.split("\n").entries()) {
    const body = line.trim();
    if (!body || /^[#;]/.test(body)) continue;
    const header = /^\[([^\]]+)\]\s*(?:[#;].*)?$/.exec(body);
    if (header && header[1].trim()) {
      section = header[1].trim().toLowerCase();
      continue;
    }
    const equals = body.indexOf("=");
    if (!section || equals <= 0 || body.startsWith("[")) {
      return { error: `Line ${i + 1} needs a [section] or a key=value entry under a section.` };
    }
    if (section !== "wsl2") continue;
    const key = body.slice(0, equals).trim().toLowerCase();
    const value = body
      .slice(equals + 1)
      .split(/[#;]/, 1)[0]
      .trim();
    if (key === "memory") result.memory = value;
    if (key === "processors") result.cpu = value;
  }
  return result;
}

function inspectYaml(text: string): Inspection {
  const doc = parseDocument(text, { prettyErrors: true });
  if (doc.errors.length) return { error: doc.errors[0].message.split("\n")[0] };
  if (doc.contents !== null && !isMap(doc.contents)) {
    return { error: "Use a YAML mapping with named settings." };
  }
  const session = doc.get("session");
  if (session == null) return {};
  if (!isMap(session)) return { error: "Use an indented mapping for the session settings." };
  const value = (key: string) => {
    const v = session.get(key);
    return typeof v === "string" || typeof v === "number" ? String(v) : undefined;
  };
  return { memory: value("memorySize"), cpu: value("cpuCount") };
}

export function inspectConfig(file: ConfigFile, text: string): Inspection {
  if (text.includes("\0")) return { error: "Remove the NUL character before saving." };
  if (new TextEncoder().encode(text).length > 256 * 1024) {
    return { error: "Configuration exceeds 256 KiB." };
  }
  try {
    return file === "wsl" ? inspectIni(text) : inspectYaml(text);
  } catch {
    return { error: "Unable to parse this configuration." };
  }
}
