//! Fixture databases for the SQLite driver tests.

use rusqlite::Connection;

/// `users` (with a BLOB and a default), `orders` (foreign key), a unique index and a view.
pub fn fixture() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, score REAL, avatar BLOB, note TEXT DEFAULT 'x');
         CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, total INTEGER);
         CREATE UNIQUE INDEX idx_users_name ON users(name);
         CREATE VIEW big_orders AS SELECT * FROM orders WHERE total > 100;
         INSERT INTO users (id, name, score, avatar) VALUES (1,'ann',1.5,x'0102'),(2,'bob',NULL,NULL),(3,'cy',3.0,NULL);
         INSERT INTO orders (user_id, total) VALUES (1,50),(1,500),(2,1000);",
    )
    .unwrap();
    conn
}

/// Table `t` with the integers 1..=n in column `n`.
pub fn many_rows(n: usize) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE t (n INTEGER);
         WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c WHERE x < {n})
         INSERT INTO t SELECT x FROM c;"
    ))
    .unwrap();
    conn
}

/// Number of user tables and views; used to prove nothing was dropped.
pub fn object_count(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type IN ('table','view')",
        [],
        |r| r.get(0),
    )
    .unwrap()
}
