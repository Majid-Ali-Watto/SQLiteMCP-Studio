//! The SQL tab: one editor per open database (text and results survive switching), with
//! highlighting, completion, history, saved queries and a result grid.

use super::backend::{Backend, Job};
use super::exporter::{export_buttons, Exporter, Source};
use super::format::{one_line, plural, thousands, truncate};
use super::grid::{Grid, GridEvent, GridView};
use super::icons;
use super::inspector::{CellSelection, Inspector};
use super::prefs::{PaneSize, Prefs};
use super::sql_syntax::{completions, highlight, word_before};
use super::theme::*;
use super::widgets::{
    bar_frame, error_banner, outline_button, pill, placeholder, primary_button, warning_banner,
    Confirm, Toasts,
};
use crate::domain::{QueryResult, Schema, Snippet};
use eframe::egui::{
    self, text::CCursor, text::CCursorRange, Align, Key, Layout, Modifiers, RichText, Stroke, Ui,
    Vec2,
};

pub const DEFAULT_SQL: &str = "-- Ctrl/Cmd + Enter to run\nSELECT name, type FROM sqlite_master;\n";
const EDITOR_FONT: f32 = 13.0;

struct Completion {
    /// Char index where the word being completed starts.
    start: usize,
    items: Vec<String>,
    selected: usize,
}

pub struct SqlEditor {
    db: u32,
    text: String,
    /// Text selected in the editor: when there is some, only that part runs.
    selection: String,
    result: Option<QueryResult>,
    /// The SQL that made `result`: the text may have changed since.
    result_sql: String,
    error: Option<String>,
    running: Option<(String, Job<QueryResult>)>,
    /// A statement template being built for this editor.
    snippet: Option<Job<String>>,
    cell: Option<CellSelection>,
    completion: Option<Completion>,
    /// Cursor to place after a completion is inserted.
    place_cursor: Option<usize>,
    saved_current: Option<String>,
    naming: Option<String>,
    focus_name: bool,
    confirm_delete: Option<Confirm<String>>,
    grid: Grid,
    inspector: Inspector,
    exporter: Exporter,
    editor_size: PaneSize,
}

/// What the editor needs from the rest of the app each frame.
pub struct EditorCtx<'a> {
    pub backend: &'a Backend,
    pub prefs: &'a mut Prefs,
    pub toasts: &'a mut Toasts,
    pub schema: Option<&'a Schema>,
}

impl SqlEditor {
    pub fn new(db: u32) -> Self {
        Self {
            db,
            text: DEFAULT_SQL.to_string(),
            selection: String::new(),
            result: None,
            result_sql: String::new(),
            error: None,
            running: None,
            snippet: None,
            cell: None,
            completion: None,
            place_cursor: None,
            saved_current: None,
            naming: None,
            focus_name: false,
            confirm_delete: None,
            grid: Grid::default(),
            inspector: Inspector::default(),
            exporter: Exporter::default(),
            editor_size: PaneSize::default(),
        }
    }

    /// Rows returned by the last query, for the status bar.
    pub fn row_count(&self) -> Option<usize> {
        self.result
            .as_ref()
            .filter(|r| r.returns_rows)
            .map(|r| r.rows.len())
    }

    #[cfg(test)]
    pub fn set_text(&mut self, text: &str) {
        self.text = text.to_string();
    }

    #[cfg(test)]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Adds SQL from elsewhere (a template, a CREATE statement). It replaces the untouched
    /// starter text; otherwise it goes after what is there, separated by a blank line.
    pub fn insert_sql(&mut self, sql: &str) {
        let current = self.text.trim_end();
        if current.is_empty() || self.text == DEFAULT_SQL {
            self.text = format!("{sql}\n");
        } else {
            self.text = format!("{current}\n\n{sql}\n");
        }
        self.completion = None;
        self.place_cursor = Some(self.text.chars().count());
    }

    /// Builds a statement template for `table` and adds it when ready.
    pub fn request_snippet(&mut self, backend: &Backend, table: &str, kind: Snippet) {
        self.snippet = Some(backend.snippet(self.db, table.to_string(), kind));
    }

    #[cfg(test)]
    pub fn result(&self) -> Option<&QueryResult> {
        self.result.as_ref()
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.running.is_some()
    }

    /// Runs the selection if there is one, else the whole text.
    pub fn run(&mut self, backend: &Backend, prefs: &mut Prefs) {
        let sql = if self.selection.trim().is_empty() {
            self.text.clone()
        } else {
            self.selection.clone()
        };
        if self.running.is_some() || sql.trim().is_empty() {
            return;
        }
        self.error = None;
        self.cell = None;
        prefs.add_sql_history(&sql);
        self.running = Some((sql.clone(), backend.run_sql(self.db, sql)));
    }

    /// Applies a finished query. Returns true when it changed data (the app then refreshes).
    pub fn update(&mut self, backend: &Backend, toasts: &mut Toasts) -> bool {
        let mut mutated = false;
        if let Some((sql, job)) = self.running.take() {
            match job.poll() {
                None => self.running = Some((sql, job)),
                Some(Ok(r)) => {
                    mutated = r.rows_affected > 0 || !r.returns_rows;
                    self.result = Some(r);
                    self.result_sql = sql;
                    self.grid.reset();
                }
                Some(Err(e)) => {
                    self.error = Some(e.to_string());
                    self.result = None;
                }
            }
        }
        if let Some(job) = self.snippet.take() {
            match job.poll() {
                None => self.snippet = Some(job),
                Some(Ok(sql)) => self.insert_sql(&sql),
                Some(Err(e)) => toasts.error(e.to_string()),
            }
        }
        self.exporter.poll(backend, toasts);
        mutated
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        // Answer to "delete saved query?".
        if let Some(c) = &self.confirm_delete {
            if let Some(yes) = c.show(ui.ctx()) {
                if yes {
                    cx.prefs.delete_saved_query(&c.action);
                    self.saved_current = None;
                }
                self.confirm_delete = None;
            }
        }

        self.toolbar(ui, cx);

        // -- editor, resizable -----------------------------------------------------------
        let height = cx.prefs.layout("sqlEditorHeight", 220.0, 80.0, 600.0);
        let editor = egui::Panel::top("sql-editor")
            .resizable(true)
            .default_size(height)
            .size_range(80.0..=600.0)
            .frame(egui::Frame::new().fill(ZINC_950))
            .show(ui, |ui| self.editor(ui, cx));
        let down = ui.input(|i| i.pointer.any_down());
        if let Some(h) = self.editor_size.track(editor.response.rect.height(), down) {
            cx.prefs.set_layout("sqlEditorHeight", h);
        }

        if let Some(err) = &self.error {
            egui::Panel::top("sql-error")
                .frame(egui::Frame::NONE)
                .show(ui, |ui| error_banner(ui, err));
        }
        if let Some(r) = self.result.as_ref().filter(|r| r.truncated) {
            let text = format!(
                "Results truncated to the first {} rows.",
                thousands(r.rows.len() as i128)
            );
            egui::Panel::top("sql-truncated")
                .frame(egui::Frame::NONE)
                .show(ui, |ui| warning_banner(ui, &text));
        }

        if let Some(cell) = &self.cell {
            if self.inspector.show(ui, cell) {
                self.cell = None;
            }
        }

        egui::CentralPanel::no_frame().show(ui, |ui| match &self.result {
            Some(r) if r.returns_rows => {
                let view = GridView {
                    columns: &r.columns,
                    rows: &r.rows,
                    row_offset: 0,
                    sort: None,
                    sortable: false,
                    selected: self.cell.as_ref().map(|c| (c.row, c.column.as_str())),
                    editable: false,
                };
                match self.grid.show(ui, &view) {
                    Some(GridEvent::Select { row, column, value }) => {
                        self.cell = Some(CellSelection { row, column, value });
                    }
                    Some(GridEvent::Copied(what)) => cx.toasts.success(format!("{what} copied")),
                    _ => {}
                }
            }
            Some(_) if self.error.is_none() => placeholder(ui, "Statement executed.", ZINC_600),
            None if self.error.is_none() => placeholder(ui, "Results appear here.", ZINC_600),
            _ => {}
        });
    }

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        egui::Panel::top("sql-toolbar")
            .frame(bar_frame(ZINC_900).stroke(Stroke::new(1.0, ZINC_800)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let has_sel = !self.selection.trim().is_empty();
                    let label = if self.running.is_some() {
                        "Running…"
                    } else if has_sel {
                        "Run selection"
                    } else {
                        "Run"
                    };
                    let run = ui
                        .add_enabled_ui(self.running.is_none(), |ui| {
                            primary_button(ui, format!("{} {label}", icons::PLAY), EMERALD_600)
                        })
                        .inner;
                    if run.clicked() {
                        self.run(cx.backend, cx.prefs);
                    }
                    let hint = if has_sel {
                        "Ctrl/Cmd + Enter runs the selection"
                    } else {
                        "Ctrl/Cmd + Enter"
                    };
                    ui.label(RichText::new(hint).size(SMALL).color(ZINC_500));
                    self.history(ui, cx);
                    self.saved_queries(ui, cx);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Right to left: rows-affected, time, export.
                        if let Some(r) = &self.result {
                            if !r.returns_rows {
                                pill(
                                    ui,
                                    &format!("{} affected", plural(r.rows_affected, "row")),
                                    EMERALD_300,
                                    EMERALD_950,
                                    EMERALD_800,
                                );
                            }
                            pill(
                                ui,
                                &format!("{} {} ms", icons::CLOCK, r.execution_time_ms),
                                ZINC_300,
                                ZINC_800,
                                ZINC_700,
                            );
                            if r.returns_rows {
                                if let Some(format) = export_buttons(ui, !self.exporter.busy()) {
                                    let (columns, rows) = (r.columns.clone(), r.rows.clone());
                                    let source = if r.truncated {
                                        Source::Query {
                                            db: self.db,
                                            sql: self.result_sql.clone(),
                                            columns,
                                            held: rows,
                                        }
                                    } else {
                                        Source::Rows { columns, rows }
                                    };
                                    self.exporter
                                        .start(cx.backend, "query-result", source, format);
                                }
                            }
                        }
                    });
                });
            });
    }

    fn history(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        if cx.prefs.sql_history().is_empty() {
            return;
        }
        ui.label(RichText::new(icons::HISTORY).size(SMALL).color(ZINC_400));
        let mut pick = None;
        let mut clear = false;
        egui::ComboBox::from_id_salt(("sql-history", self.db))
            .selected_text(RichText::new("History").size(SMALL))
            .width(160.0)
            .height(400.0)
            .show_ui(ui, |ui| {
                ui.set_min_width(320.0);
                for q in cx.prefs.sql_history() {
                    let label = truncate(&one_line(q), 80);
                    if ui
                        .selectable_label(false, RichText::new(label).font(mono(MONO)))
                        .clicked()
                    {
                        pick = Some(q.clone());
                    }
                }
                ui.separator();
                if ui.selectable_label(false, "Clear history").clicked() {
                    clear = true;
                }
            });
        if let Some(q) = pick {
            self.text = q;
        }
        if clear {
            cx.prefs.clear_sql_history();
        }
    }

    fn saved_queries(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        ui.label(RichText::new(icons::BOOKMARK).size(SMALL).color(ZINC_400));
        if !cx.prefs.saved_queries().is_empty() {
            let mut load = None;
            egui::ComboBox::from_id_salt(("saved-queries", self.db))
                .selected_text(
                    RichText::new(self.saved_current.as_deref().unwrap_or("Saved queries"))
                        .size(SMALL),
                )
                .width(144.0)
                .show_ui(ui, |ui| {
                    for q in cx.prefs.saved_queries() {
                        let current = self.saved_current.as_deref() == Some(q.name.as_str());
                        if ui.selectable_label(current, &q.name).clicked() {
                            load = Some((q.name.clone(), q.sql.clone()));
                        }
                    }
                });
            if let Some((name, sql)) = load {
                self.text = sql;
                self.saved_current = Some(name);
            }
        }
        if let Some(draft) = &mut self.naming {
            let edit = ui.add(
                egui::TextEdit::singleline(draft)
                    .hint_text("Query name")
                    .char_limit(80)
                    .desired_width(144.0),
            );
            if std::mem::take(&mut self.focus_name) {
                edit.request_focus();
            }
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let escape =
                ui.input(|i| i.key_pressed(Key::Escape)) && (edit.has_focus() || edit.lost_focus());
            let can_save = !draft.trim().is_empty();
            let save = ui
                .add_enabled_ui(can_save, |ui| outline_button(ui, "Save"))
                .inner
                .clicked();
            let cancel = outline_button(ui, "Cancel").clicked();
            if (save || enter) && can_save {
                let name = draft.clone();
                if let Some(stored) = cx.prefs.save_query(&name, &self.text) {
                    self.saved_current = Some(stored);
                }
                self.naming = None;
            } else if cancel || escape {
                self.naming = None;
            }
        } else {
            let save = ui
                .add_enabled_ui(!self.text.trim().is_empty(), |ui| {
                    outline_button(ui, "Save query")
                })
                .inner
                .on_hover_text("Save this query under a name");
            if save.clicked() {
                self.naming = Some(self.saved_current.clone().unwrap_or_default());
                self.focus_name = true;
            }
            if let Some(name) = &self.saved_current {
                let del = outline_button(ui, icons::TRASH)
                    .on_hover_text("Delete the selected saved query");
                if del.clicked() {
                    self.confirm_delete = Some(Confirm::new(
                        "Delete saved query",
                        format!("Delete the saved query \"{name}\"?"),
                        name.clone(),
                    ));
                }
            }
        }
    }

    fn editor(&mut self, ui: &mut Ui, cx: &mut EditorCtx) {
        let id = ui.scope_id().with(("sql-text", self.db));
        let focused = ui.ctx().memory(|m| m.has_focus(id));

        // Keys handled before the text box sees them.
        if focused && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
            self.completion = None;
            self.run(cx.backend, cx.prefs);
        }
        let mut accept = None;
        if let Some(c) = &mut self.completion {
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    c.selected = (c.selected + 1) % c.items.len();
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    c.selected = (c.selected + c.items.len() - 1) % c.items.len();
                }
                if i.consume_key(Modifiers::NONE, Key::Enter)
                    || i.consume_key(Modifiers::NONE, Key::Tab)
                {
                    accept = Some(c.selected);
                }
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    accept = None;
                    c.items.clear();
                }
            });
            if c.items.is_empty() {
                self.completion = None;
            }
        }
        if let Some(index) = accept {
            self.accept_completion(index);
        }

        let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, wrap: f32| {
            // Long lines scroll sideways instead of wrapping, as in a code editor.
            let _ = wrap;
            let job = highlight(text.as_str());
            ui.fonts_mut(|f| f.layout_job(job))
        };

        // The text box fills the pane, so a click anywhere in it places the cursor.
        let pane = ui.available_size();
        let mut output = None;
        egui::ScrollArea::both()
            .id_salt(("sql-scroll", self.db))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // Line numbers.
                    let lines = self.text.split('\n').count().max(1);
                    let numbers: String = (1..=lines).map(|n| format!("{n}\n")).collect();
                    egui::Frame::new()
                        .fill(ZINC_900)
                        .inner_margin(egui::Margin {
                            left: 8,
                            right: 8,
                            top: 4,
                            bottom: 4,
                        })
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(numbers.trim_end())
                                        .font(mono(EDITOR_FONT))
                                        .color(ZINC_600),
                                )
                                .selectable(false),
                            );
                        });
                    let out = egui::TextEdit::multiline(&mut self.text)
                        .id(id)
                        .code_editor()
                        .frame(egui::Frame::NONE)
                        .margin(Vec2::new(8.0, 4.0))
                        .desired_width(ui.available_width().max(100.0))
                        .min_size(Vec2::new(0.0, pane.y))
                        .lock_focus(true)
                        .layouter(&mut layouter)
                        .show(ui);
                    output = Some(out);
                });
            });
        let Some(mut out) = output else { return };

        if let Some(pos) = self.place_cursor.take() {
            out.state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(pos))));
            out.state.clone().store(ui.ctx(), id);
            out.response.request_focus();
        }

        self.selection = out
            .cursor_range
            .map(|r| r.slice_str(&self.text).to_string())
            .unwrap_or_default();

        // Completion: re-evaluated whenever the text changes.
        let cursor = out.cursor_range.map(|r| r.primary.index.0);
        if out.response.changed() {
            self.completion = cursor.and_then(|at| {
                let (start, word, qualifier) = word_before(&self.text, at);
                if word.is_empty() && qualifier.is_none() {
                    return None;
                }
                let items = completions(cx.schema, &word, qualifier.as_deref());
                (!items.is_empty()).then_some(Completion {
                    start,
                    items,
                    selected: 0,
                })
            });
        }
        if !out.response.has_focus() && !out.response.lost_focus() {
            self.completion = None;
        }

        // The completion list, under the cursor.
        let mut clicked = None;
        if let (Some(c), Some(range)) = (&self.completion, out.cursor_range) {
            let at = out.galley.pos_from_cursor(range.primary);
            let pos = out.galley_pos + at.left_bottom().to_vec2() + Vec2::new(0.0, 2.0);
            egui::Area::new(id.with("completion"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(200.0);
                        egui::ScrollArea::vertical()
                            .max_height(220.0)
                            .show(ui, |ui| {
                                for (i, item) in c.items.iter().enumerate() {
                                    let label = ui.selectable_label(
                                        i == c.selected,
                                        RichText::new(item).font(mono(MONO)),
                                    );
                                    if i == c.selected {
                                        label.scroll_to_me(None);
                                    }
                                    if label.clicked() {
                                        clicked = Some(i);
                                    }
                                }
                            });
                    });
                });
        }
        if let Some(i) = clicked {
            self.accept_completion(i);
        }
    }

    /// Replaces the word being typed with completion `index`.
    fn accept_completion(&mut self, index: usize) {
        let Some(c) = self.completion.take() else {
            return;
        };
        let Some(item) = c.items.get(index) else {
            return;
        };
        let byte = |chars: usize| {
            self.text
                .char_indices()
                .nth(chars)
                .map_or(self.text.len(), |(b, _)| b)
        };
        let range = byte(c.start)..byte(c.start + self.word_len_from(c.start));
        self.text.replace_range(range, item);
        self.place_cursor = Some(c.start + item.chars().count());
    }

    /// Length (chars) of the word starting at char index `start`.
    fn word_len_from(&self, start: usize) -> usize {
        self.text
            .chars()
            .skip(start)
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .count()
    }
}
