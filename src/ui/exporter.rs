//! Export to CSV / JSON: ask for a path, write the file in the background, report a toast.

use super::backend::{Backend, Job};
use super::format::plural;
use super::icons;
use super::theme::*;
use super::widgets::{outline_button, Toasts};
use crate::export::Format;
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
}

enum Step {
    Picking {
        job: Job<Option<String>>,
        source: Source,
        format: Format,
    },
    Writing {
        job: Job<usize>,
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
                Some(Ok(n)) => {
                    toasts.success(format!("Exported {} to {path}", plural(n, "row")));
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
