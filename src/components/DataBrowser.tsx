import { useEffect, useState } from "react";
import { AlertTriangle, ChevronLeft, ChevronRight, Search, X } from "lucide-react";
import { api } from "../lib/api";
import { pickExportPath, type ExportFormat } from "../lib/exportFile";
import { PAGE_SIZES, getPageSize, setPageSize as savePageSize } from "../lib/prefs";
import type { ToastKind } from "../hooks/useToasts";
import type { CellSelection, Sort, TableData, TableInfo } from "../lib/types";
import { DataGrid } from "./DataGrid";
import { CellInspector } from "./CellInspector";
import { ExportButtons } from "./ExportButtons";

const SEARCH_DELAY_MS = 300;

interface Props {
  dbId: number;
  table: string | null;
  /** Schema of the table, to know whether its rows can be edited. */
  info: TableInfo | null;
  refreshKey: number;
  onTotalRows: (n: number | null) => void;
  notify: (kind: ToastKind, text: string) => void;
}

export function DataBrowser({ dbId, table, info, refreshKey, onTotalRows, notify }: Props) {
  const [pageSize, setPageSize] = useState(getPageSize);
  const [page, setPage] = useState(0);
  const [sort, setSort] = useState<Sort | null>(null);
  const [data, setData] = useState<TableData | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [cell, setCell] = useState<CellSelection | null>(null);
  const [reload, setReload] = useState(0);
  const [search, setSearch] = useState("");
  // The query only follows the search box after a short pause, so typing does not hit the database per key.
  const [query, setQuery] = useState("");

  // A different table starts from a clean slate.
  useEffect(() => {
    setPage(0);
    setSort(null);
    setCell(null);
    setData(null);
    setError(null);
    setSearch("");
    setQuery("");
  }, [dbId, table]);

  useEffect(() => {
    const id = window.setTimeout(() => {
      setQuery(search.trim());
      setPage(0);
    }, SEARCH_DELAY_MS);
    return () => window.clearTimeout(id);
  }, [search]);

  useEffect(() => {
    if (!table) {
      onTotalRows(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    api
      .getTableData(dbId, table, pageSize, page * pageSize, sort?.column, sort?.dir, query || undefined)
      .then((d) => {
        if (cancelled) return;
        setData(d);
        setError(null);
        onTotalRows(d.total_rows);
        // The last page may disappear after rows were deleted.
        const lastPage = Math.max(0, Math.ceil(d.total_rows / pageSize) - 1);
        if (page > lastPage) setPage(lastPage);
      })
      .catch((e: Error) => {
        if (cancelled) return;
        setError(e.message);
        setData(null);
        onTotalRows(null);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
    // onTotalRows is a stable setState wrapper from the parent.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [dbId, table, pageSize, page, sort, query, refreshKey, reload]);

  if (!table) {
    return (
      <div className="flex h-full items-center justify-center text-sm text-zinc-500">
        Select a table or view from the sidebar.
      </div>
    );
  }

  const total = data?.total_rows ?? 0;
  const pageCount = Math.max(1, Math.ceil(total / pageSize));
  const from = total === 0 ? 0 : page * pageSize + 1;
  const to = Math.min(total, (page + 1) * pageSize);

  const toggleSort = (column: string) => {
    setPage(0);
    setSort((s) => {
      if (!s || s.column !== column) return { column, dir: "ASC" };
      if (s.dir === "ASC") return { column, dir: "DESC" };
      return null;
    });
  };

  // Rows can be edited in place when the table has a primary key to identify them by.
  const keyColumns = info?.kind === "table" ? info.columns.filter((c) => c.pk > 0) : [];
  const editable = keyColumns.length > 0;
  const editHint = editable
    ? "Double-click a cell to edit"
    : info?.kind === "view"
      ? "Read-only: this is a view"
      : "Read-only: the table has no primary key";

  const editCell = async (rowIndex: number, column: string, value: string | null) => {
    const row = data?.rows[rowIndex];
    if (!data || !row) return;
    try {
      const key = keyColumns.map((c) => {
        const at = data.columns.indexOf(c.name);
        if (at < 0) throw new Error(`Key column '${c.name}' is not in the result`);
        return { column: c.name, value: row[at] };
      });
      await api.updateCell(dbId, table, key, column, value);
      setCell(null);
      setReload((n) => n + 1);
    } catch (e) {
      notify("error", (e as Error).message);
    }
  };

  const exportTable = async (format: ExportFormat) => {
    try {
      const path = await pickExportPath(table, format);
      if (!path) return;
      const n = await api.exportTable(dbId, table, path, format);
      notify("success", `Exported ${n.toLocaleString()} row${n === 1 ? "" : "s"} to ${path}`);
    } catch (e) {
      notify("error", (e as Error).message);
    }
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 items-center gap-3 border-b border-zinc-800 bg-zinc-900 px-3 py-1.5">
        <label className="flex min-w-0 max-w-sm flex-1 items-center gap-2 rounded border border-zinc-700 bg-zinc-950 px-2 py-1 text-sm text-zinc-200 focus-within:border-sky-600">
          <Search size={14} className="shrink-0 text-zinc-500" />
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="Search all columns"
            aria-label="Search all columns"
            className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-zinc-600"
          />
          {search && (
            <button onClick={() => setSearch("")} title="Clear search" aria-label="Clear search" className="text-zinc-500 hover:text-zinc-200">
              <X size={14} />
            </button>
          )}
        </label>
        <div className="flex-1" />
        <span className="text-xs text-zinc-500">{editHint}</span>
        <ExportButtons onExport={(f) => void exportTable(f)} />
      </div>
      {error && (
        <div className="flex items-center gap-2 border-b border-red-800 bg-red-950 px-3 py-2 text-sm text-red-200">
          <AlertTriangle size={16} className="shrink-0" />
          <span className="mono min-w-0 break-words">{error}</span>
        </div>
      )}
      <div className="flex min-h-0 flex-1">
        <div className={`min-w-0 flex-1 ${loading ? "opacity-70" : ""}`}>
          {data && data.rows.length === 0 && query && (
            <div className="flex h-full items-center justify-center text-sm text-zinc-500">
              No rows match “{query}”.
            </div>
          )}
          {data && !(data.rows.length === 0 && query) && (
            <DataGrid
              columns={data.columns}
              rows={data.rows}
              rowOffset={page * pageSize}
              sort={sort}
              onSort={toggleSort}
              selected={cell ? { rowIndex: cell.rowIndex, column: cell.column } : null}
              onCellClick={setCell}
              editable={editable}
              onEditCell={editCell}
            />
          )}
        </div>
        {cell && <CellInspector cell={cell} onClose={() => setCell(null)} />}
      </div>
      <div className="flex shrink-0 items-center gap-3 border-t border-zinc-800 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-400">
        <button
          onClick={() => setPage((p) => Math.max(0, p - 1))}
          disabled={page === 0}
          className="flex items-center gap-1 rounded border border-zinc-700 px-2 py-1 hover:bg-zinc-800 disabled:opacity-40"
        >
          <ChevronLeft size={14} /> Previous
        </button>
        <button
          onClick={() => setPage((p) => Math.min(pageCount - 1, p + 1))}
          disabled={page >= pageCount - 1}
          className="flex items-center gap-1 rounded border border-zinc-700 px-2 py-1 hover:bg-zinc-800 disabled:opacity-40"
        >
          Next <ChevronRight size={14} />
        </button>
        <span>
          Page {page + 1} of {pageCount}
        </span>
        <span className="text-zinc-500">
          Rows {from.toLocaleString()}–{to.toLocaleString()} of {total.toLocaleString()}
        </span>
        <div className="flex-1" />
        <label className="flex items-center gap-2">
          Rows per page
          <select
            value={pageSize}
            onChange={(e) => {
              const size = Number(e.target.value);
              setPageSize(size);
              savePageSize(size);
              setPage(0);
            }}
            className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-1 text-zinc-200"
          >
            {PAGE_SIZES.map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
        </label>
      </div>
    </div>
  );
}
