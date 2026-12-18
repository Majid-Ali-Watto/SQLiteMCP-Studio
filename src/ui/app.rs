//! The window's root: composes toolbar, sidebar, tabs and status bar, and routes events
//! (MCP writes, drag-and-drop, confirmations) to the workspace and panels.

use super::backend::{Backend, Job, McpInfo};
use super::data_browser::{BrowserCtx, DataBrowser};
use super::format::{
    dirname, format_bytes, is_db_path, mcp_config_claude_desktop_json, mcp_config_json, one_line,
    plural, truncate,
};
use super::icons;
use super::prefs::{PaneSize, Prefs, Tab};
use super::sidebar::{Sidebar, SidebarEvent};
use super::sql_editor::{EditorCtx, SqlEditor};
use super::status_bar::{McpAction, StatusBar};
use super::theme::*;
use super::widgets::{
    bar_frame, outline_button, placeholder, primary_button, Confirm, Prompt, ToastKind, Toasts,
};
use super::workspace::Workspace;
use crate::domain::ObjectKind;
use crate::shell::{Shell, UiEvent};
use crate::state::OpenDbInfo;
use eframe::egui::{self, Align, Key, Layout, Modifiers, RichText, Stroke, Ui};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// MCP writes come in bursts; refresh once they settle.
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    /// `expose`: also share the database (it was hidden when Read-Write was chosen).
    ReadWrite {
        id: u32,
        expose: bool,
    },
    RegenerateToken,
    Empty {
        id: u32,
        table: String,
    },
    Drop {
        id: u32,
        kind: ObjectKind,
        name: String,
    },
}

/// The table being renamed (the prompt holds the new name).
struct Rename {
    id: u32,
    table: String,
}

pub struct App {
    backend: Backend,
    shell: Shell,
    prefs: Prefs,
    toasts: Toasts,
    workspace: Workspace,
    sidebar: Sidebar,
    browser: DataBrowser,
    /// One editor per open database, kept so text and results survive switching.
    editors: HashMap<u32, SqlEditor>,
    tab: Tab,
    status: StatusBar,
    confirm: Option<Confirm<Ask>>,
    rename: Option<Prompt<Rename>>,
    picking: Option<Job<Vec<String>>>,
    /// Asking where to create a new database.
    creating: Option<Job<Option<String>>>,
    revealing: Option<Job<()>>,
    refresh_at: Option<Instant>,
    sidebar_size: PaneSize,
}

impl App {
    pub fn new(backend: Backend, shell: Shell, prefs: Prefs) -> Self {
        let workspace = Workspace::start(&backend);
        let tab = prefs.tab();
        Self {
            backend,
            shell,
            prefs,
            toasts: Toasts::default(),
            workspace,
            sidebar: Sidebar::default(),
            browser: DataBrowser::default(),
            editors: HashMap::new(),
            tab,
            status: StatusBar::default(),
            confirm: None,
            rename: None,
            picking: None,
            creating: None,
            revealing: None,
            refresh_at: None,
            sidebar_size: PaneSize::default(),
        }
    }

    fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.prefs.set_tab(tab);
    }

    /// Background results and backend events. Runs before drawing, every frame.
    pub fn update(&mut self, ctx: &egui::Context) {
        for event in self.shell.take_events() {
            match event {
                UiEvent::McpWrite(w) => {
                    let sql = truncate(&one_line(&w.sql), 110);
                    let text = format!(
                        "MCP wrote to {} ({}): {sql}",
                        w.database,
                        plural(w.rows_affected, "row")
                    );
                    self.toasts
                        .push_for(ToastKind::Write, text, Duration::from_millis(6000));
                    self.refresh_at = Some(Instant::now() + REFRESH_DEBOUNCE);
                }
            }
        }
        if let Some(at) = self.refresh_at {
            if Instant::now() >= at {
                self.refresh_at = None;
                self.workspace.refresh(&self.backend);
            } else {
                ctx.request_repaint_after(at - Instant::now());
            }
        }

        self.workspace
            .poll(&self.backend, &mut self.prefs, &mut self.toasts);
        if self.workspace.take_shown() {
            self.set_tab(Tab::Data);
        }

        if let Some(job) = self.picking.take() {
            match job.poll() {
                None => self.picking = Some(job),
                Some(Ok(paths)) => self.workspace.open_paths(&self.backend, paths),
                Some(Err(e)) => self.toasts.error(e.to_string()),
            }
        }
        if let Some(job) = self.creating.take() {
            match job.poll() {
                None => self.creating = Some(job),
                Some(Ok(Some(path))) => self.workspace.create(&self.backend, path),
                Some(Ok(None)) => {}
                Some(Err(e)) => self.toasts.error(e.to_string()),
            }
        }
        if let Some(job) = self.revealing.take() {
            match job.poll() {
                None => self.revealing = Some(job),
                Some(Ok(())) => {}
                Some(Err(e)) => self.toasts.error(e.to_string()),
            }
        }

        // Editors follow the open databases.
        let ids: Vec<u32> = self.workspace.dbs.iter().map(|d| d.id).collect();
        self.editors.retain(|id, _| ids.contains(id));
        let mut mutated = false;
        for id in ids {
            let editor = self.editors.entry(id).or_insert_with(|| SqlEditor::new(id));
            mutated |= editor.update(&self.backend, &mut self.toasts);
        }
        if mutated {
            self.workspace.refresh(&self.backend);
        }

        if let Some(db) = self.workspace.active {
            let mut cx = BrowserCtx {
                backend: &self.backend,
                prefs: &mut self.prefs,
                toasts: &mut self.toasts,
                db,
                table: self.workspace.selected(),
                info: self.workspace.selected_info(),
                refresh_key: self.workspace.refresh_key,
            };
            self.browser.update(&mut cx);
        }

        // Files dropped on the window.
        let dropped: Vec<String> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_string_lossy().into_owned())
                .collect()
        });
        if !dropped.is_empty() {
            let files: Vec<String> = dropped.into_iter().filter(|p| is_db_path(p)).collect();
            if files.is_empty() {
                self.toasts.error("Drop .db, .sqlite or .sqlite3 files.");
            } else {
                self.workspace.open_paths(&self.backend, files);
            }
        }
    }

    /// Where file dialogs start: next to the current database, else the home folder.
    fn dialog_dir(&self) -> Option<PathBuf> {
        self.workspace
            .active_db()
            .map(|d| PathBuf::from(dirname(&d.info.path)))
            .filter(|d| !d.as_os_str().is_empty())
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
    }

    fn pick_files(&mut self) {
        if self.picking.is_none() {
            self.picking = Some(self.backend.pick_databases(self.dialog_dir()));
        }
    }

    fn new_database(&mut self) {
        if self.creating.is_none() {
            self.creating = Some(self.backend.pick_new_database(self.dialog_dir()));
        }
    }

    /// Keyboard shortcuts for the whole window (not while a dialog is open).
    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.confirm.is_some() || self.rename.is_some() {
            return;
        }
        let (open, new, refresh) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::O),
                i.consume_key(Modifiers::COMMAND, Key::N),
                i.consume_key(Modifiers::NONE, Key::F5),
            )
        });
        if open {
            self.pick_files();
        }
        if new {
            self.new_database();
        }
        if refresh && !self.workspace.loading() {
            self.workspace.refresh(&self.backend);
        }
    }

    /// Asks before letting MCP clients write to a database.
    fn ask_read_write(&mut self, d: &OpenDbInfo, expose: bool) {
        self.confirm = Some(Confirm::new(
            "Enable Read-Write?",
            format!(
                "Read-Write lets connected AI clients run INSERT, UPDATE and DELETE on \"{}\".\n\nEnable Read-Write for this database until you turn it off or restart the app?",
                d.alias
            ),
            Ask::ReadWrite { id: d.id, expose },
        ));
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let mcp = self.backend.mcp_info();
        if mcp.enabled && !mcp.running && mcp.error.is_none() {
            // Starting: check again shortly. Otherwise nothing changes without an event.
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let dragging = ctx.input(|i| !i.raw.hovered_files.is_empty());
        self.shortcuts(&ctx);

        self.toolbar(ui, dragging);
        self.status_bar(ui, &mcp);
        self.sidebar_panel(ui);
        egui::CentralPanel::no_frame().show(ui, |ui| self.main(ui));

        if let Some(c) = &self.confirm {
            if let Some(yes) = c.show(&ctx) {
                let ask = c.action.clone();
                self.confirm = None;
                if yes {
                    self.confirmed(ask, &ctx);
                }
            }
        }
        if let Some(answer) = self.rename.as_mut().and_then(|p| p.show(&ctx)) {
            if let Some(p) = self.rename.take() {
                self.renamed(p.action, answer);
            }
        }
        self.toasts.show(&ctx);
    }

    fn toolbar(&mut self, ui: &mut Ui, dragging: bool) {
        let (fill, line) = if dragging {
            (SKY_DROP, SKY_500)
        } else {
            (ZINC_900, ZINC_800)
        };
        egui::Panel::top("toolbar")
            .exact_size(48.0)
            .frame(bar_frame(fill).stroke(Stroke::new(1.0, line)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new(icons::DATABASE).size(18.0).color(SKY_400));
                    ui.label(RichText::new("SQLiteMCP Studio").strong().color(ZINC_100));
                    ui.add_space(8.0);
                    if primary_button(ui, format!("{} Open Database", icons::FOLDER_OPEN), SKY_600)
                        .clicked()
                    {
                        self.pick_files();
                    }
                    if outline_button(ui, format!("{} New", icons::NEW_FILE))
                        .on_hover_text("Create a new, empty SQLite database (Ctrl+N)")
                        .clicked()
                    {
                        self.new_database();
                    }
                    let loading = self.workspace.loading();
                    let db = self.workspace.active_db().cloned();
                    let refresh = ui
                        .add_enabled_ui(db.is_some() && !loading, |ui| {
                            ui.add(
                                egui::Button::new(format!("{} Refresh", icons::REFRESH))
                                    .fill(egui::Color32::TRANSPARENT)
                                    .stroke(Stroke::new(1.0, ZINC_700))
                                    .corner_radius(6),
                            )
                        })
                        .inner
                        .on_hover_text("Refresh schema and data (F5)");
                    if refresh.clicked() {
                        self.workspace.refresh(&self.backend);
                    }
                    if loading {
                        ui.add(egui::Spinner::new().size(14.0).color(SKY_400));
                    }
                    let (text, tip) = if dragging {
                        ("Drop a .db / .sqlite file to open it".to_string(), None)
                    } else if let Some(d) = &db {
                        (
                            format!("{}  ·  {}", d.info.path, format_bytes(d.info.file_size)),
                            Some(d.info.path.clone()),
                        )
                    } else {
                        (
                            "No database open. Click Open Database or drop files here.".to_string(),
                            None,
                        )
                    };
                    let label = ui.add(
                        egui::Label::new(RichText::new(text).font(mono(SMALL)).color(ZINC_400))
                            .truncate(),
                    );
                    if let Some(tip) = tip {
                        label.on_hover_text(tip);
                    }
                });
            });
    }

    fn status_bar(&mut self, ui: &mut Ui, mcp: &McpInfo) {
        let row_count = match self.tab {
            Tab::Data => self.browser.total_rows().map(|n| n.max(0) as usize),
            Tab::Sql => self
                .workspace
                .active
                .and_then(|id| self.editors.get(&id))
                .and_then(|e| e.row_count()),
        };
        let db = self.workspace.active_db().cloned();
        let action = egui::Panel::bottom("status")
            .exact_size(36.0)
            .frame(bar_frame(ZINC_900).stroke(Stroke::new(1.0, ZINC_800)))
            .show(ui, |ui| self.status.show(ui, db.as_ref(), row_count, mcp))
            .inner;
        let Some(action) = action else { return };
        match action {
            McpAction::SetServerEnabled(on) => self.backend.set_mcp_enabled(on),
            McpAction::ToggleShared => {
                if let Some(d) = &db {
                    self.workspace
                        .set_access(&self.backend, d.id, !d.mcp_exposed, d.mcp_read_only);
                }
            }
            McpAction::ToggleReadWrite => {
                if let Some(d) = &db {
                    if d.mcp_read_only {
                        self.ask_read_write(d, false);
                    } else {
                        self.workspace
                            .set_access(&self.backend, d.id, d.mcp_exposed, true);
                    }
                }
            }
            McpAction::CopyConfig => {
                ui.ctx().copy_text(mcp_config_json(mcp));
                self.toasts.success("MCP config copied to clipboard");
            }
            McpAction::CopyClaudeDesktopConfig => {
                ui.ctx().copy_text(mcp_config_claude_desktop_json(mcp));
                self.toasts
                    .success("Claude Desktop config copied to clipboard");
            }
            McpAction::CopyUrl => {
                ui.ctx().copy_text(mcp.url.clone());
                self.toasts.success("Server URL copied");
            }
            McpAction::RegenerateToken => {
                self.confirm = Some(Confirm::new(
                    "Regenerate token?",
                    "Existing MCP client configs will stop working until you copy the new config.",
                    Ask::RegenerateToken,
                ));
            }
        }
    }

    fn confirmed(&mut self, ask: Ask, ctx: &egui::Context) {
        match ask {
            Ask::ReadWrite { id, expose } => {
                // Still exposed? The user may have hidden it meanwhile.
                if let Some(d) = self.workspace.dbs.iter().find(|d| d.id == id) {
                    let exposed = expose || d.mcp_exposed;
                    self.workspace.set_access(&self.backend, id, exposed, false);
                }
            }
            Ask::Empty { id, table } => {
                let job = self.backend.empty_table(id, table);
                self.workspace.run_task(id, job, None);
            }
            Ask::Drop { id, kind, name } => {
                let job = self.backend.drop_object(id, kind, name);
                self.workspace.run_task(id, job, None);
            }
            Ask::RegenerateToken => match self.backend.regenerate_mcp_token() {
                Ok(_) => self
                    .toasts
                    .success("New token generated. Copy the MCP config again."),
                Err(e) => self.toasts.error(e.to_string()),
            },
        }
        ctx.request_repaint();
    }

    /// Answer to the rename prompt: `None` when cancelled.
    fn renamed(&mut self, Rename { id, table }: Rename, new_name: Option<String>) {
        if let Some(new_name) = new_name.filter(|n| *n != table) {
            let job = self.backend.rename_table(id, table, new_name.clone());
            self.workspace.run_task(id, job, Some(new_name));
        }
    }

    fn sidebar_panel(&mut self, ui: &mut Ui) {
        let width = self.prefs.layout("sidebarWidth", 280.0, 180.0, 560.0);
        let panel = egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(width)
            .size_range(180.0..=560.0)
            .frame(
                egui::Frame::new()
                    .fill(ZINC_900.gamma_multiply(0.6))
                    .stroke(Stroke::new(1.0, ZINC_800)),
            )
            .show(ui, |ui| {
                self.sidebar.show(
                    ui,
                    &self.workspace.dbs,
                    self.workspace.active,
                    self.workspace.schema(),
                    self.workspace.selected(),
                )
            });
        let down = ui.input(|i| i.pointer.any_down());
        if let Some(w) = self.sidebar_size.track(panel.response.rect.width(), down) {
            self.prefs.set_layout("sidebarWidth", w);
        }
        if let Some(event) = panel.inner {
            self.sidebar_event(event);
        }
    }

    fn sidebar_event(&mut self, event: SidebarEvent) {
        let active = self.workspace.active;
        match event {
            SidebarEvent::Activate(id) => self.workspace.activate(&self.backend, id),
            SidebarEvent::NewQuery(id) => {
                self.workspace.activate(&self.backend, id);
                // Activating normally shows the data; here the editor is wanted.
                self.workspace.take_shown();
                self.set_tab(Tab::Sql);
            }
            SidebarEvent::Refresh(id) => self.workspace.reload(&self.backend, id),
            SidebarEvent::Close(id) => self.workspace.close(&self.backend, id),
            SidebarEvent::CloseOthers(keep) => {
                let others: Vec<u32> = self
                    .workspace
                    .dbs
                    .iter()
                    .map(|d| d.id)
                    .filter(|&id| id != keep)
                    .collect();
                for id in others {
                    self.workspace.close(&self.backend, id);
                }
                self.workspace.activate(&self.backend, keep);
            }
            SidebarEvent::CloseAll => {
                let all: Vec<u32> = self.workspace.dbs.iter().map(|d| d.id).collect();
                for id in all {
                    self.workspace.close(&self.backend, id);
                }
            }
            SidebarEvent::Copied(what) => self.toasts.success(format!("{what} copied")),
            SidebarEvent::Reveal(path) => self.revealing = Some(self.backend.reveal(path)),
            SidebarEvent::SetAccess {
                id,
                exposed,
                read_only,
            } => {
                let Some(d) = self.workspace.dbs.iter().find(|d| d.id == id).cloned() else {
                    return;
                };
                if !read_only && d.mcp_read_only {
                    self.ask_read_write(&d, exposed);
                } else {
                    self.workspace
                        .set_access(&self.backend, id, exposed, read_only);
                }
            }
            SidebarEvent::Maintain(id, op) => {
                let job = self.backend.maintain(id, op);
                self.workspace.run_task(id, job, None);
            }
            SidebarEvent::Select(name) => {
                self.workspace.select_table(&name);
                self.set_tab(Tab::Data);
            }
            SidebarEvent::Snippet(table, kind) => {
                if let Some(editor) = active.and_then(|id| self.editors.get_mut(&id)) {
                    editor.request_snippet(&self.backend, &table, kind);
                    self.set_tab(Tab::Sql);
                }
            }
            SidebarEvent::OpenInEditor(sql) => {
                if let Some(editor) = active.and_then(|id| self.editors.get_mut(&id)) {
                    editor.insert_sql(&sql);
                    self.set_tab(Tab::Sql);
                }
            }
            SidebarEvent::Export(table, format) => {
                if let Some(id) = active {
                    self.browser.export(&self.backend, id, &table, format);
                }
            }
            SidebarEvent::Rename(table) => {
                if let Some(id) = active {
                    self.rename = Some(Prompt::new(
                        format!("Rename table {table}"),
                        table.clone(),
                        Rename { id, table },
                    ));
                }
            }
            SidebarEvent::Empty(table) => {
                if let Some(id) = active {
                    self.confirm = Some(Confirm::new(
                        "Delete all rows?",
                        format!("Every row of \"{table}\" will be deleted. This cannot be undone."),
                        Ask::Empty { id, table },
                    ));
                }
            }
            SidebarEvent::Drop(kind, name) => {
                if let Some(id) = active {
                    let (title, message) = match kind {
                        ObjectKind::Table => (
                            "Drop table?",
                            format!("The table \"{name}\" and all its rows will be permanently deleted."),
                        ),
                        ObjectKind::View => (
                            "Drop view?",
                            format!("The view \"{name}\" will be removed. Its tables keep their data."),
                        ),
                        ObjectKind::Index => (
                            "Drop index?",
                            format!("The index \"{name}\" will be removed. No data is deleted."),
                        ),
                    };
                    self.confirm = Some(Confirm::new(title, message, Ask::Drop { id, kind, name }));
                }
            }
        }
    }

    fn main(&mut self, ui: &mut Ui) {
        let selected = self.workspace.selected().map(str::to_string);
        let alias = self.workspace.active_db().map(|d| d.alias.clone());
        egui::Panel::top("tabs")
            .exact_size(36.0)
            .frame(
                egui::Frame::new()
                    .fill(ZINC_900)
                    .inner_margin(egui::Margin {
                        left: 8,
                        right: 8,
                        top: 4,
                        bottom: 0,
                    }),
            )
            .show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Max), |ui| {
                    let data = format!(
                        "{} Data Browser{}",
                        icons::TABLE,
                        selected.map(|s| format!(": {s}")).unwrap_or_default()
                    );
                    let sql = format!(
                        "{} SQL Editor{}",
                        icons::CODE,
                        alias.map(|a| format!(": {a}")).unwrap_or_default()
                    );
                    if tab_button(ui, self.tab == Tab::Data, &data) {
                        self.set_tab(Tab::Data);
                    }
                    if tab_button(ui, self.tab == Tab::Sql, &sql) {
                        self.set_tab(Tab::Sql);
                    }
                });
                let r = ui.max_rect();
                ui.painter()
                    .hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, ZINC_800));
            });

        let Some(db) = self.workspace.active else {
            placeholder(
                ui,
                "Open one or more SQLite databases to get started.",
                ZINC_500,
            );
            return;
        };
        egui::CentralPanel::no_frame().show(ui, |ui| match self.tab {
            Tab::Data => {
                let mut cx = BrowserCtx {
                    backend: &self.backend,
                    prefs: &mut self.prefs,
                    toasts: &mut self.toasts,
                    db,
                    table: self.workspace.selected(),
                    info: self.workspace.selected_info(),
                    refresh_key: self.workspace.refresh_key,
                };
                self.browser.show(ui, &mut cx);
            }
            Tab::Sql => {
                if let Some(editor) = self.editors.get_mut(&db) {
                    let mut cx = EditorCtx {
                        backend: &self.backend,
                        prefs: &mut self.prefs,
                        toasts: &mut self.toasts,
                        schema: self.workspace.schemas.get(&db),
                    };
                    // Each database's editor keeps its own widget ids.
                    ui.push_id(("editor", db), |ui| editor.show(ui, &mut cx));
                }
            }
        });
    }

    #[cfg(test)]
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    #[cfg(test)]
    pub fn toasts(&self) -> &Toasts {
        &self.toasts
    }

    #[cfg(test)]
    pub fn editor_mut(&mut self, id: u32) -> Option<&mut SqlEditor> {
        self.editors.get_mut(&id)
    }

    #[cfg(test)]
    pub fn run_sql(&mut self, id: u32) {
        if let Some(e) = self.editors.get_mut(&id) {
            e.run(&self.backend, &mut self.prefs);
        }
    }

    #[cfg(test)]
    pub fn open_paths_for_test(&mut self, paths: Vec<String>) {
        self.workspace.open_paths(&self.backend, paths);
    }

    #[cfg(test)]
    pub fn close_for_test(&mut self, id: u32) {
        self.workspace.close(&self.backend, id);
    }

    #[cfg(test)]
    pub fn browser(&self) -> &DataBrowser {
        &self.browser
    }

    #[cfg(test)]
    pub fn sidebar_event_for_test(&mut self, event: SidebarEvent) {
        self.sidebar_event(event);
    }

    /// Answers the open confirm dialog with OK.
    #[cfg(test)]
    pub fn confirm_for_test(&mut self, ctx: &egui::Context) {
        if let Some(c) = self.confirm.take() {
            self.confirmed(c.action, ctx);
        }
    }

    /// Answers the open rename prompt with `name`.
    #[cfg(test)]
    pub fn rename_for_test(&mut self, name: &str) {
        if let Some(p) = self.rename.take() {
            self.renamed(p.action, Some(name.to_string()));
        }
    }

    #[cfg(test)]
    pub fn create_for_test(&mut self, path: String) {
        self.workspace.create(&self.backend, path);
    }

    #[cfg(test)]
    pub fn editor(&self, id: u32) -> Option<&SqlEditor> {
        self.editors.get(&id)
    }

    #[cfg(test)]
    pub fn tab(&self) -> Tab {
        self.tab
    }

    /// Runs `f` with the data browser and its per-frame context.
    #[cfg(test)]
    pub fn with_browser<R>(&mut self, f: impl FnOnce(&mut DataBrowser, &BrowserCtx) -> R) -> R {
        let db = self.workspace.active.unwrap_or(0);
        let cx = BrowserCtx {
            backend: &self.backend,
            prefs: &mut self.prefs,
            toasts: &mut self.toasts,
            db,
            table: self.workspace.selected(),
            info: self.workspace.selected_info(),
            refresh_key: self.workspace.refresh_key,
        };
        f(&mut self.browser, &cx)
    }
}

/// A tab in the strip above the workspace. Returns true when clicked.
fn tab_button(ui: &mut Ui, active: bool, text: &str) -> bool {
    let color = if active { ZINC_100 } else { ZINC_400 };
    let button = egui::Button::new(RichText::new(text).color(color))
        .fill(if active {
            ZINC_950
        } else {
            egui::Color32::TRANSPARENT
        })
        .stroke(if active {
            Stroke::new(1.0, ZINC_700)
        } else {
            Stroke::NONE
        })
        .corner_radius(egui::CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        })
        .truncate();
    let r = ui.add_sized(
        [
            ui.available_width()
                .min(448.0)
                .min(text.len() as f32 * 8.0 + 32.0),
            30.0,
        ],
        button,
    );
    r.clicked()
}
