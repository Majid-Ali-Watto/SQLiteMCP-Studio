//! The Data tab: one table or view, paginated, sortable, searchable, editable by primary key;
//! rows can be added (form) and deleted (grid menu).

use super::backend::{Backend, Job};
use super::exporter::{export_buttons, Exporter, Source};
use super::format::thousands;
use super::grid::{Grid, GridEvent, GridView};
use super::icons;
use super::inspector::{CellSelection, Inspector};
use super::prefs::{Prefs, PAGE_SIZES};
use super::row_form::{RowForm, RowFormAction};
use super::theme::*;
use super::widgets::{bar_frame, error_banner, outline_button, placeholder, Confirm, Toasts};
use crate::domain::{KeyPart, SortDir, TableData, TableInfo, TableQuery};
use crate::export::Format;
use eframe::egui::{self, Align, Layout, RichText, Stroke, Ui};
use std::time::{Duration, Instant};

const SEARCH_DELAY: Duration = Duration::from_millis(300);

/// Everything that decides which rows are shown. A change starts a new load.
#[derive(Debug, Clone, PartialEq)]
struct Request {
    db: u32,
    table: String,
    page_size: usize,
    page: usize,
    sort: Option<(String, SortDir)>,
    query: String,
    refresh_key: u64,
    reload: u64,
}

#[derive(Default)]
pub struct DataBrowser {
    current: Option<(u32, String)>,
    page: usize,
    sort: Option<(String, SortDir)>,
    data: Option<TableData>,
    error: Option<String>,
    cell: Option<CellSelection>,
    search: String,
    search_changed: Option<Instant>,
    query: String,
    reload: u64,
    loaded: Option<Request>,
    loading: Option<(Request, Job<TableData>)>,
    /// A cell edit, insert or delete in flight, with the toast to show when it succeeds.
    saving: Option<(Job<()>, Option<&'static str>)>,
    form: Option<RowForm>,
    confirm_delete: Option<Confirm<Vec<KeyPart>>>,
    grid: Grid,
    inspector: Inspector,
    exporter: Exporter,
}

/// What the browser needs from the rest of the app each frame.
pub struct BrowserCtx<'a> {
    pub backend: &'a Backend,
    pub prefs: &'a mut Prefs,
    pub toasts: &'a mut Toasts,
    pub db: u32,
    pub table: Option<&'a str>,
    /// Schema of the table, to know whether its rows can be edited.
    pub info: Option<&'a TableInfo>,
    pub refresh_key: u64,
}

/// Next sort state when a column header is clicked: ASC, then DESC, then unsorted.
pub fn next_sort(cur: Option<&(String, SortDir)>, column: &str) -> Option<(String, SortDir)> {
    match cur {
        Some((c, SortDir::Asc)) if c == column => Some((column.to_string(), SortDir::Desc)),
        Some((c, SortDir::Desc)) if c == column => None,
        _ => Some((column.to_string(), SortDir::Asc)),
    }
}

/// The hint next to the export buttons, and whether rows can be edited.
pub fn edit_hint(info: Option<&TableInfo>) -> (&'static str, bool) {
    match info {
        Some(t) if t.kind == "table" && !t.primary_key().is_empty() => {
            ("Double-click a cell to edit", true)
        }
        Some(t) if t.kind == "view" => ("Read-only: this is a view", false),
        _ => ("Read-only: the table has no primary key", false),
    }
}

impl DataBrowser {
    /// Rows in the table (after the search filter), for the status bar.
    pub fn total_rows(&self) -> Option<i64> {
        if self.error.is_some() {
            return None;
        }
        self.data.as_ref().map(|d| d.total_rows)
    }

    /// Exports a whole table or view of database `db` (from the sidebar menu).
    pub fn export(&mut self, backend: &Backend, db: u32, table: &str, format: Format) {
        let source = Source::Table {
            db,
            table: table.to_string(),
        };
        self.exporter.start(backend, table, source, format);
    }

    #[cfg(test)]
    pub fn form_mut(&mut self) -> Option<&mut RowForm> {
        self.form.as_mut()
    }

    #[cfg(test)]
    pub fn open_form(&mut self, info: &TableInfo) {
        self.form = Some(RowForm::new(info));
    }

    /// Submits the open "Add row" form.
    fn insert(&mut self, cx: &BrowserCtx, values: Vec<(String, Option<String>)>) {
        if let Some(form) = &self.form {
            let job = cx.backend.insert_row(cx.db, form.table.clone(), values);
            self.saving = Some((job, Some("Row added")));
        }
    }

    #[cfg(test)]
    pub fn submit_form(&mut self, cx: &BrowserCtx) {
        if let Some(values) = self.form.as_ref().map(RowForm::values) {
            self.insert(cx, values);
        }
    }

    #[cfg(test)]
    pub fn delete_row_for_test(&mut self, cx: &BrowserCtx, row: usize) -> Result<(), String> {
        let data = self.data.as_ref().ok_or("no data")?;
        let key = key_for_row(cx.info, data, row)?;
        let table = cx.table.ok_or("no table")?.to_string();
        self.saving = Some((
            cx.backend.delete_row(cx.db, table, key),
            Some("Row deleted"),
        ));
        Ok(())
    }

    fn reset(&mut self) {
        let exporter = std::mem::take(&mut self.exporter);
        *self = Self {
            exporter,
            reload: self.reload,
            ..Self::default()
        };
    }

    /// Applies finished work and starts loads. Runs every frame, also when the tab is hidden,
    /// so the status bar's row count stays current.
    pub fn update(&mut self, cx: &mut BrowserCtx) {
        let Some(table) = cx.table else {
            self.current = None;
            self.data = None;
            self.error = None;
            return;
        };
        if self.current.as_ref() != Some(&(cx.db, table.to_string())) {
            self.reset();
            self.current = Some((cx.db, table.to_string()));
        }

        // The query follows the search box after a short pause, not on every key.
        if let Some(at) = self.search_changed {
            let wait = SEARCH_DELAY.saturating_sub(at.elapsed());
            if wait.is_zero() {
                self.search_changed = None;
                let q = self.search.trim().to_string();
                if q != self.query {
                    self.query = q;
                    self.page = 0;
                }
            } else {
                cx.backend.request_repaint_after(wait);
            }
        }

        let page_size = cx.prefs.page_size();
        let request = Request {
            db: cx.db,
            table: table.to_string(),
            page_size,
            page: self.page,
            sort: self.sort.clone(),
            query: self.query.clone(),
            refresh_key: cx.refresh_key,
            reload: self.reload,
        };
        let in_flight = self.loading.as_ref().map(|(r, _)| r);
        if self.loaded.as_ref() != Some(&request) && in_flight != Some(&request) {
            let q = TableQuery {
                table: request.table.clone(),
                limit: page_size,
                offset: request.page * page_size,
                order_by: request.sort.clone(),
                search: (!request.query.is_empty()).then(|| request.query.clone()),
            };
            // A newer request replaces an older one; the older result is ignored.
            self.loading = Some((request.clone(), cx.backend.table_data(cx.db, q)));
        }

        if let Some((req, job)) = self.loading.take() {
            match job.poll() {
                None => self.loading = Some((req, job)),
                Some(result) => {
                    match result {
                        Ok(d) => {
                            // The last page may disappear after rows were deleted.
                            let pages = (d.total_rows.max(0) as usize).div_ceil(req.page_size);
                            let last = pages.saturating_sub(1);
                            if self.page > last {
                                self.page = last;
                            }
                            self.data = Some(d);
                            self.error = None;
                        }
                        Err(e) => {
                            self.error = Some(e.to_string());
                            self.data = None;
                        }
                    }
                    self.grid.reset();
                    self.loaded = Some(req);
                }
            }
        }

        if let Some((job, done)) = self.saving.take() {
            match job.poll() {
                None => self.saving = Some((job, done)),
                Some(Ok(())) => {
                    self.cell = None;
                    self.reload += 1;
                    if let Some(msg) = done {
                        cx.toasts.success(msg);
                    }
                    // The form stays open only while its insert fails.
                    self.form = None;
                }
                Some(Err(e)) => cx.toasts.error(e.to_string()),
            }
        }
        self.exporter.poll(cx.backend, cx.toasts);
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut BrowserCtx) {
        let Some(table) = cx.table.map(str::to_string) else {
            placeholder(ui, "Select a table or view from the sidebar.", ZINC_500);
            return;
        };
        let (hint, editable) = edit_hint(cx.info);
        let page_size = cx.prefs.page_size();
        let is_table = cx.info.is_some_and(|i| i.kind == "table");

        // -- dialogs: add row, confirm delete ---------------------------------------------
        let saving = self.saving.is_some();
        match self.form.as_mut().and_then(|f| f.show(ui.ctx(), saving)) {
            Some(RowFormAction::Insert(values)) => self.insert(cx, values),
            Some(RowFormAction::Cancel) => self.form = None,
            None => {}
        }
        if let Some(c) = &self.confirm_delete {
            if let Some(yes) = c.show(ui.ctx()) {
                if yes {
                    let job = cx
                        .backend
                        .delete_row(cx.db, table.clone(), c.action.clone());
                    self.saving = Some((job, Some("Row deleted")));
                }
                self.confirm_delete = None;
            }
        }

        // -- top bar: search, hint, export -------------------------------------------------
        egui::Panel::top("browser-top")
            .frame(bar_frame(ZINC_900).stroke(Stroke::new(1.0, ZINC_800)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(ZINC_950)
                        .stroke(Stroke::new(1.0, ZINC_700))
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            ui.set_width(360.0f32.min(ui.available_width() - 260.0).max(160.0));
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(icons::SEARCH).size(SMALL).color(ZINC_500));
                                let clear_w = if self.search.is_empty() { 0.0 } else { 22.0 };
                                let edit = ui.add(
                                    egui::TextEdit::singleline(&mut self.search)
                                        .hint_text("Search all columns")
                                        .frame(egui::Frame::NONE)
                                        .desired_width(ui.available_width() - clear_w),
                                );
                                if edit.changed() {
                                    self.search_changed = Some(Instant::now());
                                    ui.ctx().request_repaint_after(SEARCH_DELAY);
                                }
                                if !self.search.is_empty()
                                    && super::widgets::icon_button(ui, icons::CLOSE, "Clear search")
                                        .clicked()
                                {
                                    self.search.clear();
                                    self.search_changed = Some(Instant::now());
                                }
                            });
                        });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(format) = export_buttons(ui, !self.exporter.busy()) {
                            let source = Source::Table {
                                db: cx.db,
                                table: table.clone(),
                            };
                            self.exporter.start(cx.backend, &table, source, format);
                        }
                        if is_table
                            && outline_button(ui, format!("{} Add row", icons::PLUS))
                                .on_hover_text("Insert a new row")
                                .clicked()
                        {
                            if let Some(info) = cx.info {
                                self.form = Some(RowForm::new(info));
                            }
                        }
                        ui.label(RichText::new(hint).size(SMALL).color(ZINC_500));
                    });
                });
            });

        // -- bottom bar: pagination -----------------------------------------------------------
        let total = self
            .data
            .as_ref()
            .map(|d| d.total_rows.max(0) as usize)
            .unwrap_or(0);
        let page_count = total.div_ceil(page_size).max(1);
        let from = if total == 0 {
            0
        } else {
            self.page * page_size + 1
        };
        let to = total.min((self.page + 1) * page_size);
        egui::Panel::bottom("browser-pages")
            .frame(bar_frame(ZINC_900).stroke(Stroke::new(1.0, ZINC_800)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled_ui(self.page > 0, |ui| {
                            outline_button(ui, format!("{} Previous", icons::PREV))
                        })
                        .inner
                        .clicked()
                    {
                        self.page = self.page.saturating_sub(1);
                    }
                    if ui
                        .add_enabled_ui(self.page + 1 < page_count, |ui| {
                            outline_button(ui, format!("Next {}", icons::NEXT))
                        })
                        .inner
                        .clicked()
                    {
                        self.page = (self.page + 1).min(page_count - 1);
                    }
                    ui.label(
                        RichText::new(format!("Page {} of {}", self.page + 1, page_count))
                            .size(SMALL)
                            .color(ZINC_400),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Rows {}–{} of {}",
                            thousands(from as i128),
                            thousands(to as i128),
                            thousands(total as i128)
                        ))
                        .size(SMALL)
                        .color(ZINC_500),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("page-size")
                            .selected_text(page_size.to_string())
                            .width(72.0)
                            .show_ui(ui, |ui| {
                                for n in PAGE_SIZES {
                                    if ui.selectable_label(n == page_size, n.to_string()).clicked()
                                        && n != page_size
                                    {
                                        cx.prefs.set_page_size(n);
                                        self.page = 0;
                                    }
                                }
                            });
                        ui.label(RichText::new("Rows per page").size(SMALL).color(ZINC_400));
                    });
                });
            });

        if let Some(err) = &self.error {
            egui::Panel::top("browser-error")
                .frame(egui::Frame::NONE)
                .show(ui, |ui| error_banner(ui, err));
        }

        if let Some(cell) = &self.cell {
            if self.inspector.show(ui, cell) {
                self.cell = None;
            }
        }

        egui::CentralPanel::no_frame().show(ui, |ui| {
            if self.loading.is_some() && self.data.is_some() {
                ui.set_opacity(0.7);
            }
            let Some(data) = &self.data else { return };
            if data.rows.is_empty() && !self.query.is_empty() {
                placeholder(ui, &format!("No rows match “{}”.", self.query), ZINC_500);
                return;
            }
            let view = GridView {
                columns: &data.columns,
                rows: &data.rows,
                row_offset: self.page * page_size,
                sort: self.sort.as_ref(),
                sortable: true,
                selected: self.cell.as_ref().map(|c| (c.row, c.column.as_str())),
                editable,
            };
            match self.grid.show(ui, &view) {
                Some(GridEvent::Sort(column)) => {
                    self.page = 0;
                    self.sort = next_sort(self.sort.as_ref(), &column);
                }
                Some(GridEvent::Select { row, column, value }) => {
                    self.cell = Some(CellSelection { row, column, value });
                }
                Some(GridEvent::Edit { row, column, value }) => {
                    match key_for_row(cx.info, data, row) {
                        Ok(key) => {
                            let job =
                                cx.backend
                                    .update_cell(cx.db, table.clone(), key, column, value);
                            self.saving = Some((job, None));
                        }
                        Err(e) => cx.toasts.error(e),
                    }
                }
                Some(GridEvent::SetSort(sort)) => {
                    self.page = 0;
                    self.sort = sort;
                }
                Some(GridEvent::DeleteRow(row)) => match key_for_row(cx.info, data, row) {
                    Ok(key) => {
                        let shown = self.page * page_size + row + 1;
                        self.confirm_delete = Some(Confirm::new(
                            "Delete row?",
                            format!("Row {shown} of {table} will be deleted. This cannot be undone."),
                            key,
                        ));
                    }
                    Err(e) => cx.toasts.error(e),
                },
                Some(GridEvent::Copied(what)) => cx.toasts.success(format!("{what} copied")),
                None => {}
            }
        });
    }
}

/// The primary-key values that identify row `row` of the page.
fn key_for_row(
    info: Option<&TableInfo>,
    data: &TableData,
    row: usize,
) -> Result<Vec<KeyPart>, String> {
    let info = info.ok_or("No table selected")?;
    let values = data.rows.get(row).ok_or("Row no longer exists")?;
    info.primary_key()
        .into_iter()
        .map(|c| {
            let at = data
                .columns
                .iter()
                .position(|n| n == &c.name)
                .ok_or_else(|| format!("Key column '{}' is not in the result", c.name))?;
            Ok(KeyPart {
                column: c.name.clone(),
                value: values[at].clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ColumnInfo;

    fn col(name: &str, pk: i64) -> ColumnInfo {
        ColumnInfo {
            cid: 0,
            name: name.into(),
            data_type: "INTEGER".into(),
            not_null: false,
            default_value: None,
            pk,
        }
    }

    fn table(kind: &str, cols: Vec<ColumnInfo>) -> TableInfo {
        TableInfo {
            name: "t".into(),
            kind: kind.into(),
            sql: None,
            columns: cols,
            foreign_keys: vec![],
        }
    }

    #[test]
    fn sort_cycles_asc_desc_none() {
        let s = next_sort(None, "a");
        assert_eq!(s, Some(("a".into(), SortDir::Asc)));
        let s = next_sort(s.as_ref(), "a");
        assert_eq!(s, Some(("a".into(), SortDir::Desc)));
        assert_eq!(next_sort(s.as_ref(), "a"), None);
        assert_eq!(next_sort(s.as_ref(), "b"), Some(("b".into(), SortDir::Asc)));
    }

    #[test]
    fn edit_hints() {
        assert_eq!(
            edit_hint(Some(&table("table", vec![col("id", 1)]))),
            ("Double-click a cell to edit", true)
        );
        assert_eq!(
            edit_hint(Some(&table("table", vec![col("x", 0)]))).0,
            "Read-only: the table has no primary key"
        );
        assert_eq!(
            edit_hint(Some(&table("view", vec![col("id", 1)]))).0,
            "Read-only: this is a view"
        );
    }

    #[test]
    fn row_keys_follow_pk_order() {
        let info = table("table", vec![col("b", 2), col("a", 1), col("v", 0)]);
        let data = TableData {
            columns: vec!["v".into(), "a".into(), "b".into()],
            rows: vec![vec![
                serde_json::json!("x"),
                serde_json::json!(1),
                serde_json::json!(2),
            ]],
            total_rows: 1,
        };
        let key = key_for_row(Some(&info), &data, 0).unwrap();
        assert_eq!(
            key.iter().map(|k| k.column.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(key[1].value, serde_json::json!(2));
        assert!(key_for_row(Some(&info), &data, 5).is_err());
    }
}
