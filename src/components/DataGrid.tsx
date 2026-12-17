import { useMemo, useRef } from "react";
import { createColumnHelper, flexRender, getCoreRowModel, useReactTable } from "@tanstack/react-table";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDown, ArrowUp } from "lucide-react";
import type { CellSelection, JsonValue, Sort } from "../lib/types";
import { cellText } from "../lib/format";

const ROW_H = 28;
const COL_W = 180;
const NUM_W = 64;

const columnHelper = createColumnHelper<JsonValue[]>();

interface Props {
  columns: string[];
  rows: JsonValue[][];
  /** Added to the displayed row number (for paginated data). */
  rowOffset?: number;
  sort?: Sort | null;
  onSort?: (column: string) => void;
  selected?: { rowIndex: number; column: string } | null;
  onCellClick?: (cell: CellSelection) => void;
}

function Cell({ value }: { value: JsonValue }) {
  if (value === null) return <span className="text-zinc-600 italic">NULL</span>;
  if (typeof value === "string" && value.startsWith("<BLOB:")) {
    return <span className="text-fuchsia-400/80">{value}</span>;
  }
  if (typeof value === "number") return <span className="text-sky-300">{value}</span>;
  return <>{cellText(value)}</>;
}

export function DataGrid({ columns, rows, rowOffset = 0, sort, onSort, selected, onCellClick }: Props) {
  const parentRef = useRef<HTMLDivElement>(null);

  const tableColumns = useMemo(
    () =>
      columns.map((name, i) =>
        columnHelper.accessor((row) => row[i], {
          id: `c${i}`,
          header: name,
          cell: (info) => <Cell value={info.getValue()} />,
        }),
      ),
    [columns],
  );

  const table = useReactTable({ data: rows, columns: tableColumns, getCoreRowModel: getCoreRowModel() });
  const tableRows = table.getRowModel().rows;

  const virtualizer = useVirtualizer({
    count: tableRows.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => ROW_H,
    overscan: 12,
  });

  const totalWidth = NUM_W + columns.length * COL_W;

  if (columns.length === 0) {
    return <div className="flex h-full items-center justify-center text-sm text-zinc-500">No columns</div>;
  }

  return (
    <div ref={parentRef} className="mono h-full overflow-auto text-xs">
      <div style={{ width: totalWidth, minWidth: "100%" }}>
        {table.getHeaderGroups().map((hg) => (
          <div key={hg.id} className="sticky top-0 z-10 flex border-b border-zinc-700 bg-zinc-900" style={{ height: ROW_H }}>
            <div
              className="sticky left-0 z-20 shrink-0 border-r border-zinc-800 bg-zinc-900 px-2 text-right leading-7 text-zinc-600"
              style={{ width: NUM_W }}
            >
              #
            </div>
            {hg.headers.map((h, i) => {
              const name = columns[i];
              const active = sort?.column === name;
              return (
                <button
                  key={h.id}
                  type="button"
                  disabled={!onSort}
                  onClick={() => onSort?.(name)}
                  title={name}
                  className={`flex shrink-0 items-center gap-1 border-r border-zinc-800 px-2 text-left font-semibold text-zinc-200 ${
                    onSort ? "cursor-pointer hover:bg-zinc-800" : "cursor-default"
                  }`}
                  style={{ width: COL_W }}
                >
                  <span className="truncate">{flexRender(h.column.columnDef.header, h.getContext())}</span>
                  {active &&
                    (sort?.dir === "ASC" ? (
                      <ArrowUp size={12} className="shrink-0 text-sky-400" />
                    ) : (
                      <ArrowDown size={12} className="shrink-0 text-sky-400" />
                    ))}
                </button>
              );
            })}
          </div>
        ))}

        {rows.length === 0 ? (
          <div className="p-6 text-center text-sm text-zinc-500">No rows</div>
        ) : (
          <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
            {virtualizer.getVirtualItems().map((vi) => {
              const row = tableRows[vi.index];
              return (
                <div
                  key={row.id}
                  className="absolute left-0 flex border-b border-zinc-900 hover:bg-zinc-800/50"
                  style={{ top: 0, height: ROW_H, transform: `translateY(${vi.start}px)`, width: "100%" }}
                >
                  <div
                    className="sticky left-0 z-[5] shrink-0 border-r border-zinc-800 bg-zinc-950 px-2 text-right leading-7 text-zinc-600"
                    style={{ width: NUM_W }}
                  >
                    {rowOffset + vi.index + 1}
                  </div>
                  {row.getVisibleCells().map((cell, ci) => {
                    const name = columns[ci];
                    const isSel = selected?.rowIndex === vi.index && selected.column === name;
                    return (
                      <div
                        key={cell.id}
                        onClick={() =>
                          onCellClick?.({ column: name, value: row.original[ci], rowIndex: vi.index })
                        }
                        className={`shrink-0 cursor-default truncate border-r border-zinc-900 px-2 leading-7 ${
                          isSel ? "bg-sky-900/60 outline outline-1 -outline-offset-1 outline-sky-500" : ""
                        }`}
                        style={{ width: COL_W }}
                      >
                        {flexRender(cell.column.columnDef.cell, cell.getContext())}
                      </div>
                    );
                  })}
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
