import { useState } from "react";
import { Check, Copy, X } from "lucide-react";
import type { CellSelection } from "../lib/types";
import { cellText, copyText, tryPrettyJson } from "../lib/format";

interface Props {
  cell: CellSelection;
  onClose: () => void;
}

function typeLabel(v: CellSelection["value"]): string {
  if (v === null) return "NULL";
  if (typeof v === "number") return Number.isInteger(v) ? "INTEGER" : "REAL";
  if (typeof v === "string" && v.startsWith("<BLOB:")) return "BLOB";
  return "TEXT";
}

export function CellInspector({ cell, onClose }: Props) {
  const [copied, setCopied] = useState(false);
  const pretty = tryPrettyJson(cell.value);
  const text = pretty ?? cellText(cell.value);

  const copy = async () => {
    try {
      await copyText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1200);
    } catch {
      /* clipboard unavailable: nothing useful to do */
    }
  };

  return (
    <aside className="flex h-full w-96 shrink-0 flex-col border-l border-zinc-800 bg-zinc-900">
      <div className="flex items-center gap-2 border-b border-zinc-800 px-3 py-2">
        <div className="min-w-0 flex-1">
          <div className="mono truncate text-sm font-semibold text-zinc-100" title={cell.column}>
            {cell.column}
          </div>
          <div className="text-xs text-zinc-500">
            Row {cell.rowIndex + 1} · {typeLabel(cell.value)}
            {typeof cell.value === "string" && ` · ${cell.value.length} chars`}
            {pretty && " · JSON"}
          </div>
        </div>
        <button onClick={copy} className="rounded p-1.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100" title="Copy value">
          {copied ? <Check size={16} className="text-emerald-400" /> : <Copy size={16} />}
        </button>
        <button onClick={onClose} className="rounded p-1.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100" title="Close">
          <X size={16} />
        </button>
      </div>
      <pre
        className={`mono m-0 min-h-0 flex-1 overflow-auto p-3 text-xs break-words whitespace-pre-wrap ${
          cell.value === null ? "text-zinc-600 italic" : "text-zinc-200"
        }`}
      >
        {text}
      </pre>
    </aside>
  );
}
