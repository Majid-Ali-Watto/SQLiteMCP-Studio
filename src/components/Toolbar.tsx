import { Database, FolderOpen, RefreshCw } from "lucide-react";
import type { OpenDatabase } from "../lib/types";
import { formatBytes } from "../lib/format";

interface Props {
  db: OpenDatabase | null;
  loading: boolean;
  dragging: boolean;
  onOpen: () => void;
  onRefresh: () => void;
}

export function Toolbar({ db, loading, dragging, onOpen, onRefresh }: Props) {
  return (
    <header
      className={`flex h-12 shrink-0 items-center gap-3 border-b px-3 ${
        dragging ? "border-sky-500 bg-sky-950/40" : "border-zinc-800 bg-zinc-900"
      }`}
    >
      <div className="flex items-center gap-2 pr-2 font-semibold text-zinc-100">
        <Database size={18} className="text-sky-400" />
        <span className="hidden sm:inline">SQLiteMCP Studio</span>
      </div>
      <button
        onClick={onOpen}
        className="flex items-center gap-2 rounded-md bg-sky-600 px-3 py-1.5 text-sm font-medium text-white hover:bg-sky-500"
      >
        <FolderOpen size={16} />
        Open Database
      </button>
      <button
        onClick={onRefresh}
        disabled={!db || loading}
        title="Refresh schema and data"
        className="flex items-center gap-2 rounded-md border border-zinc-700 px-3 py-1.5 text-sm text-zinc-200 hover:bg-zinc-800 disabled:opacity-40"
      >
        <RefreshCw size={16} className={loading ? "animate-spin" : ""} />
        Refresh
      </button>
      <div className="mono min-w-0 flex-1 truncate text-xs text-zinc-400" title={db?.path}>
        {dragging
          ? "Drop a .db / .sqlite file to open it"
          : db
            ? `${db.path}  ·  ${formatBytes(db.file_size)}`
            : "No database open. Click Open Database or drop files here."}
      </div>
    </header>
  );
}
