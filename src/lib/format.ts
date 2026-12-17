import type { JsonValue, McpInfo } from "./types";

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(v >= 10 ? 0 : 1)} ${units[i]}`;
}

export function cellText(v: JsonValue): string {
  if (v === null) return "NULL";
  if (typeof v === "string") return v;
  return JSON.stringify(v);
}

/** Pretty-prints JSON text; returns null when the text is not a JSON object/array. */
export function tryPrettyJson(v: JsonValue): string | null {
  if (typeof v === "object" && v !== null) return JSON.stringify(v, null, 2);
  if (typeof v !== "string") return null;
  const t = v.trim();
  if (!(t.startsWith("{") || t.startsWith("["))) return null;
  try {
    return JSON.stringify(JSON.parse(t), null, 2);
  } catch {
    return null;
  }
}

export function mcpConfigJson(info: McpInfo): string {
  return JSON.stringify(
    {
      mcpServers: {
        "sqlite-viewer": {
          url: info.url,
          headers: { Authorization: `Bearer ${info.token}` },
        },
      },
    },
    null,
    2,
  );
}

/** Claude Desktop cannot use URL servers directly; it bridges through mcp-remote. */
export function mcpConfigClaudeDesktopJson(info: McpInfo): string {
  return JSON.stringify(
    {
      mcpServers: {
        "sqlite-viewer": {
          command: "npx",
          args: ["mcp-remote", info.url, "--header", `Authorization: Bearer ${info.token}`],
        },
      },
    },
    null,
    2,
  );
}

export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    if (!ok) throw new Error("Clipboard is not available");
  }
}

/** Folder part of a file path (handles / and \\ separators). Empty string when there is none. */
export function dirname(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  if (i < 0) return "";
  return i === 0 ? path.slice(0, 1) : path.slice(0, i);
}

export const DB_EXTENSIONS = ["db", "sqlite", "sqlite3", "db3", "s3db"];

export function isDbPath(path: string): boolean {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  return DB_EXTENSIONS.includes(ext);
}
