//! A virtualized result grid: only visible rows are drawn, with a sticky header and row-number
//! column. Click selects a cell, a header click sorts, double-click edits (when allowed),
//! right-click opens a menu (copy, edit, set NULL, delete row, sort), Ctrl+C copies the
//! selected cell.

use super::format::{cell_text, clip_text, is_blob, row_json, row_tsv, truncate};
use super::theme::*;
use crate::domain::SortDir;
use eframe::egui::{
    self, text::LayoutJob, Color32, FontId, Key, Pos2, Rect, Sense, Stroke, TextFormat, Ui, Vec2,
};
use serde_json::Value;

const ROW_H: f32 = 28.0;
const COL_W: f32 = 180.0;
const NUM_W: f32 = 64.0;
const PAD: f32 = 8.0;
/// Cell text is cut to this many characters before layout; a cell shows far fewer.
const MAX_CELL_CHARS: usize = 256;

/// What the user did in the grid this frame.
#[derive(Debug, Clone, PartialEq)]
pub enum GridEvent {
    Sort(String),
    Select {
        row: usize,
        column: String,
        value: Value,
    },
    /// A cell edit to save; `None` sets NULL.
    Edit {
        row: usize,
        column: String,
        value: Option<String>,
    },
    /// Sort chosen from a header's menu (`None` clears it).
    SetSort(Option<(String, SortDir)>),
    DeleteRow(usize),
    /// Something was copied to the clipboard; the text says what.
    Copied(&'static str),
}

/// Where the pointer is in the grid.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Hit {
    Header(usize),
    Cell(usize, usize),
    Other,
}

pub struct GridView<'a> {
    pub columns: &'a [String],
    pub rows: &'a [Vec<Value>],
    /// Added to the displayed row number (paginated data).
    pub row_offset: usize,
    pub sort: Option<&'a (String, SortDir)>,
    pub sortable: bool,
    pub selected: Option<(usize, &'a str)>,
    pub editable: bool,
}

struct Editing {
    row: usize,
    col: usize,
    text: String,
    original: String,
    was_null: bool,
    started: bool,
    /// The editor has had focus; losing it after that cancels the edit.
    focused: bool,
}

/// Grid state kept between frames: the cell being edited and what the open menu is for.
#[derive(Default)]
pub struct Grid {
    editing: Option<Editing>,
    menu: Option<Hit>,
}

/// Right-click menu of a cell.
fn cell_menu(
    ui: &mut Ui,
    view: &GridView,
    r: usize,
    c: usize,
    edit_at: &mut Option<(usize, usize)>,
) -> Option<GridEvent> {
    let row = &view.rows[r];
    let v = row.get(c).unwrap_or(&Value::Null);
    let column = &view.columns[c];
    let mut event = None;
    let mut copy = |ui: &Ui, text: String, what: &'static str| {
        ui.ctx().copy_text(text);
        event = Some(GridEvent::Copied(what));
    };
    if ui
        .button(format!("{} Copy value", super::icons::COPY))
        .clicked()
    {
        copy(ui, clip_text(v), "Value");
    }
    if ui.button("Copy row").clicked() {
        copy(ui, row_tsv(row), "Row");
    }
    if ui.button("Copy row as JSON").clicked() {
        copy(ui, row_json(view.columns, row), "Row as JSON");
    }
    if ui.button("Copy column name").clicked() {
        copy(ui, column.clone(), "Column name");
    }
    if view.editable {
        ui.separator();
        let blob = is_blob(v);
        if ui
            .add_enabled(!blob, egui::Button::new("Edit cell"))
            .clicked()
        {
            *edit_at = Some((r, c));
        }
        if ui
            .add_enabled(!blob && !v.is_null(), egui::Button::new("Set to NULL"))
            .clicked()
        {
            event = Some(GridEvent::Edit {
                row: r,
                column: column.clone(),
                value: None,
            });
        }
        let delete =
            egui::RichText::new(format!("{} Delete row…", super::icons::TRASH)).color(RED_400);
        if ui.button(delete).clicked() {
            event = Some(GridEvent::DeleteRow(r));
        }
    }
    event
}

/// Right-click menu of a column header.
fn header_menu(ui: &mut Ui, view: &GridView, c: usize) -> Option<GridEvent> {
    let column = &view.columns[c];
    let mut event = None;
    if view.sortable {
        if ui
            .button(format!("{} Sort ascending", super::icons::SORT_ASC))
            .clicked()
        {
            event = Some(GridEvent::SetSort(Some((column.clone(), SortDir::Asc))));
        }
        if ui
            .button(format!("{} Sort descending", super::icons::SORT_DESC))
            .clicked()
        {
            event = Some(GridEvent::SetSort(Some((column.clone(), SortDir::Desc))));
        }
        if ui
            .add_enabled(view.sort.is_some(), egui::Button::new("Clear sort"))
            .clicked()
        {
            event = Some(GridEvent::SetSort(None));
        }
        ui.separator();
    }
    if ui
        .button(format!("{} Copy column name", super::icons::COPY))
        .clicked()
    {
        ui.ctx().copy_text(column.clone());
        event = Some(GridEvent::Copied("Column name"));
    }
    event
}

fn cell_job(v: &Value, width: f32) -> LayoutJob {
    let (text, color, italics) = match v {
        Value::Null => ("NULL".to_string(), ZINC_600, true),
        Value::Number(_) => (v.to_string(), SKY_300, false),
        _ if is_blob(v) => (cell_text(v), FUCHSIA_400.linear_multiply(0.8), false),
        _ => (cell_text(v), ZINC_200, false),
    };
    one_line_job(&text, mono(MONO), color, italics, width)
}

fn one_line_job(text: &str, font: FontId, color: Color32, italics: bool, width: f32) -> LayoutJob {
    let flat: String = truncate(text, MAX_CELL_CHARS)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let mut job = LayoutJob::single_section(
        flat,
        TextFormat {
            font_id: font,
            color,
            italics,
            ..Default::default()
        },
    );
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job
}

impl Grid {
    /// New data (another page, a reload after saving) ends any edit in progress.
    pub fn reset(&mut self) {
        self.editing = None;
        self.menu = None;
    }

    fn start_edit(&mut self, view: &GridView, r: usize, c: usize) {
        let Some(v) = view.rows.get(r).and_then(|row| row.get(c)) else {
            return;
        };
        if !view.editable || is_blob(v) {
            return;
        }
        let original = if v.is_null() {
            String::new()
        } else {
            cell_text(v)
        };
        self.editing = Some(Editing {
            row: r,
            col: c,
            text: original.clone(),
            original,
            was_null: v.is_null(),
            started: false,
            focused: false,
        });
    }

    pub fn show(&mut self, ui: &mut Ui, view: &GridView) -> Option<GridEvent> {
        if view.columns.is_empty() {
            super::widgets::placeholder(ui, "No columns", ZINC_500);
            return None;
        }
        let mut event = None;
        let ncols = view.columns.len();
        let body_rows = view.rows.len().max(1);
        let total = Vec2::new(
            NUM_W + ncols as f32 * COL_W,
            ROW_H * (body_rows as f32 + 1.0),
        );

        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let width = total.x.max(viewport.width());
                ui.set_min_size(Vec2::new(width, total.y));
                let origin = ui.max_rect().min;
                let clip = ui.clip_rect();
                let to_screen = |x: f32, y: f32| origin + Vec2::new(x, y);
                let painter = ui.painter_at(clip);

                // Pixel positions (screen) of the sticky header row and # column.
                let head_y = to_screen(0.0, viewport.min.y).y;
                let num_x = to_screen(viewport.min.x, 0.0).x;
                let col_x = |c: usize| to_screen(NUM_W + c as f32 * COL_W, 0.0).x;
                let row_y = |r: usize| to_screen(0.0, ROW_H * (r as f32 + 1.0)).y;

                // One response for the whole area; the cell under the pointer is computed.
                let area = ui.interact(clip, ui.scope_id().with("grid-area"), Sense::click());
                let hit_at = |p: Pos2| -> Hit {
                    let cx = ((p.x - origin.x - NUM_W) / COL_W).floor();
                    let col = (cx >= 0.0 && (cx as usize) < ncols && p.x >= num_x + NUM_W)
                        .then_some(cx as usize);
                    if p.y < head_y + ROW_H {
                        return col.map(Hit::Header).unwrap_or(Hit::Other);
                    }
                    let ry = ((p.y - origin.y) / ROW_H).floor() - 1.0;
                    match col {
                        Some(c) if ry >= 0.0 && (ry as usize) < view.rows.len() => {
                            Hit::Cell(ry as usize, c)
                        }
                        _ => Hit::Other,
                    }
                };
                let hover = area.hover_pos().map(hit_at).unwrap_or(Hit::Other);

                // -- body -------------------------------------------------------------
                let first = ((viewport.min.y / ROW_H).floor() as usize).saturating_sub(1);
                let last = ((viewport.max.y / ROW_H).ceil() as usize).min(view.rows.len());
                let first_col = (((viewport.min.x - NUM_W) / COL_W).floor().max(0.0)) as usize;
                let last_col =
                    ((((viewport.max.x - NUM_W) / COL_W).ceil().max(0.0)) as usize).min(ncols);
                let line = Stroke::new(1.0, ZINC_900);

                for r in first..last {
                    let y = row_y(r);
                    let row_rect = Rect::from_min_max(
                        Pos2::new(origin.x, y),
                        Pos2::new(origin.x + width, y + ROW_H),
                    );
                    if matches!(hover, Hit::Cell(hr, _) if hr == r) {
                        painter.rect_filled(row_rect, 0.0, ZINC_800.linear_multiply(0.5));
                    }
                    painter.hline(row_rect.x_range(), row_rect.bottom() - 0.5, line);
                    for c in first_col..last_col {
                        let rect =
                            Rect::from_min_size(Pos2::new(col_x(c), y), Vec2::new(COL_W, ROW_H));
                        let is_sel = view
                            .selected
                            .is_some_and(|(sr, sc)| sr == r && sc == view.columns[c]);
                        if is_sel {
                            painter.rect_filled(rect, 0.0, SKY_CELL);
                            painter.rect_stroke(
                                rect.shrink(0.5),
                                0.0,
                                Stroke::new(1.0, SKY_500),
                                egui::StrokeKind::Inside,
                            );
                        }
                        painter.vline(rect.right() - 0.5, rect.y_range(), line);
                        let editing_here = self
                            .editing
                            .as_ref()
                            .is_some_and(|e| e.row == r && e.col == c);
                        if editing_here {
                            continue;
                        }
                        let v = view.rows[r].get(c).unwrap_or(&Value::Null);
                        let galley = ui.fonts_mut(|f| f.layout_job(cell_job(v, COL_W - 2.0 * PAD)));
                        let pos =
                            Pos2::new(rect.left() + PAD, rect.center().y - galley.size().y / 2.0);
                        painter.galley(pos, galley, ZINC_200);
                    }
                }
                if view.rows.is_empty() {
                    let rect = Rect::from_min_size(
                        Pos2::new(num_x, row_y(0)),
                        Vec2::new(viewport.width(), ROW_H * 2.0),
                    );
                    painter.text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "No rows",
                        FontId::proportional(TEXT),
                        ZINC_500,
                    );
                }

                // -- sticky row numbers -------------------------------------------------
                let num_line = Stroke::new(1.0, ZINC_800);
                for r in first..last {
                    let rect =
                        Rect::from_min_size(Pos2::new(num_x, row_y(r)), Vec2::new(NUM_W, ROW_H));
                    painter.rect_filled(rect, 0.0, ZINC_950);
                    painter.vline(rect.right() - 0.5, rect.y_range(), num_line);
                    painter.text(
                        Pos2::new(rect.right() - PAD, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        (view.row_offset + r + 1).to_string(),
                        mono(MONO),
                        ZINC_600,
                    );
                }

                // -- sticky header ------------------------------------------------------
                let head =
                    Rect::from_min_size(Pos2::new(origin.x, head_y), Vec2::new(width, ROW_H));
                painter.rect_filled(head, 0.0, ZINC_900);
                painter.hline(
                    head.x_range(),
                    head.bottom() - 0.5,
                    Stroke::new(1.0, ZINC_700),
                );
                for c in first_col..last_col {
                    let rect =
                        Rect::from_min_size(Pos2::new(col_x(c), head_y), Vec2::new(COL_W, ROW_H));
                    if view.sortable && hover == Hit::Header(c) {
                        painter.rect_filled(rect.shrink2(Vec2::new(0.0, 0.5)), 0.0, ZINC_800);
                    }
                    painter.vline(rect.right() - 0.5, rect.y_range(), num_line);
                    let name = &view.columns[c];
                    let arrow = view
                        .sort
                        .filter(|(col, _)| col == name)
                        .map(|(_, d)| match d {
                            SortDir::Asc => super::icons::SORT_ASC,
                            SortDir::Desc => super::icons::SORT_DESC,
                        });
                    let text_w = COL_W - 2.0 * PAD - if arrow.is_some() { 16.0 } else { 0.0 };
                    let mut job = one_line_job(name, mono(MONO), ZINC_200, false, text_w);
                    if let Some(s) = job.sections.first_mut() {
                        s.format.font_id = FontId::new(MONO, egui::FontFamily::Monospace);
                    }
                    let galley = ui.fonts_mut(|f| f.layout_job(job));
                    let gw = galley.size().x;
                    let pos = Pos2::new(rect.left() + PAD, rect.center().y - galley.size().y / 2.0);
                    painter.galley(pos, galley, ZINC_200);
                    if let Some(a) = arrow {
                        painter.text(
                            Pos2::new(pos.x + gw + 4.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            a,
                            FontId::proportional(11.0),
                            SKY_400,
                        );
                    }
                }
                let corner = Rect::from_min_size(Pos2::new(num_x, head_y), Vec2::new(NUM_W, ROW_H));
                painter.rect_filled(corner, 0.0, ZINC_900);
                painter.vline(corner.right() - 0.5, corner.y_range(), num_line);
                painter.hline(
                    corner.x_range(),
                    corner.bottom() - 0.5,
                    Stroke::new(1.0, ZINC_700),
                );
                painter.text(
                    Pos2::new(corner.right() - PAD, corner.center().y),
                    egui::Align2::RIGHT_CENTER,
                    "#",
                    mono(MONO),
                    ZINC_600,
                );

                // -- pointer ------------------------------------------------------------
                if let Some(p) = area.interact_pointer_pos() {
                    match hit_at(p) {
                        Hit::Header(c) if area.clicked() && view.sortable => {
                            event = Some(GridEvent::Sort(view.columns[c].clone()));
                        }
                        Hit::Cell(r, c) if area.double_clicked() => self.start_edit(view, r, c),
                        Hit::Cell(r, c) if area.clicked() || area.secondary_clicked() => {
                            event = Some(GridEvent::Select {
                                row: r,
                                column: view.columns[c].clone(),
                                value: view.rows[r].get(c).cloned().unwrap_or(Value::Null),
                            });
                        }
                        _ => {}
                    }
                    if area.secondary_clicked() {
                        self.menu = Some(hit_at(p));
                    }
                }

                // -- right-click menu ---------------------------------------------------------
                let target = self.menu;
                let mut edit_at = None;
                area.context_menu(|ui| match target {
                    Some(Hit::Cell(r, c)) if r < view.rows.len() && c < ncols => {
                        if let Some(e) = cell_menu(ui, view, r, c, &mut edit_at) {
                            event = Some(e);
                        }
                    }
                    Some(Hit::Header(c)) if c < ncols => {
                        if let Some(e) = header_menu(ui, view, c) {
                            event = Some(e);
                        }
                    }
                    _ => ui.close(),
                });
                if let Some((r, c)) = edit_at {
                    self.start_edit(view, r, c);
                }

                // -- Ctrl+C copies the selected cell when no text field has focus --------------
                let copy_pressed = ui.input(|i| i.events.contains(&egui::Event::Copy));
                if copy_pressed && ui.ctx().memory(|m| m.focused().is_none()) {
                    if let Some((r, name)) = view.selected {
                        let c = view.columns.iter().position(|n| n == name);
                        if let Some(v) = c.and_then(|c| view.rows.get(r)?.get(c)) {
                            ui.ctx().copy_text(clip_text(v));
                            event = Some(GridEvent::Copied("Value"));
                        }
                    }
                }
                if view.sortable && matches!(hover, Hit::Header(_)) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }

                // -- inline editor --------------------------------------------------------
                if let Some(ed) = &mut self.editing {
                    if ed.row >= view.rows.len() || ed.col >= ncols {
                        self.editing = None;
                    } else {
                        let rect = Rect::from_min_size(
                            Pos2::new(col_x(ed.col), row_y(ed.row)),
                            Vec2::new(COL_W, ROW_H),
                        )
                        .shrink2(Vec2::new(4.0, 2.0));
                        let null_rect = Rect::from_min_max(
                            Pos2::new(rect.right() - 36.0, rect.top()),
                            rect.max,
                        );
                        let input_rect = Rect::from_min_max(
                            rect.min,
                            Pos2::new(null_rect.left() - 4.0, rect.bottom()),
                        );
                        let id = ui.scope_id().with(("cell-edit", ed.row, ed.col));
                        let out = egui::TextEdit::singleline(&mut ed.text)
                            .id(id)
                            .font(mono(MONO))
                            .hint_text(if ed.was_null { "NULL" } else { "" })
                            .margin(Vec2::new(4.0, 2.0))
                            .align(egui::Align2::LEFT_CENTER)
                            .show(&mut ui.new_child(egui::UiBuilder::new().max_rect(input_rect)));
                        let resp = out.response;
                        ui.painter().rect_stroke(
                            input_rect,
                            3.0,
                            Stroke::new(1.0, SKY_500),
                            egui::StrokeKind::Inside,
                        );
                        let null_btn = ui
                            .put(
                                null_rect,
                                egui::Button::new(
                                    egui::RichText::new("NULL").size(10.0).color(ZINC_400),
                                )
                                .stroke(Stroke::new(1.0, ZINC_700))
                                .fill(ZINC_950),
                            )
                            .on_hover_text("Set to NULL");

                        if !ed.started {
                            ed.started = true;
                            resp.request_focus();
                            let mut state = out.state;
                            let end = egui::text::CCursor::new(ed.text.chars().count());
                            state
                                .cursor
                                .set_char_range(Some(egui::text::CCursorRange::two(
                                    egui::text::CCursor::new(0),
                                    end,
                                )));
                            state.store(ui.ctx(), id);
                        }

                        let (enter, escape) =
                            ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                        if null_btn.clicked() {
                            let (row, col, was_null) = (ed.row, ed.col, ed.was_null);
                            self.editing = None;
                            if !was_null {
                                event = Some(GridEvent::Edit {
                                    row,
                                    column: view.columns[col].clone(),
                                    value: None,
                                });
                            }
                        } else if escape {
                            self.editing = None;
                        } else if resp.lost_focus() && enter {
                            let (row, col) = (ed.row, ed.col);
                            let changed = ed.text != ed.original;
                            let value = std::mem::take(&mut ed.text);
                            self.editing = None;
                            if changed {
                                event = Some(GridEvent::Edit {
                                    row,
                                    column: view.columns[col].clone(),
                                    value: Some(value),
                                });
                            }
                        } else if resp.has_focus() {
                            ed.focused = true;
                        } else if ed.focused && !null_btn.is_pointer_button_down_on() {
                            // Focus moved elsewhere (blur): cancel.
                            self.editing = None;
                        }
                    }
                }
            });
        event
    }
}
