//! SQLite engine (rusqlite, bundled). One connection per open file.

mod browse;
mod edit;
mod guard;
mod manage;
mod open;
mod query;
mod schema;
#[cfg(test)]
pub(crate) mod test_support;

use crate::domain::{
    Access, Database, DbInfo, GuardOpts, KeyPart, Maintenance, ObjectKind, ObjectRef, QueryResult,
    Schema, Snippet, TableData, TableInfo, TableQuery,
};
use crate::error::AppResult;
use rusqlite::Connection;
use serde_json::Value;

pub struct SqliteDatabase {
    conn: Connection,
    path: String,
}

impl SqliteDatabase {
    /// Opens an existing database file; never creates one.
    pub fn open(path: &str) -> AppResult<Self> {
        let (conn, path) = open::open_file(path)?;
        Ok(Self { conn, path })
    }

    /// Creates a new, empty database file and opens it. Refuses a path that exists.
    pub fn create(path: &str) -> AppResult<Self> {
        open::create_file(path)?;
        Self::open(path)
    }

    /// Wraps a connection that is already open (tests and in-memory databases).
    pub fn from_connection(conn: Connection, path: impl Into<String>) -> Self {
        Self {
            conn,
            path: path.into(),
        }
    }
}

impl Database for SqliteDatabase {
    fn location(&self) -> &str {
        &self.path
    }

    fn info(&self) -> AppResult<DbInfo> {
        open::file_info(&self.path)
    }

    fn list_objects(&mut self) -> AppResult<Vec<ObjectRef>> {
        schema::list_objects(&self.conn)
    }

    fn describe(&mut self, name: &str) -> AppResult<TableInfo> {
        schema::describe_table(&self.conn, name)
    }

    fn schema(&mut self) -> AppResult<Schema> {
        schema::get_schema(&self.conn)
    }

    fn table_data(&mut self, query: &TableQuery) -> AppResult<TableData> {
        browse::table_data(&self.conn, query)
    }

    fn scan_table(
        &mut self,
        table: &str,
        each_row: &mut dyn FnMut(&[Value]) -> AppResult<()>,
    ) -> AppResult<()> {
        browse::scan_table(&self.conn, table, each_row)
    }

    fn update_cell(
        &mut self,
        table: &str,
        key: &[KeyPart],
        column: &str,
        value: Option<&str>,
    ) -> AppResult<()> {
        edit::update_cell(&self.conn, table, key, column, value)
    }

    fn insert_row(&mut self, table: &str, values: &[(String, Option<String>)]) -> AppResult<()> {
        edit::insert_row(&self.conn, table, values)
    }

    fn delete_row(&mut self, table: &str, key: &[KeyPart]) -> AppResult<()> {
        edit::delete_row(&self.conn, table, key)
    }

    fn rename_table(&mut self, table: &str, new_name: &str) -> AppResult<()> {
        manage::rename_table(&self.conn, table, new_name)
    }

    fn empty_table(&mut self, table: &str) -> AppResult<usize> {
        manage::empty_table(&self.conn, table)
    }

    fn drop_object(&mut self, kind: ObjectKind, name: &str) -> AppResult<()> {
        manage::drop_object(&self.conn, kind, name)
    }

    fn snippet(&mut self, table: &str, kind: Snippet) -> AppResult<String> {
        manage::snippet(&self.conn, table, kind)
    }

    fn maintain(&mut self, op: Maintenance) -> AppResult<String> {
        manage::maintain(&self.conn, op)
    }

    fn run_sql(&mut self, sql: &str) -> AppResult<QueryResult> {
        query::run_sql(&self.conn, sql)
    }

    fn scan_query(
        &mut self,
        sql: &str,
        columns: &[String],
        each_row: &mut dyn FnMut(&[Value]) -> AppResult<()>,
    ) -> AppResult<bool> {
        query::scan_query(&self.conn, sql, columns, each_row)
    }

    fn run_guarded(
        &mut self,
        sql: &str,
        access: Access,
        opts: GuardOpts,
    ) -> AppResult<QueryResult> {
        guard::run_guarded(&mut self.conn, sql, access, opts)
    }
}
