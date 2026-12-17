//! Thin `#[tauri::command]` wrappers. Blocking SQLite work runs off the async runtime.

use crate::db::{self, DbInfo, KeyPart, QueryResult, Schema, TableData};
use crate::error::{AppError, AppResult};
use crate::export::{self, Format};
use crate::state::{lock, AppState, McpRuntime, McpStatus, OpenDb, SharedState};
use serde::Serialize;
use tauri::State;

async fn with_state<T, F>(state: &SharedState, f: F) -> AppResult<T>
where
    F: FnOnce(&mut AppState) -> AppResult<T> + Send + 'static,
    T: Send + 'static,
{
    let state = state.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = lock(&state);
        f(&mut guard)
    })
    .await
    .map_err(|e| AppError::Invalid(format!("Background task failed: {e}")))?
}

/// An open database as the UI sees it: file facts plus its MCP access rules.
#[derive(Debug, Clone, Serialize)]
pub struct OpenDbInfo {
    pub id: u32,
    pub alias: String,
    #[serde(flatten)]
    pub info: DbInfo,
    pub mcp_exposed: bool,
    pub mcp_read_only: bool,
}

impl OpenDbInfo {
    pub fn from_open(db: &OpenDb) -> AppResult<Self> {
        Ok(Self {
            id: db.id,
            alias: db.alias.clone(),
            info: db::file_info(&db.path)?,
            mcp_exposed: db.mcp_exposed,
            mcp_read_only: db.mcp_read_only,
        })
    }
}

#[tauri::command]
pub async fn open_database(state: State<'_, SharedState>, path: String) -> AppResult<OpenDbInfo> {
    with_state(&state, move |s| {
        let (conn, info) = db::open(&path)?;
        let id = s.add_db(conn, info.path);
        OpenDbInfo::from_open(s.db(id)?)
    })
    .await
}

#[tauri::command]
pub async fn close_database(state: State<'_, SharedState>, db_id: u32) -> AppResult<()> {
    with_state(&state, move |s| s.remove_db(db_id)).await
}

/// Every open database, in the order they were opened.
#[tauri::command]
pub async fn list_databases(state: State<'_, SharedState>) -> AppResult<Vec<OpenDbInfo>> {
    with_state(&state, |s| {
        s.dbs.iter().map(OpenDbInfo::from_open).collect()
    })
    .await
}

#[tauri::command]
pub async fn get_schema(state: State<'_, SharedState>, db_id: u32) -> AppResult<Schema> {
    with_state(&state, move |s| db::get_schema(&s.db(db_id)?.conn)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // one flat argument per JS parameter
pub async fn get_table_data(
    state: State<'_, SharedState>,
    db_id: u32,
    table: String,
    limit: usize,
    offset: usize,
    order_by: Option<String>,
    order_dir: Option<String>,
    search: Option<String>,
) -> AppResult<TableData> {
    with_state(&state, move |s| {
        db::get_table_data(
            &s.db(db_id)?.conn,
            &table,
            limit,
            offset,
            order_by.as_deref(),
            order_dir.as_deref(),
            search.as_deref(),
        )
    })
    .await
}

#[tauri::command]
pub async fn run_sql_query(
    state: State<'_, SharedState>,
    db_id: u32,
    sql: String,
) -> AppResult<QueryResult> {
    with_state(&state, move |s| db::run_sql(&s.db(db_id)?.conn, &sql)).await
}

/// Changes one cell of a table row that has a primary key. `value` of `None` means NULL.
#[tauri::command]
pub async fn update_cell(
    state: State<'_, SharedState>,
    db_id: u32,
    table: String,
    key: Vec<KeyPart>,
    column: String,
    value: Option<String>,
) -> AppResult<()> {
    with_state(&state, move |s| {
        db::update_cell(&s.db(db_id)?.conn, &table, &key, &column, value.as_deref())
    })
    .await
}

/// Writes a whole table or view to a CSV/JSON file chosen in the save dialog.
#[tauri::command]
pub async fn export_table(
    state: State<'_, SharedState>,
    db_id: u32,
    table: String,
    path: String,
    format: Format,
) -> AppResult<usize> {
    with_state(&state, move |s| {
        db::export_table(&s.db(db_id)?.conn, &table, &path, format)
    })
    .await
}

/// Writes rows the UI already shows (SQL editor results) to a CSV/JSON file.
#[tauri::command]
pub async fn export_rows(
    columns: Vec<String>,
    rows: Vec<Vec<serde_json::Value>>,
    path: String,
    format: Format,
) -> AppResult<usize> {
    tauri::async_runtime::spawn_blocking(move || {
        export::write_file(&path, format, &columns, |w| {
            rows.iter().try_for_each(|r| w.write_row(r))
        })
    })
    .await
    .map_err(|e| AppError::Invalid(format!("Background task failed: {e}")))?
}

/// Master switch for the whole MCP server.
#[tauri::command]
pub async fn update_mcp_settings(state: State<'_, SharedState>, enabled: bool) -> AppResult<bool> {
    with_state(&state, move |s| {
        s.mcp_enabled = enabled;
        Ok(enabled)
    })
    .await
}

/// Per-database MCP access: visible to clients at all, and whether they may write.
#[tauri::command]
pub async fn set_database_mcp(
    state: State<'_, SharedState>,
    db_id: u32,
    exposed: bool,
    read_only: bool,
) -> AppResult<OpenDbInfo> {
    with_state(&state, move |s| {
        s.set_db_mcp(db_id, exposed, read_only)?;
        OpenDbInfo::from_open(s.db(db_id)?)
    })
    .await
}

#[derive(Debug, Clone, Serialize)]
pub struct McpInfo {
    pub enabled: bool,
    pub running: bool,
    pub error: Option<String>,
    pub port: u16,
    pub url: String,
    pub token: String,
}

#[tauri::command]
pub fn get_mcp_info(state: State<'_, SharedState>, runtime: State<'_, McpRuntime>) -> McpInfo {
    let enabled = lock(&state).mcp_enabled;
    let status = runtime.status();
    McpInfo {
        enabled,
        running: status == McpStatus::Running,
        error: match status {
            McpStatus::Failed(msg) => Some(msg),
            _ => None,
        },
        port: runtime.port,
        url: runtime.url(),
        token: runtime.token(),
    }
}

#[tauri::command]
pub fn regenerate_mcp_token(runtime: State<'_, McpRuntime>) -> AppResult<String> {
    runtime.regenerate_token()
}
