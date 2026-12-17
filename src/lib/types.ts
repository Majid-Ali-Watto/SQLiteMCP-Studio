export type JsonValue =
  | string
  | number
  | boolean
  | null
  | JsonValue[]
  | { [key: string]: JsonValue };

export interface DbInfo {
  file_name: string;
  file_size: number;
  sqlite_version: string;
  path: string;
}

/** An open database: file facts plus its own MCP access rules. */
export interface OpenDatabase extends DbInfo {
  id: number;
  /** Unique name MCP clients use to pick this database. */
  alias: string;
  /** Visible to MCP clients at all. */
  mcp_exposed: boolean;
  /** MCP clients may not write. */
  mcp_read_only: boolean;
}

export interface ColumnInfo {
  cid: number;
  name: string;
  data_type: string;
  not_null: boolean;
  default_value: string | null;
  pk: number;
}

export interface ForeignKey {
  id: number;
  seq: number;
  table: string;
  from: string;
  to: string | null;
  on_update: string;
  on_delete: string;
}

export interface TableInfo {
  name: string;
  kind: "table" | "view";
  sql: string | null;
  columns: ColumnInfo[];
  foreign_keys: ForeignKey[];
}

export interface IndexInfo {
  name: string;
  table: string;
  unique: boolean;
  sql: string | null;
}

export interface Schema {
  tables: TableInfo[];
  views: TableInfo[];
  indexes: IndexInfo[];
}

export interface TableData {
  columns: string[];
  rows: JsonValue[][];
  total_rows: number;
}

export interface QueryResult {
  columns: string[];
  rows: JsonValue[][];
  rows_affected: number;
  execution_time_ms: number;
  truncated: boolean;
  returns_rows: boolean;
}

export interface McpInfo {
  /** Master switch for the whole MCP server. */
  enabled: boolean;
  running: boolean;
  error: string | null;
  port: number;
  url: string;
  token: string;
}

export interface McpWrite {
  database: string;
  sql: string;
  rows_affected: number;
}

/** One primary-key column and its value, identifying the row being edited. */
export interface KeyPart {
  column: string;
  value: JsonValue;
}

export type SortDir = "ASC" | "DESC";

export interface Sort {
  column: string;
  dir: SortDir;
}

export interface CellSelection {
  column: string;
  value: JsonValue;
  rowIndex: number;
}
