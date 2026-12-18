//! What happens once at launch, before any window: configuration from the environment and
//! command line, and reopening databases.

use crate::drivers;
use crate::state::{lock, SharedState};

const DEFAULT_PORT: u16 = 3333;

/// Argument the login entry passes so the app starts without a window.
pub const HIDDEN_ARG: &str = "--hidden";

/// MCP port: `SQLITEMCP_PORT` if it is a valid non-zero port, else 3333.
pub fn configured_port() -> u16 {
    std::env::var("SQLITEMCP_PORT")
        .ok()
        .and_then(|v| v.trim().parse::<u16>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(DEFAULT_PORT)
}

pub fn started_hidden() -> bool {
    std::env::args().any(|a| a == HIDDEN_ARG)
}

/// Reopens the databases that were open when the app last closed. Databases that can no
/// longer be opened are dropped from the remembered list.
pub fn restore_open_databases(shared: &SharedState) {
    let saved = lock(shared).saved_open_locations();
    for location in saved {
        match drivers::open(&location) {
            Ok(db) => {
                lock(shared).add_db(db);
            }
            Err(e) => {
                eprintln!("Could not reopen '{location}': {e}");
                lock(shared).forget_open(&location);
            }
        }
    }
}

/// `sqlitemcp-studio a.db b.db` opens those databases at startup.
pub fn open_databases_from_args(shared: &SharedState) {
    for arg in std::env::args().skip(1).filter(|a| !a.starts_with('-')) {
        match drivers::open(&arg) {
            Ok(db) => {
                lock(shared).add_db(db);
            }
            Err(e) => eprintln!("Could not open '{arg}': {e}"),
        }
    }
}
