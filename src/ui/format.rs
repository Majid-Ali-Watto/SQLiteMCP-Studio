//! Text formatting for the UI, and small path helpers.

use super::backend::McpInfo;
use serde_json::{json, Value};

pub fn format_bytes(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut v = n as f64 / 1024.0;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if v >= 10.0 {
        format!("{v:.0} {}", UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// `1234567` -> `1,234,567`.
pub fn thousands(n: impl Into<i128>) -> String {
    let n: i128 = n.into();
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if n < 0 {
        out.push('-');
    }
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1 row" / "3 rows".
pub fn plural(n: usize, word: &str) -> String {
    format!(
        "{} {word}{}",
        thousands(n as i128),
        if n == 1 { "" } else { "s" }
    )
}

pub fn cell_text(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Clipboard text of one value: NULL is empty, text is copied as is.
pub fn clip_text(v: &Value) -> String {
    if v.is_null() {
        String::new()
    } else {
        cell_text(v)
    }
}

/// One row as tab-separated text, for pasting into a spreadsheet. Tabs and line breaks inside
/// values become spaces so the row stays one line.
pub fn row_tsv(row: &[Value]) -> String {
    row.iter()
        .map(|v| clip_text(v).replace(['\t', '\n', '\r'], " "))
        .collect::<Vec<_>>()
        .join("\t")
}

/// One row as a pretty JSON object, column name to value.
pub fn row_json(columns: &[String], row: &[Value]) -> String {
    let map: serde_json::Map<String, Value> =
        columns.iter().cloned().zip(row.iter().cloned()).collect();
    serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_default()
}

pub fn is_blob(v: &Value) -> bool {
    matches!(v, Value::String(s) if s.starts_with("<BLOB:"))
}

/// Pretty-prints JSON text; `None` when the text is not a JSON object/array.
pub fn try_pretty_json(v: &Value) -> Option<String> {
    let parsed = match v {
        Value::Object(_) | Value::Array(_) => v.clone(),
        Value::String(s) => {
            let t = s.trim();
            if !(t.starts_with('{') || t.starts_with('[')) {
                return None;
            }
            serde_json::from_str(t).ok()?
        }
        _ => return None,
    };
    serde_json::to_string_pretty(&parsed).ok()
}

/// Collapses whitespace runs to single spaces.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// At most `max` characters, with `…` when cut.
pub fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max).collect();
        s.push('…');
        s
    }
}

/// Folder part of a file path (handles / and \ separators). Empty when there is none.
pub fn dirname(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        None => "",
        Some(0) => &path[..1],
        Some(i) => &path[..i],
    }
}

/// File extensions offered in the open dialog and accepted by drag-and-drop.
pub const DB_EXTENSIONS: [&str; 5] = ["db", "sqlite", "sqlite3", "db3", "s3db"];

pub fn is_db_path(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or("");
    match name.rsplit_once('.') {
        Some((_, ext)) => DB_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()),
        None => false,
    }
}

/// File name for an export: anything but letters, digits, `_`, `.`, `-` becomes `_`.
pub fn export_file_name(base: &str, extension: &str) -> String {
    let mut safe = String::new();
    let mut last_was_sub = false;
    for c in base.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
            safe.push(c);
            last_was_sub = false;
        } else if !last_was_sub {
            safe.push('_');
            last_was_sub = true;
        }
    }
    if safe.is_empty() {
        safe = "export".into();
    }
    format!("{safe}.{extension}")
}

/// Client config for Claude Code / Cursor (URL server with a bearer header).
pub fn mcp_config_json(info: &McpInfo) -> String {
    let cfg = json!({
        "mcpServers": {
            "sqlite-viewer": {
                "url": info.url,
                "headers": { "Authorization": format!("Bearer {}", info.token) }
            }
        }
    });
    serde_json::to_string_pretty(&cfg).unwrap_or_default()
}

/// Claude Desktop cannot use URL servers directly; it bridges through mcp-remote.
pub fn mcp_config_claude_desktop_json(info: &McpInfo) -> String {
    let cfg = json!({
        "mcpServers": {
            "sqlite-viewer": {
                "command": "npx",
                "args": ["mcp-remote", info.url, "--header", format!("Authorization: Bearer {}", info.token)]
            }
        }
    });
    serde_json::to_string_pretty(&cfg).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes() {
        for (n, s) in [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1.0 KB"),
            (1536, "1.5 KB"),
            (10 * 1024, "10 KB"),
            (5 * 1024 * 1024, "5.0 MB"),
            (3 * 1024u64.pow(3), "3.0 GB"),
        ] {
            assert_eq!(format_bytes(n), s, "{n}");
        }
    }

    #[test]
    fn numbers_and_plurals() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(1234567), "1,234,567");
        assert_eq!(thousands(-1000), "-1,000");
        assert_eq!(plural(1, "row"), "1 row");
        assert_eq!(plural(1500, "row"), "1,500 rows");
    }

    #[test]
    fn cell_text_renders_every_json_kind() {
        assert_eq!(cell_text(&Value::Null), "NULL");
        assert_eq!(cell_text(&json!("hi")), "hi");
        assert_eq!(cell_text(&json!(42)), "42");
        assert_eq!(cell_text(&json!(true)), "true");
        assert_eq!(cell_text(&json!({"a": 1})), r#"{"a":1}"#);
    }

    #[test]
    fn pretty_json_only_for_objects_and_arrays() {
        assert_eq!(
            try_pretty_json(&json!(r#"{"a":1}"#)).unwrap(),
            "{\n  \"a\": 1\n}"
        );
        assert_eq!(
            try_pretty_json(&json!(" [1,2] ")).unwrap(),
            "[\n  1,\n  2\n]"
        );
        for v in [
            json!("plain"),
            json!("{broken"),
            json!("123"),
            Value::Null,
            json!(7),
        ] {
            assert!(try_pretty_json(&v).is_none(), "{v}");
        }
    }

    #[test]
    fn paths() {
        assert_eq!(dirname("/home/me/app/data.db"), "/home/me/app");
        assert_eq!(dirname("C:\\Users\\me\\data.db"), "C:\\Users\\me");
        assert_eq!(dirname("/data.db"), "/");
        assert_eq!(dirname("data.db"), "");
        for p in ["/a/b.db", "C:\\x\\y.SQLITE", "z.sqlite3", "q.db3"] {
            assert!(is_db_path(p), "{p}");
        }
        for p in ["/a/b.txt", "noext", "/a/b.db.bak", "", "/a.db/noext"] {
            assert!(!is_db_path(p), "{p}");
        }
        assert_eq!(export_file_name("my table!", "csv"), "my_table_.csv");
        assert_eq!(export_file_name("", "json"), "export.json");
        assert_eq!(truncate("abcdef", 3), "abc…");
        assert_eq!(one_line(" a \n\t b "), "a b");
    }

    #[test]
    fn mcp_config_snippets() {
        let info = McpInfo {
            enabled: true,
            running: true,
            error: None,
            port: 3333,
            url: "http://127.0.0.1:3333/mcp".into(),
            token: "abc123".into(),
        };
        let cfg: Value = serde_json::from_str(&mcp_config_json(&info)).unwrap();
        assert_eq!(
            cfg["mcpServers"]["sqlite-viewer"],
            json!({ "url": "http://127.0.0.1:3333/mcp", "headers": { "Authorization": "Bearer abc123" } })
        );
        let cfg: Value = serde_json::from_str(&mcp_config_claude_desktop_json(&info)).unwrap();
        let s = &cfg["mcpServers"]["sqlite-viewer"];
        assert_eq!(s["command"], "npx");
        assert_eq!(
            s["args"],
            json!([
                "mcp-remote",
                info.url,
                "--header",
                "Authorization: Bearer abc123"
            ])
        );
    }

    #[test]
    fn rows_copy_as_tsv_and_json() {
        let row = vec![
            serde_json::json!(1),
            Value::Null,
            serde_json::json!("a\tb\nc"),
        ];
        assert_eq!(row_tsv(&row), "1\t\ta b c");
        let cols = vec!["id".to_string(), "x".to_string(), "t".to_string()];
        let parsed: Value = serde_json::from_str(&row_json(&cols, &row)).unwrap();
        assert_eq!(parsed["id"], 1);
        assert!(parsed["x"].is_null());
        assert_eq!(clip_text(&Value::Null), "");
        assert_eq!(clip_text(&serde_json::json!("hi")), "hi");
    }
}
