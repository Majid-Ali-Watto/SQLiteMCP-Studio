import { useCallback, useEffect, useRef, useState } from "react";
import { confirm, open } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import { homeDir } from "@tauri-apps/api/path";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { Code2, Table2 } from "lucide-react";
import { api } from "./lib/api";
import type { McpInfo, McpWrite, OpenDatabase, Schema } from "./lib/types";
import { DB_EXTENSIONS, copyText, dirname, isDbPath, mcpConfigClaudeDesktopJson, mcpConfigJson } from "./lib/format";
import { useToasts } from "./hooks/useToasts";
import { getLastActivePath, getTab, setLastActivePath, setTab as saveTab, type Tab } from "./lib/prefs";
import { useDragResize } from "./hooks/useDragResize";
import { Toolbar } from "./components/Toolbar";
import { DatabaseList } from "./components/DatabaseList";
import { SchemaExplorer } from "./components/SchemaExplorer";
import { DataBrowser } from "./components/DataBrowser";
import { SqlEditor } from "./components/SqlEditor";
import { StatusBar } from "./components/StatusBar";
import { Toasts } from "./components/Toasts";

const firstObject = (s: Schema): string | null => s.tables[0]?.name ?? s.views[0]?.name ?? null;

export default function App() {
  const [dbs, setDbs] = useState<OpenDatabase[]>([]);
  const [activeId, setActiveId] = useState<number | null>(null);
  const [schemas, setSchemas] = useState<Record<number, Schema>>({});
  const [selectedByDb, setSelectedByDb] = useState<Record<number, string | null>>({});
  const [tab, setTab] = useState<Tab>(getTab);
  const [refreshKey, setRefreshKey] = useState(0);
  const [loading, setLoading] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [mcp, setMcp] = useState<McpInfo | null>(null);
  const [dataRows, setDataRows] = useState<number | null>(null);
  const [sqlRows, setSqlRows] = useState<Record<number, number | null>>({});
  const { toasts, push, dismiss } = useToasts();
  const { size: sidebarWidth, onPointerDown: startSidebarDrag } = useDragResize(280, 180, 560, "x", false, "sidebarWidth");

  const active = dbs.find((d) => d.id === activeId) ?? null;
  const schema = activeId !== null ? (schemas[activeId] ?? null) : null;
  const selected = activeId !== null ? (selectedByDb[activeId] ?? null) : null;
  const selectedInfo = schema ? ([...schema.tables, ...schema.views].find((t) => t.name === selected) ?? null) : null;

  useEffect(() => saveTab(tab), [tab]);

  // Remember the active database so the next launch starts on it.
  useEffect(() => {
    if (active) setLastActivePath(active.path);
  }, [active]);

  const refreshMcp = useCallback(async () => {
    try {
      setMcp(await api.getMcpInfo());
    } catch {
      /* the backend is not reachable yet; the next poll will retry */
    }
  }, []);

  /** Loads one database's schema and keeps its selected table valid. */
  const loadSchema = useCallback(async (id: number) => {
    const s = await api.getSchema(id);
    setSchemas((prev) => ({ ...prev, [id]: s }));
    setSelectedByDb((prev) => {
      const names = [...s.tables, ...s.views].map((t) => t.name);
      const cur = prev[id];
      return { ...prev, [id]: cur && names.includes(cur) ? cur : firstObject(s) };
    });
  }, []);

  const showDatabase = useCallback(
    async (info: OpenDatabase) => {
      setDbs((prev) => (prev.some((d) => d.id === info.id) ? prev.map((d) => (d.id === info.id ? info : d)) : [...prev, info]));
      setActiveId(info.id);
      setTab("data");
      await loadSchema(info.id);
    },
    [loadSchema],
  );

  const refresh = useCallback(async () => {
    if (activeId === null) return;
    setLoading(true);
    try {
      await loadSchema(activeId);
      setRefreshKey((k) => k + 1);
    } catch (e) {
      push("error", (e as Error).message);
    } finally {
      setLoading(false);
    }
  }, [activeId, loadSchema, push]);

  const openPaths = useCallback(
    async (paths: string[]) => {
      setLoading(true);
      for (const path of paths) {
        try {
          await showDatabase(await api.openDatabase(path));
        } catch (e) {
          push("error", (e as Error).message);
        }
      }
      setLoading(false);
    },
    [push, showDatabase],
  );

  const pickFiles = useCallback(async () => {
    try {
      // Start next to the current database, else in the home folder.
      const defaultPath = active ? dirname(active.path) : await homeDir().catch(() => undefined);
      const picked = await open({
        multiple: true,
        directory: false,
        defaultPath: defaultPath || undefined,
        filters: [
          { name: "SQLite database", extensions: DB_EXTENSIONS },
          { name: "All files", extensions: ["*"] },
        ],
      });
      if (Array.isArray(picked)) await openPaths(picked);
      else if (typeof picked === "string") await openPaths([picked]);
    } catch (e) {
      push("error", (e as Error).message);
    }
  }, [active, openPaths, push]);

  const activate = useCallback(
    (id: number) => {
      setActiveId(id);
      setTab("data");
      if (!schemas[id]) void loadSchema(id).catch((e: Error) => push("error", e.message));
    },
    [loadSchema, push, schemas],
  );

  const closeDb = useCallback(
    async (id: number) => {
      try {
        await api.closeDatabase(id);
      } catch (e) {
        push("error", (e as Error).message);
        return;
      }
      const remaining = dbs.filter((d) => d.id !== id);
      setDbs(remaining);
      setSchemas(({ [id]: _s, ...rest }) => rest);
      setSelectedByDb(({ [id]: _t, ...rest }) => rest);
      setSqlRows(({ [id]: _r, ...rest }) => rest);
      if (activeId === id) {
        const idx = dbs.findIndex((d) => d.id === id);
        const next = remaining[Math.min(idx, remaining.length - 1)] ?? null;
        setActiveId(next ? next.id : null);
        if (next && !schemas[next.id]) void loadSchema(next.id).catch(() => undefined);
      }
    },
    [activeId, dbs, loadSchema, push, schemas],
  );

  // Databases may already be open (command-line arguments, or the page was reloaded).
  useEffect(() => {
    api
      .listDatabases()
      .then(async (list) => {
        if (list.length === 0) return;
        const start = list.find((d) => d.path === getLastActivePath()) ?? list[0];
        setDbs(list);
        setActiveId(start.id);
        await loadSchema(start.id);
      })
      .catch(() => undefined);
  }, [loadSchema]);

  // --- backend events and window drag-and-drop --------------------------------
  // Latest callbacks live in refs so the listeners are registered once.
  const refreshRef = useRef(refresh);
  const openPathsRef = useRef(openPaths);
  const pushRef = useRef(push);
  useEffect(() => {
    refreshRef.current = refresh;
    openPathsRef.current = openPaths;
    pushRef.current = push;
  }, [refresh, openPaths, push]);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    const keep = (p: Promise<() => void>) =>
      p.then((un) => (disposed ? un() : unlisteners.push(un))).catch(() => undefined);

    let debounce: number | undefined;
    keep(
      listen("db-updated", () => {
        window.clearTimeout(debounce);
        debounce = window.setTimeout(() => void refreshRef.current(), 150);
      }),
    );
    keep(
      listen<McpWrite>("mcp-write", (e) => {
        const sql = e.payload.sql.replace(/\s+/g, " ").trim();
        const short = sql.length > 110 ? `${sql.slice(0, 110)}…` : sql;
        const n = e.payload.rows_affected;
        pushRef.current("write", `MCP wrote to ${e.payload.database} (${n} row${n === 1 ? "" : "s"}): ${short}`, 6000);
      }),
    );
    keep(
      getCurrentWebview().onDragDropEvent((event) => {
        const p = event.payload;
        if (p.type === "enter" || p.type === "over") setDragging(true);
        else if (p.type === "leave") setDragging(false);
        else if (p.type === "drop") {
          setDragging(false);
          const files = p.paths.filter(isDbPath);
          if (files.length > 0) void openPathsRef.current(files);
          else pushRef.current("error", "Drop .db, .sqlite or .sqlite3 files.");
        }
      }),
    );
    return () => {
      disposed = true;
      window.clearTimeout(debounce);
      unlisteners.forEach((un) => un());
    };
  }, []);

  // --- MCP controls ------------------------------------------------------------
  useEffect(() => {
    void refreshMcp();
    const id = window.setInterval(() => void refreshMcp(), 3000);
    return () => window.clearInterval(id);
  }, [refreshMcp]);

  const onServerEnabled = useCallback(
    async (enabled: boolean) => {
      try {
        await api.setMcpEnabled(enabled);
        await refreshMcp();
      } catch (e) {
        push("error", (e as Error).message);
      }
    },
    [push, refreshMcp],
  );

  const onDbAccess = useCallback(
    async (exposed: boolean, readOnly: boolean) => {
      if (activeId === null) return;
      try {
        const updated = await api.setDatabaseMcp(activeId, exposed, readOnly);
        setDbs((prev) => prev.map((d) => (d.id === updated.id ? updated : d)));
      } catch (e) {
        push("error", (e as Error).message);
      }
    },
    [activeId, push],
  );

  const onCopyConfig = useCallback(
    async (variant: "default" | "claude-desktop") => {
      try {
        const info = mcp ?? (await api.getMcpInfo());
        await copyText(variant === "default" ? mcpConfigJson(info) : mcpConfigClaudeDesktopJson(info));
        push("success", variant === "default" ? "MCP config copied to clipboard" : "Claude Desktop config copied to clipboard");
      } catch (e) {
        push("error", (e as Error).message);
      }
    },
    [mcp, push],
  );

  const onCopyUrl = useCallback(async () => {
    try {
      await copyText((mcp ?? (await api.getMcpInfo())).url);
      push("success", "Server URL copied");
    } catch (e) {
      push("error", (e as Error).message);
    }
  }, [mcp, push]);

  const onRegenerateToken = useCallback(async () => {
    const ok = await confirm("Existing MCP client configs will stop working until you copy the new config.", {
      title: "Regenerate token?",
      kind: "warning",
    });
    if (!ok) return;
    try {
      await api.regenerateMcpToken();
      await refreshMcp();
      push("success", "New token generated. Copy the MCP config again.");
    } catch (e) {
      push("error", (e as Error).message);
    }
  }, [push, refreshMcp]);

  const rowCount = tab === "data" ? dataRows : activeId !== null ? (sqlRows[activeId] ?? null) : null;

  return (
    <div className="flex h-full flex-col">
      <Toolbar db={active} loading={loading} dragging={dragging} onOpen={() => void pickFiles()} onRefresh={() => void refresh()} />

      <div className="flex min-h-0 flex-1">
        <aside
          style={{ width: sidebarWidth }}
          className="flex shrink-0 flex-col overflow-hidden border-r border-zinc-800 bg-zinc-900/60"
        >
          <DatabaseList dbs={dbs} activeId={activeId} onActivate={activate} onClose={(id) => void closeDb(id)} />
          <div className="min-h-0 flex-1">
            <SchemaExplorer
              schema={schema}
              selected={selected}
              onSelect={(name) => {
                if (activeId === null) return;
                setSelectedByDb((prev) => ({ ...prev, [activeId]: name }));
                setTab("data");
              }}
            />
          </div>
        </aside>
        <div
          onPointerDown={startSidebarDrag}
          className="w-1 shrink-0 cursor-col-resize bg-zinc-800 hover:bg-sky-700"
          role="separator"
          aria-orientation="vertical"
        />

        <main className="flex min-w-0 flex-1 flex-col">
          <nav className="flex h-9 shrink-0 items-end gap-1 border-b border-zinc-800 bg-zinc-900 px-2">
            <TabButton active={tab === "data"} onClick={() => setTab("data")} icon={<Table2 size={14} />}>
              Data Browser{selected ? `: ${selected}` : ""}
            </TabButton>
            <TabButton active={tab === "sql"} onClick={() => setTab("sql")} icon={<Code2 size={14} />}>
              SQL Editor{active ? `: ${active.alias}` : ""}
            </TabButton>
          </nav>

          {active === null && (
            <div className="flex min-h-0 flex-1 items-center justify-center text-sm text-zinc-500">
              Open one or more SQLite databases to get started.
            </div>
          )}
          {active !== null && (
            <div className={`min-h-0 flex-1 ${tab === "data" ? "" : "hidden"}`}>
              <DataBrowser dbId={active.id} table={selected} info={selectedInfo} refreshKey={refreshKey} onTotalRows={setDataRows} notify={push} />
            </div>
          )}
          {/* One editor per open database, all kept mounted so text and results survive switching. */}
          {dbs.map((db) => (
            <div key={db.id} className={`min-h-0 flex-1 ${tab === "sql" && db.id === activeId ? "" : "hidden"}`}>
              <SqlEditor
                dbId={db.id}
                schema={schemas[db.id] ?? null}
                onRowCount={(n) => setSqlRows((prev) => ({ ...prev, [db.id]: n }))}
                onMutated={() => void refreshRef.current()}
                notify={push}
              />
            </div>
          ))}
        </main>
      </div>

      <StatusBar
        db={active}
        rowCount={rowCount}
        mcp={mcp}
        onServerEnabled={onServerEnabled}
        onDbAccess={onDbAccess}
        onCopyConfig={onCopyConfig}
        onCopyUrl={onCopyUrl}
        onRegenerateToken={onRegenerateToken}
      />
      <Toasts toasts={toasts} onDismiss={dismiss} />
    </div>
  );
}

function TabButton({
  active,
  onClick,
  icon,
  children,
}: {
  active: boolean;
  onClick: () => void;
  icon: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      className={`flex max-w-[28rem] items-center gap-2 rounded-t-md border-x border-t px-3 py-1.5 text-sm ${
        active
          ? "border-zinc-700 bg-zinc-950 text-zinc-100"
          : "border-transparent text-zinc-400 hover:text-zinc-200"
      }`}
    >
      {icon}
      <span className="truncate">{children}</span>
    </button>
  );
}
