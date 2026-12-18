//! The native window (egui). It exists only while it is open: closing it drops the GPU
//! context, fonts and every widget's state, and the process keeps serving MCP from the tray.
//!
//! - `app`: the root that composes the panels and routes events
//! - `workspace`: open databases, active one, schemas, selection (no drawing)
//! - `backend`: the only way the UI reaches databases and the MCP runtime (background jobs)
//! - panels: `sidebar`, `data_browser`, `sql_editor`, `status_bar`, with `grid`, `inspector`
//! - `prefs`: small UI preferences in `ui-prefs.json`

mod app;
pub mod backend;
mod data_browser;
mod exporter;
pub mod format;
mod grid;
mod icons;
mod inspector;
mod prefs;
mod row_form;
mod sidebar;
mod sql_editor;
mod sql_syntax;
mod status_bar;
#[cfg(test)]
mod tests;
mod theme;
mod widgets;
mod workspace;

use crate::mcp::McpRuntime;
use crate::shell::Shell;
use crate::state::SharedState;
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;

pub const TITLE: &str = "SQLiteMCP Studio";
/// Wayland app id / X11 WM_CLASS; matches the installed `.desktop` file.
const APP_ID: &str = "sqlitemcp-studio";

/// What the window needs from the process. Cloned into each window that opens.
#[derive(Clone)]
pub struct Context {
    pub state: SharedState,
    pub mcp: McpRuntime,
    pub shell: Shell,
    pub runtime: tokio::runtime::Handle,
    pub data_dir: PathBuf,
}

struct Window {
    app: app::App,
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.app.update(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.ui(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::ZINC_950.to_normalized_gamma_f32()
    }
}

fn window_icon() -> Option<Arc<egui::IconData>> {
    let icon = crate::shell::icon::sizes().pop()?;
    Some(Arc::new(egui::IconData {
        rgba: icon.pixels,
        width: icon.size,
        height: icon.size,
    }))
}

/// Opens the window and returns when it is closed.
pub fn run_window(cx: &Context) -> Result<(), String> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_app_id(APP_ID)
        .with_inner_size([1400.0, 880.0])
        .with_min_inner_size([960.0, 600.0])
        .with_drag_and_drop(true);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        run_and_return: true,
        ..Default::default()
    };
    let cx = cx.clone();
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            cx.shell.attach(cc.egui_ctx.clone());
            // File dialogs are attached to this window, so the desktop shows them on top of it.
            let parent = backend::DialogParent::of(cc);
            let backend =
                backend::Backend::new(cx.state, cx.mcp, cx.runtime, cc.egui_ctx.clone(), parent);
            let prefs = prefs::Prefs::load(&cx.data_dir);
            Ok(Box::new(Window {
                app: app::App::new(backend, cx.shell, prefs),
            }))
        }),
    )
    .map_err(|e| e.to_string())
}
