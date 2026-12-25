//! Export to CSV / JSON: ask for a path, write the file in the background, report a toast.

use super::backend::{Backend, Job};
use super::format::{plural, thousands};
use super::icons;
use super::theme::*;
use super::widgets::{outline_button, Toasts};
use crate::export::{Exported, Format};
use eframe::egui::{RichText, Ui};
use serde_json::Value;

/// What to export once a path is chosen.
pub enum Source {
    Table {
        db: u32,
        table: String,
    },
    Rows {
        columns: Vec<String>,
        rows: Vec<Vec<Value>>,
    },
    /// A SQL result with more rows than the UI holds.
    Query {
        db: u32,
        sql: String,
        columns: Vec<String>,
        held: Vec<Vec<Value>>,
    },
}

enum Step {
    Picking {
        job: Job<Option<String>>,
        source: Source,
        format: Format,
    },
    Writing {
        job: Job<Exported>,
        path: String,
    },
}

#[derive(Default)]
pub struct Exporter {
    step: Option<Step>,
}

impl Exporter {
    pub fn busy(&self) -> bool {
        self.step.is_some()
    }

    pub fn start(&mut self, backend: &Backend, base_name: &str, source: Source, format: Format) {
        if self.busy() {
            return;
        }
        self.step = Some(Step::Picking {
            job: backend.pick_export_path(base_name, format),
            source,
            format,
        });
    }

    pub fn poll(&mut self, backend: &Backend, toasts: &mut Toasts) {
        let Some(step) = self.step.take() else { return };
        self.step = match step {
            Step::Picking {
                job,
                source,
                format,
            } => match job.poll() {
                None => Some(Step::Picking {
                    job,
                    source,
                    format,
                }),
                Some(Ok(Some(path))) => {
                    let job = match source {
                        Source::Table { db, table } => {
                            backend.export_table(db, table, path.clone(), format)
                        }
                        Source::Rows { columns, rows } => {
                            backend.export_rows(columns, rows, path.clone(), format)
                        }
                        Source::Query {
                            db,
                            sql,
                            columns,
                            held,
                        } => backend.export_query(db, sql, columns, held, path.clone(), format),
                    };
                    Some(Step::Writing { job, path })
                }
                Some(Ok(None)) => None,
                Some(Err(e)) => {
                    toasts.error(e.to_string());
                    None
                }
            },
            Step::Writing { job, path } => match job.poll() {
                None => Some(Step::Writing { job, path }),
                Some(Ok(done)) => {
                    report(toasts, done, &path);
                    None
                }
                Some(Err(e)) => {
                    toasts.error(e.to_string());
                    None
                }
            },
        };
    }
}

fn report(toasts: &mut Toasts, done: Exported, path: &str) {
    if done.complete {
        toasts.success(format!("Exported {} to {path}", plural(done.rows, "row")));
    } else {
        toasts.error(format!(
            "Exported only the first {} rows to {path}: this SQL also changes data, so it can't \
             run again for the rest.",
            thousands(done.rows as i128)
        ));
    }
}

/// The "⬇ CSV JSON" buttons, in reading order in either layout direction. Returns the
/// format clicked.
pub fn export_buttons(ui: &mut Ui, enabled: bool) -> Option<Format> {
    let mut picked = None;
    let rtl = ui.layout().prefer_right_to_left();
    let icon = |ui: &mut Ui| {
        ui.label(RichText::new(icons::DOWNLOAD).size(SMALL).color(ZINC_400));
    };
    if !rtl {
        icon(ui);
    }
    let mut formats = [("CSV", Format::Csv), ("JSON", Format::Json)];
    if rtl {
        formats.reverse();
    }
    ui.add_enabled_ui(enabled, |ui| {
        for (label, format) in formats {
            if outline_button(ui, label)
                .on_hover_text(format!("Export as {label}"))
                .clicked()
            {
                picked = Some(format);
            }
        }
    });
    if rtl {
        icon(ui);
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_export_says_so() {
        let mut toasts = Toasts::default();
        for (rows, complete) in [(5010, true), (5000, false)] {
            report(&mut toasts, Exported { rows, complete }, "/x.csv");
        }
        let texts = toasts.texts();
        assert_eq!(texts[0], "Exported 5,010 rows to /x.csv");
        assert!(texts[1].starts_with("Exported only the first 5,000 rows to /x.csv"));
    }
}
