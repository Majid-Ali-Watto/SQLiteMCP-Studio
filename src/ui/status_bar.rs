//! Bottom bar: row count, engine and file on the left; MCP server and per-database access
//! switches, and the config copy menu, on the right.

use super::backend::McpInfo;
use super::format::plural;
use super::icons;
use super::theme::*;
use super::widgets::switch;
use crate::state::OpenDbInfo;
use eframe::egui::{self, Align, Layout, RichText, Stroke, Ui};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpAction {
    SetServerEnabled(bool),
    ToggleShared,
    ToggleReadWrite,
    CopyConfig,
    CopyClaudeDesktopConfig,
    CopyUrl,
    RegenerateToken,
}

/// The server state as shown: label and dot color.
pub fn server_label(info: &McpInfo) -> (&'static str, egui::Color32) {
    if info.error.is_some() {
        ("MCP: ERROR", RED_500)
    } else if info.enabled && info.running {
        ("MCP: ON", EMERALD_400)
    } else if info.enabled {
        ("MCP: STARTING", AMBER_400)
    } else {
        ("MCP: OFF", ZINC_500)
    }
}

#[derive(Default)]
pub struct StatusBar {
    copied_until: Option<Instant>,
}

impl StatusBar {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        db: Option<&OpenDbInfo>,
        row_count: Option<usize>,
        mcp: &McpInfo,
    ) -> Option<McpAction> {
        let mut action = None;
        ui.horizontal_centered(|ui| {
            let rows = row_count.map_or("—".to_string(), |n| plural(n, "row"));
            ui.label(RichText::new(rows).font(mono(SMALL)).color(ZINC_400));
            ui.add_space(8.0);
            let engine = db.map_or("SQLite".to_string(), |d| {
                format!("{} {}", d.info.engine, d.info.engine_version)
            });
            ui.label(RichText::new(engine).font(mono(SMALL)).color(ZINC_400));
            if let Some(d) = db {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(&d.info.file_name)
                        .font(mono(SMALL))
                        .color(ZINC_500),
                );
            }

            // Right side, laid out right to left: config menu, switches, server status.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let menu = ui.add(
                    egui::Button::new(RichText::new(icons::MENU_UP).size(SMALL).color(ZINC_300))
                        .fill(egui::Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, ZINC_700))
                        .corner_radius(egui::CornerRadius {
                            nw: 0,
                            sw: 0,
                            ne: 4,
                            se: 4,
                        }),
                );
                let menu = menu.on_hover_text("More MCP options");
                egui::Popup::menu(&menu).show(|ui| {
                    ui.set_min_width(256.0);
                    if ui
                        .button("Copy config for Claude Desktop (mcp-remote)")
                        .clicked()
                    {
                        action = Some(McpAction::CopyClaudeDesktopConfig);
                    }
                    if ui.button("Copy server URL").clicked() {
                        action = Some(McpAction::CopyUrl);
                    }
                    if ui
                        .button(format!("{} Regenerate token…", icons::KEY))
                        .clicked()
                    {
                        action = Some(McpAction::RegenerateToken);
                    }
                });
                let copied = self.copied_until.is_some_and(|t| t > Instant::now());
                let (glyph, color) = if copied {
                    (icons::CHECK, EMERALD_400)
                } else {
                    (icons::COPY, ZINC_200)
                };
                let mut text = egui::text::LayoutJob::default();
                text.append(
                    glyph,
                    0.0,
                    egui::TextFormat {
                        color,
                        font_id: small(),
                        ..Default::default()
                    },
                );
                text.append(
                    " Copy MCP Config",
                    0.0,
                    egui::TextFormat {
                        color: ZINC_200,
                        font_id: small(),
                        ..Default::default()
                    },
                );
                let copy = ui.add(
                    egui::Button::new(text)
                        .fill(egui::Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, ZINC_700))
                        .corner_radius(egui::CornerRadius {
                            nw: 4,
                            sw: 4,
                            ne: 0,
                            se: 0,
                        }),
                );
                if copy.clicked() {
                    action = Some(McpAction::CopyConfig);
                    let wait = Duration::from_millis(1500);
                    self.copied_until = Some(Instant::now() + wait);
                    ui.ctx().request_repaint_after(wait);
                }
                ui.add_space(12.0);

                ui.spacing_mut().item_spacing.x = 4.0;
                if let Some(d) = db {
                    let rw = ui
                        .add_enabled_ui(d.mcp_exposed, |ui| {
                            switch(
                                ui,
                                !d.mcp_read_only,
                                if d.mcp_read_only {
                                    "Read-Only"
                                } else {
                                    "Read-Write"
                                },
                                AMBER_500,
                                AMBER_300,
                            )
                        })
                        .inner
                        .on_hover_text(if d.mcp_read_only {
                            "AI clients can only read this database. Click to allow writes."
                        } else {
                            "AI clients can write to this database. Click to return to read-only."
                        });
                    if rw.clicked() {
                        action = Some(McpAction::ToggleReadWrite);
                    }
                    let shared = switch(
                        ui,
                        d.mcp_exposed,
                        if d.mcp_exposed { "Shared" } else { "Hidden" },
                        SKY_500,
                        SKY_300,
                    )
                    .on_hover_text(if d.mcp_exposed {
                        "MCP clients can see this database. Click to hide it."
                    } else {
                        "MCP clients cannot see this database. Click to share it."
                    });
                    if shared.clicked() {
                        action = Some(McpAction::ToggleShared);
                    }
                    ui.add(
                        egui::Label::new(RichText::new(&d.alias).font(mono(SMALL)).color(ZINC_400))
                            .truncate(),
                    )
                    .on_hover_text(format!("MCP access for {}", d.alias));
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(8.0);
                }

                let (label, dot) = server_label(mcp);
                let mut job = egui::text::LayoutJob::default();
                // Room for the status dot, painted below.
                job.append(
                    "    ",
                    0.0,
                    egui::TextFormat {
                        font_id: small(),
                        ..Default::default()
                    },
                );
                job.append(
                    label,
                    0.0,
                    egui::TextFormat {
                        color: ZINC_200,
                        font_id: egui::FontId::proportional(SMALL),
                        ..Default::default()
                    },
                );
                job.append(
                    &format!(" :{}", mcp.port),
                    0.0,
                    egui::TextFormat {
                        color: ZINC_500,
                        font_id: mono(SMALL),
                        ..Default::default()
                    },
                );
                let tip = match &mcp.error {
                    Some(e) => e.clone(),
                    None if mcp.enabled => {
                        "Click to switch the MCP server off for all databases".into()
                    }
                    None => "Click to switch the MCP server on".into(),
                };
                let server = ui
                    .add(egui::Button::new(job).frame(false))
                    .on_hover_text(tip);
                let center = egui::pos2(server.rect.left() + 8.0, server.rect.center().y);
                if dot == EMERALD_400 {
                    ui.painter()
                        .circle_filled(center, 6.0, dot.gamma_multiply(0.25));
                }
                ui.painter().circle_filled(center, 4.0, dot);
                if server.clicked() {
                    action = Some(McpAction::SetServerEnabled(!mcp.enabled));
                }
            });
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(enabled: bool, running: bool, error: Option<&str>) -> McpInfo {
        McpInfo {
            enabled,
            running,
            error: error.map(Into::into),
            port: 3333,
            url: String::new(),
            token: String::new(),
        }
    }

    #[test]
    fn server_labels() {
        assert_eq!(server_label(&info(true, true, None)).0, "MCP: ON");
        assert_eq!(server_label(&info(true, false, None)).0, "MCP: STARTING");
        assert_eq!(server_label(&info(false, true, None)).0, "MCP: OFF");
        assert_eq!(
            server_label(&info(true, false, Some("port in use"))).0,
            "MCP: ERROR"
        );
    }
}
