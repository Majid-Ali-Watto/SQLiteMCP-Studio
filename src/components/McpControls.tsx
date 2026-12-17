import { useEffect, useRef, useState } from "react";
import { confirm } from "@tauri-apps/plugin-dialog";
import { Check, ChevronUp, Copy, KeyRound } from "lucide-react";
import type { McpInfo, OpenDatabase } from "../lib/types";

interface Props {
  info: McpInfo | null;
  /** The database shown in the workspace; its access switches live here. */
  db: OpenDatabase | null;
  onServerEnabled: (enabled: boolean) => Promise<void>;
  onDbAccess: (exposed: boolean, readOnly: boolean) => Promise<void>;
  onCopyConfig: (variant: "default" | "claude-desktop") => Promise<void>;
  onCopyUrl: () => Promise<void>;
  onRegenerateToken: () => Promise<void>;
}

export function McpControls({
  info,
  db,
  onServerEnabled,
  onDbAccess,
  onCopyConfig,
  onCopyUrl,
  onRegenerateToken,
}: Props) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menuOpen) return;
    const close = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node)) setMenuOpen(false);
    };
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, [menuOpen]);

  if (!info) return <span className="text-xs text-zinc-500">MCP: …</span>;

  const failed = info.error !== null;
  const live = info.enabled && info.running;
  const label = failed ? "MCP: ERROR" : live ? "MCP: ON" : info.enabled ? "MCP: STARTING" : "MCP: OFF";
  const dot = failed ? "bg-red-500" : live ? "bg-emerald-400" : info.enabled ? "bg-amber-400" : "bg-zinc-500";

  const toggleShared = () => {
    if (db) void onDbAccess(!db.mcp_exposed, db.mcp_read_only);
  };

  const toggleReadWrite = async () => {
    if (!db) return;
    if (db.mcp_read_only) {
      const ok = await confirm(
        `Read-Write lets connected AI clients run INSERT, UPDATE and DELETE on "${db.alias}".\n\nEnable Read-Write for this database until you turn it off or restart the app?`,
        { title: "Enable Read-Write?", kind: "warning" },
      );
      if (!ok) return;
    }
    await onDbAccess(db.mcp_exposed, !db.mcp_read_only);
  };

  const copy = async () => {
    await onCopyConfig("default");
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  };

  return (
    <div className="flex items-center gap-3">
      <button
        onClick={() => void onServerEnabled(!info.enabled)}
        title={
          failed
            ? (info.error ?? "")
            : info.enabled
              ? "Click to switch the MCP server off for all databases"
              : "Click to switch the MCP server on"
        }
        className="flex items-center gap-2 rounded px-2 py-0.5 text-xs font-semibold hover:bg-zinc-800"
      >
        <span className={`h-2 w-2 rounded-full ${dot} ${live ? "shadow-[0_0_6px] shadow-emerald-400" : ""}`} />
        {label}
        <span className="mono font-normal text-zinc-500">:{info.port}</span>
      </button>

      {db && (
        <div className="flex items-center gap-1 border-l border-zinc-800 pl-3">
          <span className="mono max-w-40 truncate text-xs text-zinc-400" title={`MCP access for ${db.alias}`}>
            {db.alias}
          </span>
          <Switch
            label={db.mcp_exposed ? "Shared" : "Hidden"}
            title={
              db.mcp_exposed
                ? "MCP clients can see this database. Click to hide it."
                : "MCP clients cannot see this database. Click to share it."
            }
            checked={db.mcp_exposed}
            tone="sky"
            onClick={toggleShared}
          />
          <Switch
            label={db.mcp_read_only ? "Read-Only" : "Read-Write"}
            title={
              db.mcp_read_only
                ? "AI clients can only read this database. Click to allow writes."
                : "AI clients can write to this database. Click to return to read-only."
            }
            checked={!db.mcp_read_only}
            tone="amber"
            disabled={!db.mcp_exposed}
            onClick={() => void toggleReadWrite()}
          />
        </div>
      )}

      <div className="relative flex" ref={menuRef}>
        <button
          onClick={() => void copy()}
          className="flex items-center gap-1.5 rounded-l border border-zinc-700 px-2 py-0.5 text-xs text-zinc-200 hover:bg-zinc-800"
        >
          {copied ? <Check size={13} className="text-emerald-400" /> : <Copy size={13} />}
          Copy MCP Config
        </button>
        <button
          onClick={() => setMenuOpen((o) => !o)}
          className="rounded-r border border-l-0 border-zinc-700 px-1 text-zinc-300 hover:bg-zinc-800"
          aria-label="More MCP options"
        >
          <ChevronUp size={14} />
        </button>
        {menuOpen && (
          <div className="absolute right-0 bottom-full mb-1 w-64 rounded-md border border-zinc-700 bg-zinc-900 py-1 text-xs shadow-xl">
            <MenuItem
              onClick={() => {
                setMenuOpen(false);
                void onCopyConfig("claude-desktop");
              }}
            >
              Copy config for Claude Desktop (mcp-remote)
            </MenuItem>
            <MenuItem
              onClick={() => {
                setMenuOpen(false);
                void onCopyUrl();
              }}
            >
              Copy server URL
            </MenuItem>
            <MenuItem
              onClick={() => {
                setMenuOpen(false);
                void onRegenerateToken();
              }}
            >
              <KeyRound size={13} className="mr-1.5 inline" />
              Regenerate token…
            </MenuItem>
          </div>
        )}
      </div>
    </div>
  );
}

function Switch({
  label,
  title,
  checked,
  tone,
  disabled = false,
  onClick,
}: {
  label: string;
  title: string;
  checked: boolean;
  tone: "sky" | "amber";
  disabled?: boolean;
  onClick: () => void;
}) {
  const on = tone === "sky" ? "bg-sky-500" : "bg-amber-500";
  const text = checked ? (tone === "sky" ? "text-sky-300" : "font-semibold text-amber-300") : "text-zinc-300";
  return (
    <button
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={title}
      disabled={disabled}
      onClick={onClick}
      className="flex items-center gap-2 rounded px-2 py-0.5 text-xs hover:bg-zinc-800 disabled:opacity-40 disabled:hover:bg-transparent"
    >
      <span className={`relative inline-block h-4 w-8 rounded-full transition-colors ${checked ? on : "bg-zinc-700"}`}>
        <span
          className={`absolute top-0.5 h-3 w-3 rounded-full bg-white transition-all ${checked ? "left-[18px]" : "left-0.5"}`}
        />
      </span>
      <span className={text}>{label}</span>
    </button>
  );
}

function MenuItem({ children, onClick }: { children: React.ReactNode; onClick: () => void }) {
  return (
    <button onClick={onClick} className="block w-full px-3 py-1.5 text-left text-zinc-200 hover:bg-zinc-800">
      {children}
    </button>
  );
}
