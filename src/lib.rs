//! SQLiteMCP Studio. Layers, from the outside in:
//!
//! - `shell`: the desktop process (startup, tray, single instance, window lifecycle)
//! - `ui` (people) and `mcp` (AI clients): the two front doors
//! - `state`: the open databases and their MCP access rules, shared by both doors
//! - `export`: CSV / JSON file writing
//! - `domain`: engine-independent types and the `Database` trait
//! - `drivers`: one module per database engine, the only code that builds SQL
//!
//! See docs/ARCHITECTURE.md.

pub mod domain;
pub mod drivers;
pub mod error;
pub mod export;
pub mod mcp;
pub mod shell;
pub mod state;
pub mod ui;

pub use shell::run;
