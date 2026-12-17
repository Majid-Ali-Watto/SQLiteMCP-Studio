import { invoke } from "@tauri-apps/api/core";
import type { McpInfo, OpenDatabase, QueryResult, Schema, SortDir, TableData } from "./types";

/** The only place that talks to the Rust backend. Errors are normalised to Error. */
async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (e) {
    throw new Error(typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
  }
}

export const api = {
  openDatabase: (path: string) => call<OpenDatabase>("open_database", { path }),
  closeDatabase: (dbId: number) => call<void>("close_database", { dbId }),
  listDatabases: () => call<OpenDatabase[]>("list_databases"),
  getSchema: (dbId: number) => call<Schema>("get_schema", { dbId }),
  getTableData: (
    dbId: number,
    table: string,
    limit: number,
    offset: number,
    orderBy?: string,
    orderDir?: SortDir,
  ) =>
    call<TableData>("get_table_data", {
      dbId,
      table,
      limit,
      offset,
      orderBy: orderBy ?? null,
      orderDir: orderDir ?? null,
    }),
  runSqlQuery: (dbId: number, sql: string) => call<QueryResult>("run_sql_query", { dbId, sql }),
  /** Master switch for the whole MCP server. */
  setMcpEnabled: (enabled: boolean) => call<boolean>("update_mcp_settings", { enabled }),
  /** Per-database MCP access: shared with clients at all, and whether they may write. */
  setDatabaseMcp: (dbId: number, exposed: boolean, readOnly: boolean) =>
    call<OpenDatabase>("set_database_mcp", { dbId, exposed, readOnly }),
  getMcpInfo: () => call<McpInfo>("get_mcp_info"),
  regenerateMcpToken: () => call<string>("regenerate_mcp_token"),
};
