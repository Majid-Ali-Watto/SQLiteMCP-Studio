//! Exporting rows to CSV and JSON files, for any engine.

use crate::domain::Database;
use crate::error::{AppError, AppResult};
use serde::Deserialize;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Csv,
    Json,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Json => "json",
        }
    }
}

/// Streams rows out as CSV (RFC 4180) or as a JSON array of objects with the columns in order.
pub struct RowWriter<W: Write> {
    out: W,
    format: Format,
    columns: Vec<String>,
    rows: usize,
}

impl<W: Write> RowWriter<W> {
    pub fn new(mut out: W, format: Format, columns: &[String]) -> AppResult<Self> {
        match format {
            Format::Csv => {
                let header: Vec<String> = columns.iter().map(|c| csv_field(c)).collect();
                write!(out, "{}\r\n", header.join(","))?;
            }
            Format::Json => out.write_all(b"[")?,
        }
        Ok(Self {
            out,
            format,
            columns: columns.to_vec(),
            rows: 0,
        })
    }

    pub fn write_row(&mut self, row: &[Value]) -> AppResult<()> {
        match self.format {
            Format::Csv => {
                let fields: Vec<String> = row.iter().map(csv_value).collect();
                write!(self.out, "{}\r\n", fields.join(","))?;
            }
            Format::Json => {
                // Built by hand: serde_json's map would reorder (and merge duplicate) columns.
                let pairs: Vec<String> = self
                    .columns
                    .iter()
                    .zip(row)
                    .map(|(c, v)| format!("{}:{}", Value::from(c.as_str()), v))
                    .collect();
                let sep = if self.rows == 0 { "\n  " } else { ",\n  " };
                write!(self.out, "{sep}{{{}}}", pairs.join(","))?;
            }
        }
        self.rows += 1;
        Ok(())
    }

    /// Finishes the document, flushes, and returns the number of rows written.
    pub fn finish(mut self) -> AppResult<usize> {
        if self.format == Format::Json {
            self.out
                .write_all(if self.rows == 0 { b"]\n" } else { b"\n]\n" })?;
        }
        self.out.flush()?;
        Ok(self.rows)
    }
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn csv_value(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => csv_field(s),
        other => csv_field(&other.to_string()),
    }
}

/// The chosen file must carry the format's extension, so this command cannot be used to
/// overwrite arbitrary files such as `~/.bashrc`.
fn check_path(path: &str, format: Format) -> AppResult<PathBuf> {
    let p = Path::new(path);
    let ok = p
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(format.extension()));
    if !ok || p.file_name().is_none() {
        return Err(AppError::Invalid(format!(
            "The export file name must end in .{}",
            format.extension()
        )));
    }
    Ok(p.to_path_buf())
}

/// Writes to a temporary file next to the target and renames it into place, so a failed export
/// never destroys an existing file. `fill` writes the rows.
pub fn write_file<F>(path: &str, format: Format, columns: &[String], fill: F) -> AppResult<usize>
where
    F: FnOnce(&mut RowWriter<BufWriter<File>>) -> AppResult<()>,
{
    let target = check_path(path, format)?;
    let mut tmp_name = target.as_os_str().to_owned();
    tmp_name.push(".part");
    let tmp = PathBuf::from(tmp_name);

    let result = (|| {
        let mut writer = RowWriter::new(BufWriter::new(File::create(&tmp)?), format, columns)?;
        fill(&mut writer)?;
        let rows = writer.finish()?;
        fs::rename(&tmp, &target)?;
        Ok(rows)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Writes every row of a table or view to a CSV or JSON file. Returns the row count.
pub fn export_table(
    db: &mut dyn Database,
    table: &str,
    path: &str,
    format: Format,
) -> AppResult<usize> {
    let info = db.describe(table)?;
    let columns: Vec<String> = info.columns.into_iter().map(|c| c.name).collect();
    write_file(path, format, &columns, |writer| {
        db.scan_table(&info.name, &mut |row| writer.write_row(row))
    })
}

/// What an export wrote. `complete` is false when only the rows on screen could be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exported {
    pub rows: usize,
    pub complete: bool,
}

/// Writes a SQL result that the editor's row cap cut short: every row when the query can run
/// again, else the rows already `held`.
pub fn export_query(
    db: &mut dyn Database,
    sql: &str,
    columns: &[String],
    held: &[Vec<Value>],
    path: &str,
    format: Format,
) -> AppResult<Exported> {
    let mut complete = false;
    let rows = write_file(path, format, columns, |writer| {
        complete = db.scan_query(sql, columns, &mut |row| writer.write_row(row))?;
        if !complete {
            held.iter().try_for_each(|r| writer.write_row(r))?;
        }
        Ok(())
    })?;
    Ok(Exported { rows, complete })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::sqlite::{test_support::fixture, SqliteDatabase};
    use serde_json::json;

    fn render(format: Format, columns: &[&str], rows: &[Vec<Value>]) -> String {
        let columns: Vec<String> = columns.iter().map(|c| c.to_string()).collect();
        let mut out = Vec::new();
        let mut w = RowWriter::new(&mut out, format, &columns).unwrap();
        for r in rows {
            w.write_row(r).unwrap();
        }
        assert_eq!(w.finish().unwrap(), rows.len());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn csv_quotes_special_characters_and_leaves_null_empty() {
        let out = render(
            Format::Csv,
            &["id", "note, with comma"],
            &[
                vec![json!(1), json!("say \"hi\"\nbye")],
                vec![json!(2), Value::Null],
                vec![json!(3.5), json!("plain")],
            ],
        );
        assert_eq!(
            out,
            "id,\"note, with comma\"\r\n1,\"say \"\"hi\"\"\nbye\"\r\n2,\r\n3.5,plain\r\n"
        );
    }

    #[test]
    fn json_keeps_column_order_and_duplicates() {
        let out = render(
            Format::Json,
            &["b", "a", "b"],
            &[vec![json!(1), json!("x"), Value::Null]],
        );
        let expected = "[\n  {\"b\":1,\"a\":\"x\",\"b\":null}\n]\n";
        assert_eq!(out, expected);
        assert!(serde_json::from_str::<Value>(&out).is_ok());
        assert_eq!(render(Format::Json, &["a"], &[]), "[]\n");
    }

    #[test]
    fn only_matching_extensions_are_written_and_failures_leave_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let cols = vec!["a".to_string()];
        let bad = dir.path().join("notes.txt");
        let err = write_file(bad.to_str().unwrap(), Format::Csv, &cols, |_| Ok(()));
        assert!(err.is_err());
        assert!(!bad.exists());

        let good = dir.path().join("out.CSV");
        let n = write_file(good.to_str().unwrap(), Format::Csv, &cols, |w| {
            w.write_row(&[json!(1)])
        })
        .unwrap();
        assert_eq!(n, 1);
        assert_eq!(fs::read_to_string(&good).unwrap(), "a\r\n1\r\n");

        let failed = write_file(good.to_str().unwrap(), Format::Csv, &cols, |_| {
            Err(AppError::Invalid("boom".into()))
        });
        assert!(failed.is_err());
        assert_eq!(
            fs::read_to_string(&good).unwrap(),
            "a\r\n1\r\n",
            "existing file survives a failed export"
        );
        assert!(!dir.path().join("out.CSV.part").exists());
    }

    #[test]
    fn a_cut_off_query_is_exported_whole_unless_it_writes() {
        use crate::domain::limits::UI_MAX_ROWS;
        use crate::drivers::sqlite::test_support::many_rows;
        let mut db = SqliteDatabase::from_connection(many_rows(UI_MAX_ROWS + 10), "/p/many.db");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q.csv");
        let path = path.to_str().unwrap();
        let mut export = |sql: &str| {
            let r = db.run_sql(sql).unwrap();
            assert!(r.truncated, "{sql}");
            export_query(&mut db, sql, &r.columns, &r.rows, path, Format::Csv).unwrap()
        };

        let whole = Exported {
            rows: UI_MAX_ROWS + 10,
            complete: true,
        };
        assert_eq!(export("SELECT n FROM t ORDER BY n DESC;"), whole);
        let text = fs::read_to_string(path).unwrap();
        assert!(text.starts_with("n\r\n5010\r\n") && text.ends_with("\r\n1\r\n"));
        // Only the last result set is shown, so only that one is exported.
        assert_eq!(export("SELECT 1 AS n; SELECT n FROM t; -- end"), whole);

        // Running these again would change data a second time, or fail.
        let cut = Exported {
            rows: UI_MAX_ROWS,
            complete: false,
        };
        assert_eq!(export("UPDATE t SET n = n + 1 RETURNING n"), cut);
        assert_eq!(
            export("CREATE TABLE copy AS SELECT n FROM t; SELECT n FROM copy"),
            cut
        );
        let low = db.run_sql("SELECT MIN(n) FROM t").unwrap();
        assert_eq!(low.rows[0][0], json!(2), "the update ran once");
    }

    #[test]
    fn exports_a_whole_table_as_csv_and_json() {
        let mut db = SqliteDatabase::from_connection(fixture(), "/p/fixture.db");
        let dir = tempfile::tempdir().unwrap();
        let csv = dir.path().join("users.csv");
        let n = export_table(&mut db, "USERS", csv.to_str().unwrap(), Format::Csv).unwrap();
        assert_eq!(n, 3);
        let text = fs::read_to_string(&csv).unwrap();
        assert!(
            text.starts_with("id,name,score,avatar,note\r\n1,ann,1.5,<BLOB: 2 bytes>,x\r\n"),
            "{text}"
        );
        assert!(text.contains("\r\n2,bob,,,x\r\n"), "{text}");

        let json = dir.path().join("view.json");
        export_table(&mut db, "big_orders", json.to_str().unwrap(), Format::Json).unwrap();
        let parsed: Value = serde_json::from_str(&fs::read_to_string(&json).unwrap()).unwrap();
        assert_eq!(parsed.as_array().unwrap().len(), 2);
        assert_eq!(parsed[0]["total"], Value::from(500));

        let nope = dir.path().join("x.csv");
        assert!(export_table(&mut db, "nope", nope.to_str().unwrap(), Format::Csv).is_err());
        assert!(!nope.exists());
    }
}
