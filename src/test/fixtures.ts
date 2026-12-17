import type { OpenDatabase, Schema } from "../lib/types";

export function makeDb(over: Partial<OpenDatabase> = {}): OpenDatabase {
  return {
    id: 1,
    alias: "main",
    file_name: "main.db",
    file_size: 4096,
    sqlite_version: "3.50.0",
    path: "/projects/main.db",
    mcp_exposed: true,
    mcp_read_only: true,
    ...over,
  };
}

export const schema: Schema = {
  tables: [
    {
      name: "users",
      kind: "table",
      sql: "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)",
      columns: [
        { cid: 0, name: "id", data_type: "INTEGER", not_null: false, default_value: null, pk: 1 },
        { cid: 1, name: "name", data_type: "TEXT", not_null: true, default_value: null, pk: 0 },
      ],
      foreign_keys: [],
    },
    {
      name: "posts",
      kind: "table",
      sql: null,
      columns: [{ cid: 0, name: "user_id", data_type: "INTEGER", not_null: false, default_value: null, pk: 0 }],
      foreign_keys: [{ id: 0, seq: 0, table: "users", from: "user_id", to: "id", on_update: "NO ACTION", on_delete: "CASCADE" }],
    },
  ],
  views: [{ name: "active_users", kind: "view", sql: null, columns: [], foreign_keys: [] }],
  indexes: [{ name: "idx_users_name", table: "users", unique: true, sql: "CREATE UNIQUE INDEX idx_users_name ON users(name)" }],
};
