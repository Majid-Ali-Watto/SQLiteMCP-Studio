import { useState } from "react";
import { ChevronDown, ChevronRight, Eye, Key, Table2 } from "lucide-react";
import type { Schema, TableInfo } from "../lib/types";

interface Props {
  schema: Schema | null;
  selected: string | null;
  onSelect: (name: string) => void;
}

export function SchemaExplorer({ schema, selected, onSelect }: Props) {
  if (!schema) {
    return <div className="p-4 text-sm text-zinc-500">Open a database to see its schema.</div>;
  }
  return (
    <div className="h-full overflow-y-auto py-2 text-sm">
      <Section title="Tables" count={schema.tables.length}>
        {schema.tables.map((t) => (
          <ObjectNode key={t.name} info={t} selected={selected === t.name} onSelect={onSelect} />
        ))}
      </Section>
      <Section title="Views" count={schema.views.length}>
        {schema.views.map((t) => (
          <ObjectNode key={t.name} info={t} selected={selected === t.name} onSelect={onSelect} />
        ))}
      </Section>
      <Section title="Indexes" count={schema.indexes.length} defaultOpen={false}>
        {schema.indexes.map((i) => (
          <div key={i.name} className="mono flex items-center gap-2 py-0.5 pr-2 pl-8 text-xs text-zinc-400" title={i.sql ?? ""}>
            <span className="truncate">{i.name}</span>
            <span className="shrink-0 text-zinc-600">on {i.table}</span>
            {i.unique && <Badge>UNIQUE</Badge>}
          </div>
        ))}
      </Section>
    </div>
  );
}

function Badge({ children, tone = "zinc" }: { children: React.ReactNode; tone?: "zinc" | "amber" }) {
  const cls =
    tone === "amber"
      ? "border-amber-700 bg-amber-950 text-amber-300"
      : "border-zinc-700 bg-zinc-800 text-zinc-400";
  return <span className={`shrink-0 rounded border px-1 text-[10px] leading-4 font-semibold ${cls}`}>{children}</span>;
}

function Section({
  title,
  count,
  children,
  defaultOpen = true,
}: {
  title: string;
  count: number;
  children: React.ReactNode;
  defaultOpen?: boolean;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <div className="mb-1">
      <button
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-1 px-2 py-1 text-xs font-semibold tracking-wide text-zinc-400 uppercase hover:text-zinc-200"
      >
        {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
        {title}
        <span className="ml-1 text-zinc-600">{count}</span>
      </button>
      {open && (count === 0 ? <div className="pl-8 text-xs text-zinc-600">none</div> : children)}
    </div>
  );
}

function ObjectNode({
  info,
  selected,
  onSelect,
}: {
  info: TableInfo;
  selected: boolean;
  onSelect: (name: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const Icon = info.kind === "view" ? Eye : Table2;
  return (
    <div>
      <div
        className={`group flex items-center gap-1 pr-2 pl-3 ${selected ? "bg-sky-900/40" : "hover:bg-zinc-800/70"}`}
      >
        <button
          onClick={() => setOpen(!open)}
          className="p-1 text-zinc-500 hover:text-zinc-200"
          aria-label={open ? "Collapse columns" : "Expand columns"}
        >
          {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
        </button>
        <button
          onClick={() => onSelect(info.name)}
          className="flex min-w-0 flex-1 items-center gap-2 py-1 text-left"
          title={`Open ${info.name}`}
        >
          <Icon size={14} className={info.kind === "view" ? "text-violet-400" : "text-sky-400"} />
          <span className={`truncate ${selected ? "font-semibold text-sky-200" : "text-zinc-200"}`}>{info.name}</span>
        </button>
      </div>
      {open &&
        info.columns.map((c) => (
          <div key={c.cid} className="mono flex items-center gap-2 py-0.5 pr-2 pl-10 text-xs">
            {c.pk > 0 ? <Key size={11} className="shrink-0 text-amber-400" /> : <span className="w-[11px] shrink-0" />}
            <span className="truncate text-zinc-300">{c.name}</span>
            <span className="shrink-0 text-zinc-500">{c.data_type || "ANY"}</span>
            {c.pk > 0 && <Badge tone="amber">PK</Badge>}
            {c.not_null && c.pk === 0 && <Badge>NN</Badge>}
          </div>
        ))}
      {open &&
        info.foreign_keys.map((f) => (
          <div key={`${f.id}-${f.seq}`} className="mono truncate py-0.5 pr-2 pl-10 text-xs text-zinc-500">
            FK {f.from} → {f.table}
            {f.to ? `.${f.to}` : ""}
          </div>
        ))}
    </div>
  );
}
