//! Tray icon (freedesktop StatusNotifierItem over D-Bus): Show / Start at login / Quit.
//! Left click shows the window. Without a tray host (no D-Bus session, GNOME without the
//! AppIndicator extension) the app still runs; launching it again shows the window.

use super::{autostart, icon, Shell};
use ksni::menu::{CheckmarkItem, StandardItem};
use ksni::{MenuItem, ToolTip, TrayMethods};

struct Tray {
    shell: Shell,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "sqlitemcp-studio".into()
    }

    fn title(&self) -> String {
        "SQLiteMCP Studio".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        icon::sizes()
            .into_iter()
            .map(|i| ksni::Icon {
                width: i.size as i32,
                height: i.size as i32,
                // RGBA -> ARGB, network byte order.
                data: i
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|&[r, g, b, a]| [a, r, g, b])
                    .collect(),
            })
            .collect()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: "SQLiteMCP Studio".into(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.shell.show();
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Show SQLiteMCP Studio".into(),
                activate: Box::new(|t: &mut Self| t.shell.show()),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Start at login".into(),
                checked: autostart::is_enabled(),
                activate: Box::new(|_: &mut Self| {
                    if let Err(e) = autostart::set_enabled(!autostart::is_enabled()) {
                        eprintln!("Could not change start at login: {e}");
                    }
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit (stops the MCP server)".into(),
                activate: Box::new(|t: &mut Self| t.shell.quit()),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Registers the tray icon. Failure (no tray host) is reported, never fatal.
pub fn spawn(runtime: &tokio::runtime::Handle, shell: Shell) {
    runtime.spawn(async move {
        match (Tray { shell }).spawn().await {
            // Keep the handle alive for the life of the process.
            Ok(_handle) => std::future::pending::<()>().await,
            Err(e) => eprintln!("Tray icon unavailable: {e}"),
        }
    });
}
