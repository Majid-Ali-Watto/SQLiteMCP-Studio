import type { McpInfo, OpenDatabase } from "../lib/types";
import { McpControls } from "./McpControls";

interface Props {
  db: OpenDatabase | null;
  rowCount: number | null;
  mcp: McpInfo | null;
  onServerEnabled: (enabled: boolean) => Promise<void>;
  onDbAccess: (exposed: boolean, readOnly: boolean) => Promise<void>;
  onCopyConfig: (variant: "default" | "claude-desktop") => Promise<void>;
  onCopyUrl: () => Promise<void>;
  onRegenerateToken: () => Promise<void>;
}

export function StatusBar({ db, rowCount, mcp, ...handlers }: Props) {
  return (
    <footer className="flex h-9 shrink-0 items-center justify-between border-t border-zinc-800 bg-zinc-900 px-3 text-xs text-zinc-400">
      <div className="mono flex items-center gap-4">
        <span>{rowCount === null ? "—" : `${rowCount.toLocaleString()} row${rowCount === 1 ? "" : "s"}`}</span>
        <span>{db ? `SQLite ${db.sqlite_version}` : "SQLite"}</span>
        {db && <span className="text-zinc-500">{db.file_name}</span>}
      </div>
      <McpControls info={mcp} db={db} {...handlers} />
    </footer>
  );
}
