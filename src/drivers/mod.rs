//! Database engines. Each submodule implements [`crate::domain::Database`] for one engine and
//! is the only place that builds SQL for it.
//!
//! Adding an engine: create `drivers/<engine>/`, implement the trait (see its contract), and
//! route to it from [`open`] and [`create`].

pub mod sqlite;

use crate::domain::Database;
use crate::error::AppResult;

/// Opens the database at `location` with the engine that handles it.
pub fn open(location: &str) -> AppResult<Box<dyn Database>> {
    Ok(Box::new(sqlite::SqliteDatabase::open(location)?))
}

/// Creates a new, empty database at `location` and opens it. Refuses one that exists.
pub fn create(location: &str) -> AppResult<Box<dyn Database>> {
    Ok(Box::new(sqlite::SqliteDatabase::create(location)?))
}
