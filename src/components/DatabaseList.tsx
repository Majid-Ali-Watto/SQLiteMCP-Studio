import { Database, EyeOff, ShieldAlert, ShieldCheck, X } from "lucide-react";
import type { OpenDatabase } from "../lib/types";

interface Props {
  dbs: OpenDatabase[];
  activeId: number | null;
  onActivate: (id: number) => void;
  onClose: (id: number) => void;
}

/** MCP access of one database, as a small icon + tooltip. */
function accessBadge(db: OpenDatabase) {
  if (!db.mcp_exposed) {
    return { Icon: EyeOff, cls: "text-zinc-500", label: "Hidden from MCP clients" };
  }
  if (db.mcp_read_only) {
    return { Icon: ShieldCheck, cls: "text-emerald-400", label: "Shared with MCP clients (read-only)" };
  }
  return { Icon: ShieldAlert, cls: "text-amber-400", label: "Shared with MCP clients (read-write)" };
}

export function DatabaseList({ dbs, activeId, onActivate, onClose }: Props) {
  if (dbs.length === 0) return null;
  return (
    <div className="max-h-52 shrink-0 overflow-y-auto border-b border-zinc-800 py-1">
      <div className="flex items-center gap-1 px-3 py-1 text-xs font-semibold tracking-wide text-zinc-400 uppercase">
        Databases <span className="text-zinc-600">{dbs.length}</span>
      </div>
      {dbs.map((db) => {
        const active = db.id === activeId;
        const { Icon, cls, label } = accessBadge(db);
        return (
          <div
            key={db.id}
            className={`group flex items-center gap-2 pr-1 pl-3 text-sm ${
              active ? "bg-sky-900/40" : "hover:bg-zinc-800/70"
            }`}
          >
            <button
              onClick={() => onActivate(db.id)}
              className="flex min-w-0 flex-1 items-center gap-2 py-1 text-left"
              title={db.path}
            >
              <Database size={14} className={active ? "text-sky-300" : "text-zinc-500"} />
              <span className={`truncate ${active ? "font-semibold text-sky-100" : "text-zinc-200"}`}>{db.alias}</span>
            </button>
            <span title={label} aria-label={label}>
              <Icon size={14} className={cls} />
            </span>
            <button
              onClick={() => onClose(db.id)}
              title={`Close ${db.alias}`}
              aria-label={`Close ${db.alias}`}
              className="rounded p-1 text-zinc-500 opacity-0 group-hover:opacity-100 hover:bg-zinc-700 hover:text-zinc-100 focus:opacity-100"
            >
              <X size={13} />
            </button>
          </div>
        );
      })}
    </div>
  );
}

