//! The UI's only door to the backend (the role `api.ts` had). Everything that touches a
//! database runs on a blocking worker thread and comes back as a [`Job`], so a slow query or
//! a lock held by an MCP call never freezes the window.

use crate::domain::{
    KeyPart, Maintenance, ObjectKind, QueryResult, Schema, Snippet, TableData, TableQuery,
};
use crate::drivers;
use crate::error::{AppError, AppResult};
use crate::export::{self, Exported, Format};
use crate::mcp::{McpRuntime, McpStatus};
use crate::state::{lock, OpenDbInfo, SharedState};
use eframe::egui;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, WindowHandle,
};
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, TryRecvError};

/// The result of background work, polled once per frame.
pub struct Job<T> {
    rx: Receiver<AppResult<T>>,
}

impl<T> Job<T> {
    /// `Some` once the work is done (exactly once).
    pub fn poll(&self) -> Option<AppResult<T>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err(AppError::Invalid("Background task failed".into())))
            }
        }
    }

    /// A job that is already finished (tests, and results known without a database).
    #[cfg(test)]
    pub fn ready(value: AppResult<T>) -> Self {
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(value);
        Self { rx }
    }
}

/// The window that file dialogs belong to. Without it the desktop's file chooser (xdg portal
/// on Linux) opens as an unrelated window that can end up behind the app, and the app then
/// seems to ignore its Open button.
#[derive(Clone, Copy)]
pub struct DialogParent {
    window: RawWindowHandle,
    display: RawDisplayHandle,
}

impl DialogParent {
    pub fn of(source: &(impl HasWindowHandle + HasDisplayHandle)) -> Option<Self> {
        Some(Self {
            window: source.window_handle().ok()?.as_raw(),
            display: source.display_handle().ok()?.as_raw(),
        })
    }
}

impl HasWindowHandle for DialogParent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the handle comes from the window this UI draws in, and the `Backend` holding
        // it lives only as long as that window.
        Ok(unsafe { WindowHandle::borrow_raw(self.window) })
    }
}

impl HasDisplayHandle for DialogParent {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: as above, the display outlives the window.
        Ok(unsafe { DisplayHandle::borrow_raw(self.display) })
    }
}

/// MCP server facts for the status bar. Reading them takes no database lock.
#[derive(Debug, Clone, PartialEq)]
pub struct McpInfo {
    pub enabled: bool,
    pub running: bool,
    pub error: Option<String>,
    pub port: u16,
    pub url: String,
    pub token: String,
}

#[derive(Clone)]
pub struct Backend {
    state: SharedState,
    mcp: McpRuntime,
    runtime: tokio::runtime::Handle,
    repaint: egui::Context,
    parent: Option<DialogParent>,
}

impl Backend {
    pub fn new(
        state: SharedState,
        mcp: McpRuntime,
        runtime: tokio::runtime::Handle,
        repaint: egui::Context,
        parent: Option<DialogParent>,
    ) -> Self {
        Self {
            state,
            mcp,
            runtime,
            repaint,
            parent,
        }
    }

    fn spawn<T, F>(&self, work: F) -> Job<T>
    where
        F: FnOnce() -> AppResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let repaint = self.repaint.clone();
        self.runtime.spawn_blocking(move || {
            let _ = tx.send(work());
            repaint.request_repaint();
        });
        Job { rx }
    }

    /// Runs `work` with the locked state on a worker thread.
    fn with_state<T, F>(&self, work: F) -> Job<T>
    where
        F: FnOnce(&mut crate::state::AppState) -> AppResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let state = self.state.clone();
        self.spawn(move || work(&mut lock(&state)))
    }

    // -- databases --------------------------------------------------------------

    pub fn list_databases(&self) -> Job<Vec<OpenDbInfo>> {
        self.with_state(|s| s.dbs.iter().map(|d| d.summary()).collect())
    }

    /// Opens a database (or returns the entry if it is already open).
    pub fn open_database(&self, path: String) -> Job<OpenDbInfo> {
        // Open outside the lock: reading a large or slow file must not stall MCP calls.
        let state = self.state.clone();
        self.spawn(move || {
            let db = drivers::open(&path)?;
            let mut s = lock(&state);
            let id = s.add_db(db);
            s.db(id)?.summary()
        })
    }

    /// Creates a new, empty database file and opens it.
    pub fn create_database(&self, path: String) -> Job<OpenDbInfo> {
        let state = self.state.clone();
        self.spawn(move || {
            let db = drivers::create(&path)?;
            let mut s = lock(&state);
            let id = s.add_db(db);
            s.db(id)?.summary()
        })
    }

    /// Current facts of one open database (its file size changes after writes or a vacuum).
    pub fn database(&self, id: u32) -> Job<OpenDbInfo> {
        self.with_state(move |s| s.db(id)?.summary())
    }

    pub fn close_database(&self, id: u32) -> Job<()> {
        self.with_state(move |s| s.remove_db(id))
    }

    // -- data ---------------------------------------------------------------------

    pub fn schema(&self, id: u32) -> Job<Schema> {
        self.with_state(move |s| s.db_mut(id)?.conn.schema())
    }

    pub fn table_data(&self, id: u32, query: TableQuery) -> Job<TableData> {
        self.with_state(move |s| s.db_mut(id)?.conn.table_data(&query))
    }

    pub fn run_sql(&self, id: u32, sql: String) -> Job<QueryResult> {
        self.with_state(move |s| s.db_mut(id)?.conn.run_sql(&sql))
    }

    /// Sets one cell of a row identified by its primary key. `value` `None` means NULL.
    pub fn update_cell(
        &self,
        id: u32,
        table: String,
        key: Vec<KeyPart>,
        column: String,
        value: Option<String>,
    ) -> Job<()> {
        self.with_state(move |s| {
            s.db_mut(id)?
                .conn
                .update_cell(&table, &key, &column, value.as_deref())
        })
    }

    pub fn insert_row(
        &self,
        id: u32,
        table: String,
        values: Vec<(String, Option<String>)>,
    ) -> Job<()> {
        self.with_state(move |s| s.db_mut(id)?.conn.insert_row(&table, &values))
    }

    pub fn delete_row(&self, id: u32, table: String, key: Vec<KeyPart>) -> Job<()> {
        self.with_state(move |s| s.db_mut(id)?.conn.delete_row(&table, &key))
    }

    pub fn snippet(&self, id: u32, table: String, kind: Snippet) -> Job<String> {
        self.with_state(move |s| s.db_mut(id)?.conn.snippet(&table, kind))
    }

    // -- schema changes and upkeep (each resolves to a message for the user) ---------

    pub fn rename_table(&self, id: u32, table: String, new_name: String) -> Job<String> {
        self.with_state(move |s| {
            s.db_mut(id)?.conn.rename_table(&table, &new_name)?;
            Ok(format!("Renamed {table} to {}", new_name.trim()))
        })
    }

    pub fn empty_table(&self, id: u32, table: String) -> Job<String> {
        self.with_state(move |s| {
            let n = s.db_mut(id)?.conn.empty_table(&table)?;
            Ok(format!(
                "Deleted {} from {table}",
                crate::ui::format::plural(n, "row")
            ))
        })
    }

    pub fn drop_object(&self, id: u32, kind: ObjectKind, name: String) -> Job<String> {
        self.with_state(move |s| {
            s.db_mut(id)?.conn.drop_object(kind, &name)?;
            Ok(format!("Dropped {} {name}", kind.label()))
        })
    }

    pub fn maintain(&self, id: u32, op: Maintenance) -> Job<String> {
        self.with_state(move |s| s.db_mut(id)?.conn.maintain(op))
    }

    // -- export -------------------------------------------------------------------

    /// Writes a whole table or view to a file.
    pub fn export_table(
        &self,
        id: u32,
        table: String,
        path: String,
        format: Format,
    ) -> Job<Exported> {
        self.with_state(move |s| {
            let rows = export::export_table(s.db_mut(id)?.conn.as_mut(), &table, &path, format)?;
            Ok(Exported {
                rows,
                complete: true,
            })
        })
    }

    /// Writes a SQL result to a file, running the query again for the rows the UI doesn't hold.
    pub fn export_query(
        &self,
        id: u32,
        sql: String,
        columns: Vec<String>,
        held: Vec<Vec<Value>>,
        path: String,
        format: Format,
    ) -> Job<Exported> {
        self.with_state(move |s| {
            let db = s.db_mut(id)?.conn.as_mut();
            export::export_query(db, &sql, &columns, &held, &path, format)
        })
    }

    /// Writes rows the UI already holds (SQL results) to a file.
    pub fn export_rows(
        &self,
        columns: Vec<String>,
        rows: Vec<Vec<Value>>,
        path: String,
        format: Format,
    ) -> Job<Exported> {
        self.spawn(move || {
            let rows = export::write_file(&path, format, &columns, |w| {
                rows.iter().try_for_each(|r| w.write_row(r))
            })?;
            Ok(Exported {
                rows,
                complete: true,
            })
        })
    }

    // -- file dialogs ---------------------------------------------------------------

    /// A file dialog attached to the app window (when known).
    fn file_dialog(&self) -> rfd::AsyncFileDialog {
        let dialog = rfd::AsyncFileDialog::new();
        match &self.parent {
            Some(parent) => dialog.set_parent(parent),
            None => dialog,
        }
    }

    /// Runs a native file dialog off the UI thread, so the window keeps drawing meanwhile.
    fn dialog<T, F>(&self, dialog: F) -> Job<T>
    where
        F: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let repaint = self.repaint.clone();
        self.runtime.spawn(async move {
            let _ = tx.send(Ok(dialog.await));
            repaint.request_repaint();
        });
        Job { rx }
    }

    /// Asks for SQLite files to open, starting in `dir`. Empty when cancelled.
    pub fn pick_databases(&self, dir: Option<std::path::PathBuf>) -> Job<Vec<String>> {
        let mut dialog = self.file_dialog().set_title("Open SQLite database");
        if let Some(dir) = dir {
            dialog = dialog.set_directory(dir);
        }
        let picked = dialog
            .add_filter("SQLite database", &crate::ui::format::DB_EXTENSIONS)
            .add_filter("All files", &["*"])
            .pick_files();
        self.dialog(async move {
            picked
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|f| f.path().to_string_lossy().into_owned())
                .collect()
        })
    }

    /// Asks where to create a new database. `None` when cancelled.
    pub fn pick_new_database(&self, dir: Option<std::path::PathBuf>) -> Job<Option<String>> {
        let mut dialog = self
            .file_dialog()
            .set_title("New SQLite database")
            .set_file_name("new.db");
        if let Some(dir) = dir {
            dialog = dialog.set_directory(dir);
        }
        let picked = dialog
            .add_filter("SQLite database", &crate::ui::format::DB_EXTENSIONS)
            .save_file();
        self.dialog(async move {
            picked
                .await
                .map(|f| f.path().to_string_lossy().into_owned())
        })
    }

    /// Shows a file in the system file manager (its folder on Linux).
    pub fn reveal(&self, path: String) -> Job<()> {
        self.spawn(move || {
            let p = std::path::Path::new(&path);
            let mut cmd = if cfg!(target_os = "macos") {
                let mut c = std::process::Command::new("open");
                c.arg("-R").arg(p);
                c
            } else if cfg!(windows) {
                let mut c = std::process::Command::new("explorer");
                c.arg(format!("/select,{}", p.display()));
                c
            } else {
                let mut c = std::process::Command::new("xdg-open");
                c.arg(p.parent().unwrap_or(p));
                c
            };
            // Waits, so the child is reaped; the file manager itself keeps running.
            cmd.status()
                .map(|_| ())
                .map_err(|e| AppError::Invalid(format!("Cannot open the file manager: {e}")))
        })
    }

    /// Asks where to save an export. `None` when cancelled.
    pub fn pick_export_path(&self, base_name: &str, format: Format) -> Job<Option<String>> {
        let ext = match format {
            Format::Csv => "csv",
            Format::Json => "json",
        };
        let file_name = crate::ui::format::export_file_name(base_name, ext);
        let picked = self
            .file_dialog()
            .set_file_name(file_name)
            .add_filter(ext.to_uppercase(), &[ext])
            .save_file();
        self.dialog(async move {
            picked
                .await
                .map(|f| f.path().to_string_lossy().into_owned())
        })
    }

    // -- MCP ----------------------------------------------------------------------

    pub fn mcp_info(&self) -> McpInfo {
        let status = self.mcp.status();
        McpInfo {
            enabled: self.mcp.is_enabled(),
            running: status == McpStatus::Running,
            error: match status {
                McpStatus::Failed(msg) => Some(msg),
                _ => None,
            },
            port: self.mcp.port,
            url: self.mcp.url(),
            token: self.mcp.token(),
        }
    }

    /// Master switch for the whole MCP server.
    pub fn set_mcp_enabled(&self, enabled: bool) {
        self.mcp.set_enabled(enabled);
    }

    /// Per-database MCP access: shared with clients at all, and whether they may write.
    pub fn set_database_mcp(&self, id: u32, exposed: bool, read_only: bool) -> Job<OpenDbInfo> {
        self.with_state(move |s| {
            s.set_db_mcp(id, exposed, read_only)?;
            s.db(id)?.summary()
        })
    }

    pub fn request_repaint_after(&self, wait: std::time::Duration) {
        self.repaint.request_repaint_after(wait);
    }

    pub fn regenerate_mcp_token(&self) -> AppResult<String> {
        self.mcp.regenerate_token()
    }
}
