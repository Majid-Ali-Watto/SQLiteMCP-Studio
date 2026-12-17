import { useEffect, useState } from "react";
import { AlertTriangle, ChevronLeft, ChevronRight } from "lucide-react";
import { api } from "../lib/api";
import type { CellSelection, Sort, TableData } from "../lib/types";
import { DataGrid } from "./DataGrid";
import { CellInspector } from "./CellInspector";

const PAGE_SIZES = [50, 100, 250, 500, 1000];

interface Props {
  dbId: number;
  table: string | null;
  refreshKey: number;
  onTotalRows: (n: number | null) => void;
}

export function DataBrowser({ dbId, table, refreshKey, onTotalRows }: Props) {
  const [pageSize, setPageSize] = useState(100);
  const [page, setPage] = useState(0);
  const [sort, setSort] = useState<Sort | null>(null);
  const [data, setData] = useState<TableData | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [cell, setCell] = useState<CellSelection | null>(null);

  // A different table starts from a clean slate.
  useEffect(() => {
    setPage(0);
    setSort(null);
    setCell(null);
    setData(null);
    setError(null);
  }, [dbId, table]);

  useEffect(() => {
    if (!table) {
      onTotalRows(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    api
      .getTableData(dbId, table, pageSize, page * pageSize, sort?.column, sort?.dir)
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
  }, [dbId, table, pageSize, page, sort, refreshKey]);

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

  return (
    <div className="flex h-full min-h-0 flex-col">
      {error && (
        <div className="flex items-center gap-2 border-b border-red-800 bg-red-950 px-3 py-2 text-sm text-red-200">
          <AlertTriangle size={16} className="shrink-0" />
          <span className="mono min-w-0 break-words">{error}</span>
        </div>
      )}
      <div className="flex min-h-0 flex-1">
        <div className={`min-w-0 flex-1 ${loading ? "opacity-70" : ""}`}>
          {data && (
            <DataGrid
              columns={data.columns}
              rows={data.rows}
              rowOffset={page * pageSize}
              sort={sort}
              onSort={toggleSort}
              selected={cell ? { rowIndex: cell.rowIndex, column: cell.column } : null}
              onCellClick={setCell}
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
              setPageSize(Number(e.target.value));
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
