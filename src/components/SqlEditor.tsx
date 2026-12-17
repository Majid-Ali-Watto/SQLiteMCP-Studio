import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import CodeMirror from "@uiw/react-codemirror";
import { sql as sqlLang } from "@codemirror/lang-sql";
import { oneDark } from "@codemirror/theme-one-dark";
import { keymap } from "@codemirror/view";
import { Prec } from "@codemirror/state";
import { AlertTriangle, Clock, Play } from "lucide-react";
import { api } from "../lib/api";
import { useDragResize } from "../hooks/useDragResize";
import type { CellSelection, QueryResult, Schema } from "../lib/types";
import { DataGrid } from "./DataGrid";
import { CellInspector } from "./CellInspector";

const DEFAULT_SQL = "-- Ctrl/Cmd + Enter to run\nSELECT name, type FROM sqlite_master;\n";

interface Props {
  dbId: number;
  schema: Schema | null;
  onRowCount: (n: number | null) => void;
  /** Called after a statement that changed data, so the app can refresh. */
  onMutated: () => void;
}

export function SqlEditor({ dbId, schema, onRowCount, onMutated }: Props) {
  const [text, setText] = useState(DEFAULT_SQL);
  const [result, setResult] = useState<QueryResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [running, setRunning] = useState(false);
  const [cell, setCell] = useState<CellSelection | null>(null);
  const { size: editorHeight, onPointerDown } = useDragResize(220, 80, 600, "y");

  const run = useCallback(async () => {
    if (running || !text.trim()) return;
    setRunning(true);
    setError(null);
    setCell(null);
    try {
      const r = await api.runSqlQuery(dbId, text);
      setResult(r);
      onRowCount(r.returns_rows ? r.rows.length : null);
      if (r.rows_affected > 0 || !r.returns_rows) onMutated();
    } catch (e) {
      setError((e as Error).message);
      setResult(null);
      onRowCount(null);
    } finally {
      setRunning(false);
    }
  }, [dbId, running, text, onRowCount, onMutated]);

  // The CodeMirror keymap is created once; it must always call the latest `run`.
  const runRef = useRef(run);
  useEffect(() => {
    runRef.current = run;
  }, [run]);

  const extensions = useMemo(() => {
    const cmSchema: Record<string, string[]> = {};
    for (const t of [...(schema?.tables ?? []), ...(schema?.views ?? [])]) {
      cmSchema[t.name] = t.columns.map((c) => c.name);
    }
    return [
      sqlLang({ schema: cmSchema, upperCaseKeywords: true }),
      Prec.highest(
        keymap.of([
          {
            key: "Mod-Enter",
            run: () => {
              void runRef.current();
              return true;
            },
          },
        ]),
      ),
    ];
  }, [schema]);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 items-center gap-3 border-b border-zinc-800 bg-zinc-900 px-3 py-1.5">
        <button
          onClick={() => void run()}
          disabled={running}
          className="flex items-center gap-2 rounded-md bg-emerald-600 px-3 py-1 text-sm font-medium text-white hover:bg-emerald-500 disabled:opacity-40"
        >
          <Play size={14} />
          {running ? "Running…" : "Run"}
        </button>
        <span className="text-xs text-zinc-500">Ctrl/Cmd + Enter</span>
        <div className="flex-1" />
        {result && (
          <span className="mono flex items-center gap-1 rounded-full border border-zinc-700 bg-zinc-800 px-2.5 py-0.5 text-xs text-zinc-300">
            <Clock size={12} />
            {result.execution_time_ms} ms
          </span>
        )}
        {result && !result.returns_rows && (
          <span className="mono rounded-full border border-emerald-800 bg-emerald-950 px-2.5 py-0.5 text-xs text-emerald-300">
            {result.rows_affected} row{result.rows_affected === 1 ? "" : "s"} affected
          </span>
        )}
      </div>

      <div style={{ height: editorHeight }} className="shrink-0 overflow-hidden">
        <CodeMirror
          value={text}
          onChange={setText}
          height="100%"
          theme={oneDark}
          extensions={extensions}
          basicSetup={{ lineNumbers: true, highlightActiveLine: true, autocompletion: true, foldGutter: false }}
        />
      </div>
      <div
        onPointerDown={onPointerDown}
        className="h-1.5 shrink-0 cursor-row-resize border-y border-zinc-800 bg-zinc-900 hover:bg-sky-700"
        role="separator"
        aria-orientation="horizontal"
      />

      {error && (
        <div className="flex items-start gap-2 border-b border-red-800 bg-red-950 px-3 py-2 text-sm text-red-200">
          <AlertTriangle size={16} className="mt-0.5 shrink-0" />
          <span className="mono min-w-0 break-words whitespace-pre-wrap">{error}</span>
        </div>
      )}
      {result?.truncated && (
        <div className="border-b border-amber-800 bg-amber-950 px-3 py-1.5 text-xs text-amber-200">
          Results truncated to the first {result.rows.length.toLocaleString()} rows.
        </div>
      )}

      <div className="flex min-h-0 flex-1">
        <div className="min-w-0 flex-1">
          {result?.returns_rows ? (
            <DataGrid
              columns={result.columns}
              rows={result.rows}
              selected={cell ? { rowIndex: cell.rowIndex, column: cell.column } : null}
              onCellClick={setCell}
            />
          ) : (
            !error && (
              <div className="flex h-full items-center justify-center text-sm text-zinc-600">
                {result ? "Statement executed." : "Results appear here."}
              </div>
            )
          )}
        </div>
        {cell && <CellInspector cell={cell} onClose={() => setCell(null)} />}
      </div>
    </div>
  );
}
