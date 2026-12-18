//! The "Add row" form: one field per column. An empty field uses the column's default; the
//! NULL box stores NULL. SQLite converts the text by the column's type, as an INSERT would.

use super::theme::*;
use super::widgets::primary_button;
use crate::domain::TableInfo;
use eframe::egui::{self, RichText};

struct Field {
    name: String,
    data_type: String,
    hint: String,
    text: String,
    null: bool,
}

pub struct RowForm {
    pub table: String,
    fields: Vec<Field>,
    focus_first: bool,
}

/// What the user did with the form this frame.
#[derive(Debug, PartialEq)]
pub enum RowFormAction {
    Insert(Vec<(String, Option<String>)>),
    Cancel,
}

impl RowForm {
    pub fn new(info: &TableInfo) -> Self {
        let fields = info
            .columns
            .iter()
            .map(|c| {
                let hint = match (&c.default_value, c.pk > 0) {
                    (Some(d), _) => format!("default {d}"),
                    (None, true) if c.data_type.eq_ignore_ascii_case("INTEGER") => {
                        "automatic".to_string()
                    }
                    (None, _) if c.not_null => "required".to_string(),
                    _ => "NULL".to_string(),
                };
                Field {
                    name: c.name.clone(),
                    data_type: c.data_type.clone(),
                    hint,
                    text: String::new(),
                    null: false,
                }
            })
            .collect();
        Self {
            table: info.name.clone(),
            fields,
            focus_first: true,
        }
    }

    /// The values to insert: NULL boxes as `None`, filled fields as text, empty fields left out
    /// (so the column gets its default).
    pub fn values(&self) -> Vec<(String, Option<String>)> {
        self.fields
            .iter()
            .filter_map(|f| {
                if f.null {
                    Some((f.name.clone(), None))
                } else if f.text.is_empty() {
                    None
                } else {
                    Some((f.name.clone(), Some(f.text.clone())))
                }
            })
            .collect()
    }

    #[cfg(test)]
    pub fn set(&mut self, column: &str, text: &str, null: bool) {
        if let Some(f) = self.fields.iter_mut().find(|f| f.name == column) {
            f.text = text.to_string();
            f.null = null;
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, saving: bool) -> Option<RowFormAction> {
        let mut action = None;
        let modal = egui::Modal::new(egui::Id::unique(("row-form", &self.table))).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.label(
                RichText::new(format!("Add row to {}", self.table))
                    .strong()
                    .size(15.0)
                    .color(ZINC_100),
            );
            ui.label(
                RichText::new("Leave a field empty to use the column's default.")
                    .size(SMALL)
                    .color(ZINC_500),
            );
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    egui::Grid::new("row-form-grid")
                        .num_columns(3)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            for (i, f) in self.fields.iter_mut().enumerate() {
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(&f.name).font(mono(MONO)).color(ZINC_200),
                                    );
                                    let ty = if f.data_type.is_empty() {
                                        "ANY"
                                    } else {
                                        &f.data_type
                                    };
                                    ui.label(RichText::new(ty).size(10.0).color(ZINC_500));
                                });
                                let edit = ui.add_enabled(
                                    !f.null,
                                    egui::TextEdit::singleline(&mut f.text)
                                        .hint_text(&f.hint)
                                        .font(mono(MONO))
                                        .desired_width(320.0),
                                );
                                if i == 0 && self.focus_first {
                                    edit.request_focus();
                                    self.focus_first = false;
                                }
                                ui.checkbox(&mut f.null, "NULL");
                                ui.end_row();
                            }
                        });
                });
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let add = ui.add_enabled_ui(!saving, |ui| primary_button(ui, "Add row", SKY_600));
                if add.inner.clicked() {
                    action = Some(RowFormAction::Insert(self.values()));
                }
                if ui.button("Cancel").clicked() {
                    action = Some(RowFormAction::Cancel);
                }
                if saving {
                    ui.add(egui::Spinner::new().size(14.0).color(SKY_400));
                }
            });
        });
        if action.is_none() && modal.should_close() && !saving {
            action = Some(RowFormAction::Cancel);
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ColumnInfo;

    fn col(name: &str, ty: &str, pk: i64, not_null: bool, default: Option<&str>) -> ColumnInfo {
        ColumnInfo {
            cid: 0,
            name: name.into(),
            data_type: ty.into(),
            not_null,
            default_value: default.map(str::to_string),
            pk,
        }
    }

    #[test]
    fn empty_fields_use_defaults_and_null_box_wins() {
        let info = TableInfo {
            name: "t".into(),
            kind: "table".into(),
            sql: None,
            columns: vec![
                col("id", "INTEGER", 1, false, None),
                col("name", "TEXT", 0, true, None),
                col("note", "TEXT", 0, false, Some("'x'")),
            ],
            foreign_keys: vec![],
        };
        let mut form = RowForm::new(&info);
        assert_eq!(form.fields[0].hint, "automatic");
        assert_eq!(form.fields[1].hint, "required");
        assert_eq!(form.fields[2].hint, "default 'x'");
        assert!(form.values().is_empty());
        form.set("name", "ann", false);
        form.set("note", "ignored", true);
        assert_eq!(
            form.values(),
            vec![("name".into(), Some("ann".into())), ("note".into(), None)]
        );
    }
}
