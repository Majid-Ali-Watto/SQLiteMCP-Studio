//! The open databases and what is selected in them: the active database, each database's
//! schema and selected table. All opening, closing and switching goes through here.
//! No drawing: panels read this state and call its actions.

use super::backend::{Backend, Job};
use super::prefs::Prefs;
use super::widgets::Toasts;
use crate::domain::{Schema, TableInfo};
use crate::state::OpenDbInfo;
use std::collections::{HashMap, VecDeque};

enum Pending {
    List(Job<Vec<OpenDbInfo>>),
    Open(Job<OpenDbInfo>),
    Schema {
        id: u32,
        job: Job<Schema>,
        /// A refresh: bump `refresh_key` when done, and report errors.
        refresh: bool,
        report: bool,
    },
    Close {
        id: u32,
        job: Job<()>,
    },
    /// New facts for one database (MCP access changed, file size after a write).
    Info(Job<OpenDbInfo>),
    /// A schema change or upkeep: report its message, then reload the database.
    Task {
        id: u32,
        job: Job<String>,
        /// Object to select once it succeeded (a renamed table).
        select: Option<String>,
    },
}

#[derive(Default)]
pub struct Workspace {
    pub dbs: Vec<OpenDbInfo>,
    pub active: Option<u32>,
    pub schemas: HashMap<u32, Schema>,
    selected: HashMap<u32, Option<String>>,
    /// Bumped after a refresh so open views reload their data.
    pub refresh_key: u64,
    /// Paths still to open, in order (several files picked or dropped at once).
    to_open: VecDeque<String>,
    refreshing: bool,
    pending: Vec<Pending>,
    /// A database was brought to the front by the user; the app switches to the data tab.
    shown: bool,
}

fn first_object(s: &Schema) -> Option<String> {
    s.tables
        .first()
        .or_else(|| s.views.first())
        .map(|t| t.name.clone())
}

impl Workspace {
    /// Starts by listing databases that are already open (command line, reopened at startup,
    /// or a previous window), on the one that was active last time.
    pub fn start(backend: &Backend) -> Self {
        Self {
            pending: vec![Pending::List(backend.list_databases())],
            ..Self::default()
        }
    }

    pub fn active_db(&self) -> Option<&OpenDbInfo> {
        self.active
            .and_then(|id| self.dbs.iter().find(|d| d.id == id))
    }

    pub fn schema(&self) -> Option<&Schema> {
        self.active.and_then(|id| self.schemas.get(&id))
    }

    pub fn selected(&self) -> Option<&str> {
        self.active
            .and_then(|id| self.selected.get(&id))
            .and_then(|s| s.as_deref())
    }

    pub fn selected_info(&self) -> Option<&TableInfo> {
        let name = self.selected()?;
        let s = self.schema()?;
        s.tables.iter().chain(&s.views).find(|t| t.name == name)
    }

    /// Opening files, refreshing or running a task.
    pub fn loading(&self) -> bool {
        self.refreshing
            || !self.to_open.is_empty()
            || self
                .pending
                .iter()
                .any(|p| matches!(p, Pending::Open(_) | Pending::Task { .. }))
    }

    /// True once after a database was brought to the front by the user.
    pub fn take_shown(&mut self) -> bool {
        std::mem::take(&mut self.shown)
    }

    fn load_schema(&mut self, backend: &Backend, id: u32, refresh: bool, report: bool) {
        self.pending.push(Pending::Schema {
            id,
            job: backend.schema(id),
            refresh,
            report,
        });
    }

    pub fn open_paths(&mut self, backend: &Backend, paths: Vec<String>) {
        self.to_open.extend(paths);
        self.open_next(backend);
    }

    /// Creates a new database file and shows it.
    pub fn create(&mut self, backend: &Backend, path: String) {
        self.pending
            .push(Pending::Open(backend.create_database(path)));
    }

    /// One file at a time, so they appear in the order chosen.
    fn open_next(&mut self, backend: &Backend) {
        if self.pending.iter().any(|p| matches!(p, Pending::Open(_))) {
            return;
        }
        if let Some(path) = self.to_open.pop_front() {
            self.pending
                .push(Pending::Open(backend.open_database(path)));
        }
    }

    fn show(&mut self, backend: &Backend, info: OpenDbInfo) {
        let id = info.id;
        match self.dbs.iter_mut().find(|d| d.id == id) {
            Some(existing) => *existing = info,
            None => self.dbs.push(info),
        }
        self.active = Some(id);
        self.shown = true;
        self.load_schema(backend, id, false, true);
    }

    /// Reloads the active database's schema and data (after a write, or on request).
    pub fn refresh(&mut self, backend: &Backend) {
        if let Some(id) = self.active {
            self.reload(backend, id);
        }
    }

    /// Reloads one database's facts, schema and data.
    pub fn reload(&mut self, backend: &Backend, id: u32) {
        self.refreshing = true;
        self.load_schema(backend, id, true, true);
        self.pending.push(Pending::Info(backend.database(id)));
    }

    /// Tracks a schema change or upkeep on database `id`: its message becomes a toast and the
    /// database is reloaded afterwards (also after a failure, which may have done part).
    /// `select` is selected when it succeeds.
    pub fn run_task(&mut self, id: u32, job: Job<String>, select: Option<String>) {
        self.pending.push(Pending::Task { id, job, select });
    }

    pub fn activate(&mut self, backend: &Backend, id: u32) {
        self.active = Some(id);
        self.shown = true;
        if !self.schemas.contains_key(&id) {
            self.load_schema(backend, id, false, true);
        }
    }

    pub fn close(&mut self, backend: &Backend, id: u32) {
        self.pending.push(Pending::Close {
            id,
            job: backend.close_database(id),
        });
    }

    pub fn select_table(&mut self, name: &str) {
        if let Some(id) = self.active {
            self.selected.insert(id, Some(name.to_string()));
        }
    }

    /// MCP access for a database: shared with clients at all, and whether they may write.
    pub fn set_access(&mut self, backend: &Backend, id: u32, exposed: bool, read_only: bool) {
        self.pending.push(Pending::Info(
            backend.set_database_mcp(id, exposed, read_only),
        ));
    }

    /// Applies finished jobs. Call once per frame.
    pub fn poll(&mut self, backend: &Backend, prefs: &mut Prefs, toasts: &mut Toasts) {
        let pending = std::mem::take(&mut self.pending);
        for p in pending {
            match p {
                Pending::List(job) => match job.poll() {
                    None => self.pending.push(Pending::List(job)),
                    Some(Ok(list)) if !list.is_empty() => {
                        let start = list
                            .iter()
                            .find(|d| Some(d.info.path.as_str()) == prefs.last_active_path())
                            .unwrap_or(&list[0])
                            .id;
                        self.dbs = list;
                        self.active = Some(start);
                        self.load_schema(backend, start, false, false);
                    }
                    Some(_) => {}
                },
                Pending::Open(job) => match job.poll() {
                    None => self.pending.push(Pending::Open(job)),
                    Some(result) => {
                        match result {
                            Ok(info) => self.show(backend, info),
                            Err(e) => toasts.error(e.to_string()),
                        }
                        self.open_next(backend);
                    }
                },
                Pending::Schema {
                    id,
                    job,
                    refresh,
                    report,
                } => match job.poll() {
                    None => self.pending.push(Pending::Schema {
                        id,
                        job,
                        refresh,
                        report,
                    }),
                    Some(result) => {
                        if refresh {
                            self.refreshing = false;
                        }
                        match result {
                            Ok(schema) => {
                                let keep =
                                    self.selected.get(&id).cloned().flatten().filter(|cur| {
                                        schema
                                            .tables
                                            .iter()
                                            .chain(&schema.views)
                                            .any(|t| &t.name == cur)
                                    });
                                self.selected
                                    .insert(id, keep.or_else(|| first_object(&schema)));
                                self.schemas.insert(id, schema);
                                if refresh {
                                    self.refresh_key += 1;
                                }
                            }
                            Err(e) if report => toasts.error(e.to_string()),
                            Err(_) => {}
                        }
                    }
                },
                Pending::Close { id, job } => match job.poll() {
                    None => self.pending.push(Pending::Close { id, job }),
                    Some(Err(e)) => toasts.error(e.to_string()),
                    Some(Ok(())) => self.remove(backend, id),
                },
                Pending::Task { id, job, select } => match job.poll() {
                    None => self.pending.push(Pending::Task { id, job, select }),
                    Some(result) => {
                        match result {
                            Ok(msg) => {
                                toasts.success(msg);
                                if select.is_some() {
                                    self.selected.insert(id, select);
                                }
                            }
                            Err(e) => toasts.error(e.to_string()),
                        }
                        if self.dbs.iter().any(|d| d.id == id) {
                            self.reload(backend, id);
                        }
                    }
                },
                Pending::Info(job) => match job.poll() {
                    None => self.pending.push(Pending::Info(job)),
                    Some(Err(e)) => toasts.error(e.to_string()),
                    Some(Ok(updated)) => {
                        if let Some(d) = self.dbs.iter_mut().find(|d| d.id == updated.id) {
                            *d = updated;
                        }
                    }
                },
            }
        }
        // Remember the active database so the next launch starts on it.
        if let Some(path) = self.active_db().map(|d| d.info.path.clone()) {
            prefs.set_last_active_path(&path);
        }
    }

    /// After a close: drop the database and, if it was active, fall back to its neighbour.
    fn remove(&mut self, backend: &Backend, id: u32) {
        let Some(index) = self.dbs.iter().position(|d| d.id == id) else {
            return;
        };
        self.dbs.remove(index);
        self.schemas.remove(&id);
        self.selected.remove(&id);
        if self.active == Some(id) {
            let next = self
                .dbs
                .get(index.min(self.dbs.len().saturating_sub(1)))
                .map(|d| d.id);
            self.active = next;
            if let Some(next) = next {
                if !self.schemas.contains_key(&next) {
                    self.load_schema(backend, next, false, false);
                }
            }
        }
    }
}
