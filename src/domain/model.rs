//! Data shapes shared by every engine. The UI uses them directly; MCP clients get them
//! serialized (reshaped per tool).

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Facts about an open database, for the toolbar and status bar.
#[derive(Debug, Clone, Serialize)]
pub struct DbInfo {
    /// Engine display name, e.g. `"SQLite"`.
    pub engine: &'static str,
    pub engine_version: String,
    pub file_name: String,
    pub file_size: u64,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ColumnInfo {
    pub cid: i64,
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub default_value: Option<String>,
    /// 1-based position in the primary key, 0 when the column is not part of it.
    pub pk: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ForeignKey {
    pub id: i64,
    pub seq: i64,
    pub table: String,
    pub from: String,
    pub to: Option<String>,
    pub on_update: String,
    pub on_delete: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TableInfo {
    pub name: String,
    /// `"table"` or `"view"`.
    pub kind: String,
    pub sql: Option<String>,
    pub columns: Vec<ColumnInfo>,
    pub foreign_keys: Vec<ForeignKey>,
}

impl TableInfo {
    /// Primary-key columns in key order.
    pub fn primary_key(&self) -> Vec<&ColumnInfo> {
        let mut pk: Vec<&ColumnInfo> = self.columns.iter().filter(|c| c.pk > 0).collect();
        pk.sort_by_key(|c| c.pk);
        pk
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexInfo {
    pub name: String,
    pub table: String,
    pub unique: bool,
    pub sql: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Schema {
    pub tables: Vec<TableInfo>,
    pub views: Vec<TableInfo>,
    pub indexes: Vec<IndexInfo>,
}

/// A table or view by name, as listed to MCP clients.
#[derive(Debug, Clone, Serialize)]
pub struct ObjectRef {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDir {
    Asc,
    Desc,
}

impl SortDir {
    /// `None`, empty, `asc` or `desc` (any case). Anything else is rejected, never passed on.
    pub fn parse(dir: Option<&str>) -> AppResult<Self> {
        match dir.map(str::trim) {
            None | Some("") => Ok(Self::Asc),
            Some(d) if d.eq_ignore_ascii_case("asc") => Ok(Self::Asc),
            Some(d) if d.eq_ignore_ascii_case("desc") => Ok(Self::Desc),
            Some(other) => Err(AppError::Invalid(format!(
                "Invalid sort direction: '{other}'"
            ))),
        }
    }
}

/// One page of the data browser: which rows of `table` to show, in which order.
#[derive(Debug, Clone)]
pub struct TableQuery {
    pub table: String,
    pub limit: usize,
    pub offset: usize,
    /// Sort column and direction; `None` keeps the engine's natural order.
    pub order_by: Option<(String, SortDir)>,
    /// Only rows where any column contains this text (case-insensitive).
    pub search: Option<String>,
}

impl TableQuery {
    /// The first `limit` rows, unsorted and unfiltered.
    pub fn page(table: &str, limit: usize, offset: usize) -> Self {
        Self {
            table: table.to_string(),
            limit,
            offset,
            order_by: None,
            search: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TableData {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub total_rows: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub rows_affected: usize,
    pub execution_time_ms: f64,
    pub truncated: bool,
    /// True when the statement produced a result set (SELECT, PRAGMA, EXPLAIN, RETURNING).
    pub returns_rows: bool,
}

impl QueryResult {
    pub fn empty() -> Self {
        Self {
            columns: Vec::new(),
            rows: Vec::new(),
            rows_affected: 0,
            execution_time_ms: 0.0,
            truncated: false,
            returns_rows: false,
        }
    }
}

/// Kinds of schema objects the user can manage from the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    Table,
    View,
    Index,
}

impl ObjectKind {
    /// Lower-case word for messages ("table", "view", "index").
    pub fn label(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::View => "view",
            Self::Index => "index",
        }
    }
}

impl TableInfo {
    pub fn object_kind(&self) -> ObjectKind {
        if self.kind == "view" {
            ObjectKind::View
        } else {
            ObjectKind::Table
        }
    }
}

/// A statement template for one table, written in the engine's own dialect, for the user to
/// finish in the SQL editor. Values are left as `?` placeholders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snippet {
    Select,
    Insert,
    Update,
    Delete,
}

/// Whole-database upkeep the user can start from the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maintenance {
    /// Checks the file for corruption; problems are reported as an error.
    IntegrityCheck,
    /// Refreshes the query planner's statistics.
    Optimize,
    /// Rebuilds the file to reclaim free space.
    Vacuum,
}

/// One primary-key column and the value that identifies the row being edited.
#[derive(Debug, Clone, Deserialize)]
pub struct KeyPart {
    pub column: String,
    pub value: Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_direction_accepts_only_asc_and_desc() {
        assert_eq!(SortDir::parse(None).unwrap(), SortDir::Asc);
        assert_eq!(SortDir::parse(Some("")).unwrap(), SortDir::Asc);
        assert_eq!(SortDir::parse(Some("desc")).unwrap(), SortDir::Desc);
        assert_eq!(SortDir::parse(Some("ASC")).unwrap(), SortDir::Asc);
        assert!(SortDir::parse(Some("ASC; DROP TABLE users")).is_err());
    }
}
