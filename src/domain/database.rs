use super::limits::{MCP_DEFAULT_ROWS, MCP_MAX_ROWS, MCP_TIMEOUT};
use super::model::{
    DbInfo, KeyPart, Maintenance, ObjectKind, ObjectRef, QueryResult, Schema, Snippet, TableData,
    TableInfo, TableQuery,
};
use crate::error::AppResult;
use serde_json::Value;
use std::time::Duration;

/// What an MCP statement may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Only reads. Used by `read_query`.
    ReadOnly,
    /// Reads plus INSERT/UPDATE/DELETE. Used by `write_query`.
    ReadWrite,
}

/// Row caps and time budget for a guarded (MCP) statement.
#[derive(Debug, Clone, Copy)]
pub struct GuardOpts {
    /// Rows returned by a read without its own `LIMIT`.
    pub default_rows: usize,
    /// Rows returned at most, whatever the statement asks for.
    pub max_rows: usize,
    pub timeout: Duration,
}

impl Default for GuardOpts {
    fn default() -> Self {
        Self {
            default_rows: MCP_DEFAULT_ROWS,
            max_rows: MCP_MAX_ROWS,
            timeout: MCP_TIMEOUT,
        }
    }
}

/// One open database of any engine. Each engine implements this under `drivers/`, and it is
/// the only code that builds SQL for that engine. The UI commands and the MCP tools both go
/// through this trait, so they behave identically.
///
/// Every implementation must:
/// - validate table and column names against the database's own catalog and quote them as
///   identifiers; bind every value as a parameter (never interpolate input);
/// - enforce [`Access`] in [`Database::run_guarded`] with the engine itself (read-only
///   transaction, authorizer, permissions), never by inspecting the SQL text;
/// - convert values with [`crate::domain::value`] so every engine yields the same JSON.
///
/// Methods take `&mut self` because most client libraries need exclusive access to run a
/// statement; callers already hold the state lock.
pub trait Database: Send {
    /// Identifies the database: its canonical file path (or, for a server engine, its
    /// connection string without secrets). Used to detect a second open of the same database
    /// and as the key for remembered settings.
    fn location(&self) -> &str;

    /// Current facts (size can change while open).
    fn info(&self) -> AppResult<DbInfo>;

    /// User tables and views (no internal ones), tables first, by name.
    fn list_objects(&mut self) -> AppResult<Vec<ObjectRef>>;

    /// One table or view, matched case-insensitively. Unknown names are an error.
    fn describe(&mut self, name: &str) -> AppResult<TableInfo>;

    fn schema(&mut self) -> AppResult<Schema>;

    /// One page of a table or view, optionally sorted and filtered.
    fn table_data(&mut self, query: &TableQuery) -> AppResult<TableData>;

    /// Calls `each_row` for every row of a table or view, in column order of [`Self::describe`].
    fn scan_table(
        &mut self,
        table: &str,
        each_row: &mut dyn FnMut(&[Value]) -> AppResult<()>,
    ) -> AppResult<()>;

    /// Sets one cell of the row identified by its full primary key (`value` `None` is NULL).
    /// Must change exactly one row or nothing.
    fn update_cell(
        &mut self,
        table: &str,
        key: &[KeyPart],
        column: &str,
        value: Option<&str>,
    ) -> AppResult<()>;

    /// Adds one row to a table. Each pair is a column and its text (`None` is NULL), converted
    /// by the column's type as an `INSERT` would; columns left out get their defaults.
    fn insert_row(&mut self, table: &str, values: &[(String, Option<String>)]) -> AppResult<()>;

    /// Deletes the row identified by its full primary key. Must delete exactly one row or
    /// nothing.
    fn delete_row(&mut self, table: &str, key: &[KeyPart]) -> AppResult<()>;

    /// Renames a table.
    fn rename_table(&mut self, table: &str, new_name: &str) -> AppResult<()>;

    /// Deletes every row of a table; returns how many were deleted.
    fn empty_table(&mut self, table: &str) -> AppResult<usize>;

    /// Drops a table, view or index. Internal objects are refused.
    fn drop_object(&mut self, kind: ObjectKind, name: &str) -> AppResult<()>;

    /// A statement template for `table`, for the SQL editor. Views only get `Select`.
    fn snippet(&mut self, table: &str, kind: Snippet) -> AppResult<String>;

    /// Runs whole-database upkeep; returns a short message for the user.
    fn maintain(&mut self, op: Maintenance) -> AppResult<String>;

    /// Runs SQL typed by the user in the app (one or more statements, unrestricted).
    fn run_sql(&mut self, sql: &str) -> AppResult<QueryResult>;

    /// Runs one statement for an MCP client, restricted to `access` and to `opts`.
    fn run_guarded(&mut self, sql: &str, access: Access, opts: GuardOpts)
        -> AppResult<QueryResult>;
}
