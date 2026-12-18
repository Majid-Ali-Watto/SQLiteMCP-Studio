//! Engine-independent core: the data shapes the UI and MCP clients see, the [`Database`]
//! trait every engine driver implements, and the limits shared by all engines.
//!
//! Nothing in here knows about SQLite (or any other engine). Commands and the MCP server
//! depend only on this module, so a new engine plugs in under `drivers/` without touching them.

mod database;
pub mod limits;
mod model;
pub mod value;

pub use database::{Access, Database, GuardOpts};
pub use model::*;
