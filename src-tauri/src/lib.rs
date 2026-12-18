pub mod background;
pub mod commands;
pub mod db;
pub mod error;
pub mod export;
pub mod mcp;
pub mod state;

use state::{new_shared_state, McpRuntime};
use std::sync::Arc;
use tauri::{Emitter, Manager};

const DEFAULT_PORT: u16 = 3333;

fn configured_port() -> u16 {
    std::env::var("SQLITEMCP_PORT")
        .ok()
        .and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(DEFAULT_PORT)
}

/// Reopens the databases that were open when the app last closed. Files that are gone are
/// dropped from the remembered list.
fn restore_open_databases(shared: &state::SharedState) {
    let saved = state::lock(shared).saved_open_paths();
    for path in saved {
        match db::open(&path) {
            Ok((conn, info)) => {
                state::lock(shared).add_db(conn, info.path);
            }
            Err(e) => {
                eprintln!("Could not reopen '{path}': {e}");
                state::lock(shared).forget_open(&path);
            }
        }
    }
}

/// `sqlitemcp-studio a.db b.db` opens those databases at startup.
fn open_databases_from_args(shared: &state::SharedState) {
    for arg in std::env::args().skip(1).filter(|a| !a.starts_with('-')) {
        match db::open(&arg) {
            Ok((conn, info)) => {
                state::lock(shared).add_db(conn, info.path);
            }
            Err(e) => eprintln!("Could not open '{arg}': {e}"),
        }
    }
}

pub fn run() {
    let shared = new_shared_state();

    tauri::Builder::default()
        // A second launch (e.g. from the app menu) shows the running app instead of starting
        // another server on the same port.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            background::show_main_window(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![background::HIDDEN_ARG]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(background::on_window_event)
        .manage(shared.clone())
        .setup(move |app| {
            let data_dir = app.path().app_data_dir()?;
            {
                let mut s = state::lock(&shared);
                s.set_settings_store(state::SettingsStore::load(data_dir.join("db-access.json")));
            }
            restore_open_databases(&shared);
            open_databases_from_args(&shared);
            let runtime = McpRuntime::init(&data_dir, configured_port())?;
            app.manage(runtime.clone());

            let handle = app.handle().clone();
            let ctx = mcp::McpCtx {
                state: shared.clone(),
                runtime,
                on_write: Arc::new(move |write| {
                    let _ = handle.emit("db-updated", ());
                    let _ = handle.emit("mcp-write", write);
                }),
            };
            tauri::async_runtime::spawn(mcp::serve(ctx));

            background::setup_tray(app.handle())?;
            if !background::started_hidden() {
                background::show_main_window(app.handle());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::open_database,
            commands::close_database,
            commands::list_databases,
            commands::get_schema,
            commands::get_table_data,
            commands::run_sql_query,
            commands::update_cell,
            commands::export_table,
            commands::export_rows,
            commands::update_mcp_settings,
            commands::set_database_mcp,
            commands::get_mcp_info,
            commands::regenerate_mcp_token,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SQLiteMCP Studio");
}
