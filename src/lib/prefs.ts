/** Small UI preferences kept in localStorage. Nothing here is security-relevant: Read-Write is never stored. */

const KEY = "sqlitemcp-studio.prefs";
const MAX_HISTORY = 50;

export const PAGE_SIZES = [50, 100, 250, 500, 1000];
export const DEFAULT_PAGE_SIZE = 100;

export interface SavedQuery {
  name: string;
  sql: string;
}

export type Tab = "data" | "sql";

interface Prefs {
  pageSize?: number;
  lastActivePath?: string;
  sqlHistory?: string[];
  savedQueries?: SavedQuery[];
  /** Pane sizes in pixels, by name (sidebar width, SQL editor height). */
  layout?: Record<string, number>;
  tab?: Tab;
}

function read(): Prefs {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    return typeof parsed === "object" && parsed !== null ? (parsed as Prefs) : {};
  } catch {
    return {};
  }
}

function write(patch: Prefs) {
  try {
    localStorage.setItem(KEY, JSON.stringify({ ...read(), ...patch }));
  } catch {
    /* storage is full or disabled: preferences are a convenience only */
  }
}

export function getPageSize(): number {
  const n = read().pageSize;
  return typeof n === "number" && PAGE_SIZES.includes(n) ? n : DEFAULT_PAGE_SIZE;
}

export const setPageSize = (pageSize: number) => write({ pageSize });

export function getLastActivePath(): string | null {
  const p = read().lastActivePath;
  return typeof p === "string" ? p : null;
}

export const setLastActivePath = (lastActivePath: string) => write({ lastActivePath });

export function getSqlHistory(): string[] {
  const h = read().sqlHistory;
  return Array.isArray(h) ? h.filter((q): q is string => typeof q === "string") : [];
}

/** Adds a query to the front of the history (newest first, no duplicates, capped) and returns it. */
export function addSqlHistory(sql: string): string[] {
  const q = sql.trim();
  if (!q) return getSqlHistory();
  const next = [q, ...getSqlHistory().filter((x) => x !== q)].slice(0, MAX_HISTORY);
  write({ sqlHistory: next });
  return next;
}

export function clearSqlHistory() {
  write({ sqlHistory: [] });
}

export function getTab(): Tab {
  return read().tab === "sql" ? "sql" : "data";
}

export const setTab = (tab: Tab) => write({ tab });

export function getLayout(key: string): number | null {
  const n = read().layout?.[key];
  return typeof n === "number" && Number.isFinite(n) ? n : null;
}

export const setLayout = (key: string, size: number) => write({ layout: { ...read().layout, [key]: size } });

export function getSavedQueries(): SavedQuery[] {
  const q = read().savedQueries;
  return Array.isArray(q)
    ? q.filter((x): x is SavedQuery => typeof x?.name === "string" && typeof x?.sql === "string")
    : [];
}

/** Saves a query under a name, replacing a saved query with the same name. Returns the new list. */
export function saveQuery(name: string, sql: string): SavedQuery[] {
  const n = name.trim().slice(0, 80);
  if (!n || !sql.trim()) return getSavedQueries();
  const list = getSavedQueries();
  const next = list.some((q) => q.name === n)
    ? list.map((q) => (q.name === n ? { name: n, sql } : q))
    : [...list, { name: n, sql }];
  write({ savedQueries: next });
  return next;
}

export function deleteSavedQuery(name: string): SavedQuery[] {
  const next = getSavedQueries().filter((q) => q.name !== name);
  write({ savedQueries: next });
  return next;
}
