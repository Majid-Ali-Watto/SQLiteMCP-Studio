//! Side panel showing the full value of the selected cell, JSON pretty-printed, with copy.

use super::format::{cell_text, is_blob, try_pretty_json};
use super::icons;
use super::theme::*;
use super::widgets::icon_button;
use eframe::egui::{self, Frame, Margin, RichText, Stroke, Ui};
use serde_json::Value;
use std::time::{Duration, Instant};

/// The selected cell of a grid.
#[derive(Debug, Clone, PartialEq)]
pub struct CellSelection {
    pub row: usize,
    pub column: String,
    pub value: Value,
}

pub fn type_label(v: &Value) -> &'static str {
    match v {
        Value::Null => "NULL",
        Value::Number(n) if n.is_i64() || n.is_u64() => "INTEGER",
        Value::Number(_) => "REAL",
        _ if is_blob(v) => "BLOB",
        _ => "TEXT",
    }
}

/// Text shown for a cell, and whether it is pretty-printed JSON.
pub fn display_text(v: &Value) -> (String, bool) {
    match try_pretty_json(v) {
        Some(p) => (p, true),
        None => (cell_text(v), false),
    }
}

#[derive(Default)]
pub struct Inspector {
    copied_until: Option<Instant>,
}

impl Inspector {
    /// Draws the panel. Returns true when it should close.
    pub fn show(&mut self, ui: &mut Ui, cell: &CellSelection) -> bool {
        let mut close = false;
        let (text, json) = display_text(&cell.value);
        egui::Panel::right("cell-inspector")
            .exact_size(384.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(ZINC_900)
                    .stroke(Stroke::new(1.0, ZINC_800)),
            )
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width() - 64.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&cell.column)
                                            .font(mono(TEXT))
                                            .strong()
                                            .color(ZINC_100),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&cell.column);
                                let mut meta =
                                    format!("Row {} · {}", cell.row + 1, type_label(&cell.value));
                                if let Value::String(s) = &cell.value {
                                    meta.push_str(&format!(
                                        " · {} chars",
                                        s.encode_utf16().count()
                                    ));
                                }
                                if json {
                                    meta.push_str(" · JSON");
                                }
                                ui.label(RichText::new(meta).size(SMALL).color(ZINC_500));
                            });
                            let copied = self.copied_until.is_some_and(|t| t > Instant::now());
                            let glyph = if copied { icons::CHECK } else { icons::COPY };
                            let copy = if copied {
                                ui.add(
                                    egui::Button::new(RichText::new(glyph).color(EMERALD_400))
                                        .frame(false),
                                )
                                .on_hover_text("Copy value")
                            } else {
                                icon_button(ui, glyph, "Copy value")
                            };
                            if copy.clicked() {
                                ui.ctx().copy_text(text.clone());
                                let wait = Duration::from_millis(1200);
                                self.copied_until = Some(Instant::now() + wait);
                                ui.ctx().request_repaint_after(wait);
                            }
                            if icon_button(ui, icons::CLOSE, "Close").clicked() {
                                close = true;
                            }
                        });
                    });
                ui.separator();
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
                            let rich = RichText::new(&text).font(mono(MONO));
                            let rich = if cell.value.is_null() {
                                rich.italics().color(ZINC_600)
                            } else {
                                rich.color(ZINC_200)
                            };
                            ui.add(egui::Label::new(rich).wrap().selectable(true));
                        });
                    });
            });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn type_labels_and_text() {
        assert_eq!(type_label(&Value::Null), "NULL");
        assert_eq!(type_label(&json!(3)), "INTEGER");
        assert_eq!(type_label(&json!(1.5)), "REAL");
        assert_eq!(type_label(&json!("<BLOB: 3 bytes>")), "BLOB");
        assert_eq!(type_label(&json!("x")), "TEXT");
        assert_eq!(
            display_text(&json!(r#"{"a":1}"#)),
            ("{\n  \"a\": 1\n}".into(), true)
        );
        assert_eq!(display_text(&Value::Null), ("NULL".into(), false));
    }
}
