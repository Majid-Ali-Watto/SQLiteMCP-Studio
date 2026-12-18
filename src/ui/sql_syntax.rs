//! SQL highlighting and completion for the editor. Pure text functions, no drawing.

use super::theme::*;
use crate::domain::Schema;
use eframe::egui::{text::LayoutJob, Color32, TextFormat};

/// SQLite keywords and common functions offered for completion and highlighted.
pub const KEYWORDS: &[&str] = &[
    "ABORT",
    "ACTION",
    "ADD",
    "AFTER",
    "ALL",
    "ALTER",
    "ALWAYS",
    "ANALYZE",
    "AND",
    "AS",
    "ASC",
    "ATTACH",
    "AUTOINCREMENT",
    "BEFORE",
    "BEGIN",
    "BETWEEN",
    "BY",
    "CASCADE",
    "CASE",
    "CAST",
    "CHECK",
    "COLLATE",
    "COLUMN",
    "COMMIT",
    "CONFLICT",
    "CONSTRAINT",
    "CREATE",
    "CROSS",
    "CURRENT",
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "DATABASE",
    "DEFAULT",
    "DEFERRABLE",
    "DEFERRED",
    "DELETE",
    "DESC",
    "DETACH",
    "DISTINCT",
    "DO",
    "DROP",
    "EACH",
    "ELSE",
    "END",
    "ESCAPE",
    "EXCEPT",
    "EXCLUSIVE",
    "EXISTS",
    "EXPLAIN",
    "FAIL",
    "FILTER",
    "FIRST",
    "FOLLOWING",
    "FOR",
    "FOREIGN",
    "FROM",
    "FULL",
    "GENERATED",
    "GLOB",
    "GROUP",
    "GROUPS",
    "HAVING",
    "IF",
    "IGNORE",
    "IMMEDIATE",
    "IN",
    "INDEX",
    "INDEXED",
    "INITIALLY",
    "INNER",
    "INSERT",
    "INSTEAD",
    "INTERSECT",
    "INTO",
    "IS",
    "ISNULL",
    "JOIN",
    "KEY",
    "LAST",
    "LEFT",
    "LIKE",
    "LIMIT",
    "MATCH",
    "MATERIALIZED",
    "NATURAL",
    "NO",
    "NOT",
    "NOTHING",
    "NOTNULL",
    "NULL",
    "NULLS",
    "OF",
    "OFFSET",
    "ON",
    "OR",
    "ORDER",
    "OTHERS",
    "OUTER",
    "OVER",
    "PARTITION",
    "PLAN",
    "PRAGMA",
    "PRECEDING",
    "PRIMARY",
    "QUERY",
    "RAISE",
    "RANGE",
    "RECURSIVE",
    "REFERENCES",
    "REGEXP",
    "REINDEX",
    "RELEASE",
    "RENAME",
    "REPLACE",
    "RESTRICT",
    "RETURNING",
    "RIGHT",
    "ROLLBACK",
    "ROW",
    "ROWS",
    "SAVEPOINT",
    "SELECT",
    "SET",
    "TABLE",
    "TEMP",
    "TEMPORARY",
    "THEN",
    "TIES",
    "TO",
    "TRANSACTION",
    "TRIGGER",
    "UNBOUNDED",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USING",
    "VACUUM",
    "VALUES",
    "VIEW",
    "VIRTUAL",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
    "WITHOUT",
    // types
    "INTEGER",
    "TEXT",
    "REAL",
    "BLOB",
    "NUMERIC",
    "BOOLEAN",
    "VARCHAR",
    "DATETIME",
    // functions
    "ABS",
    "AVG",
    "COALESCE",
    "COUNT",
    "DATE",
    "GROUP_CONCAT",
    "IFNULL",
    "INSTR",
    "JSON",
    "JSON_EXTRACT",
    "LENGTH",
    "LOWER",
    "LTRIM",
    "MAX",
    "MIN",
    "NULLIF",
    "PRINTF",
    "RANDOM",
    "ROUND",
    "RTRIM",
    "STRFTIME",
    "SUBSTR",
    "SUM",
    "TIME",
    "TOTAL",
    "TRIM",
    "TYPEOF",
    "UPPER",
];

fn is_keyword(word: &str) -> bool {
    KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(word))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Keyword,
    Ident,
    Str,
    Quoted,
    Number,
    Comment,
    Punct,
    Space,
}

/// Byte index of the first char at or after `from` for which `stop` is true (or the end).
fn scan(src: &str, from: usize, stop: impl Fn(char) -> bool) -> usize {
    src[from..]
        .char_indices()
        .find(|&(_, c)| stop(c))
        .map_or(src.len(), |(i, _)| from + i)
}

/// End of a quoted token starting at `start` (the opening quote). A doubled closing quote is
/// an escaped quote, not the end. Unterminated quotes run to the end of the text.
fn quoted_end(src: &str, start: usize, close: char) -> usize {
    let mut i = start + 1;
    while let Some(c) = src[i..].chars().next() {
        i += c.len_utf8();
        if c == close {
            if close != ']' && src[i..].starts_with(close) {
                i += close.len_utf8();
                continue;
            }
            return i;
        }
    }
    src.len()
}

/// Splits SQL into (byte range, kind) tokens. Never fails: unterminated strings and comments
/// run to the end, which is what you want while typing.
pub fn tokenize(src: &str) -> Vec<(std::ops::Range<usize>, Token)> {
    let mut out = Vec::new();
    let mut start = 0;
    while let Some(c) = src[start..].chars().next() {
        let rest = &src[start..];
        let (end, kind) = if rest.starts_with("--") {
            (scan(src, start, |c| c == '\n'), Token::Comment)
        } else if let Some(body) = rest.strip_prefix("/*") {
            let end = body.find("*/").map_or(src.len(), |i| start + 2 + i + 2);
            (end, Token::Comment)
        } else {
            match c {
                '\'' => (quoted_end(src, start, '\''), Token::Str),
                '"' | '`' => (quoted_end(src, start, c), Token::Quoted),
                '[' => (quoted_end(src, start, ']'), Token::Quoted),
                c if c.is_ascii_digit() => (
                    scan(src, start, |c| !(c.is_ascii_alphanumeric() || c == '.')),
                    Token::Number,
                ),
                c if is_word(c) => {
                    let end = scan(src, start, |c| !is_word(c));
                    let kind = if is_keyword(&src[start..end]) {
                        Token::Keyword
                    } else {
                        Token::Ident
                    };
                    (end, kind)
                }
                c if c.is_whitespace() => (scan(src, start, |c| !c.is_whitespace()), Token::Space),
                c => (start + c.len_utf8(), Token::Punct),
            }
        };
        out.push((start..end, kind));
        start = end;
    }
    out
}

fn color(kind: Token) -> Color32 {
    match kind {
        Token::Keyword => VIOLET_400,
        Token::Str => EMERALD_300,
        Token::Quoted => AMBER_200,
        Token::Number => AMBER_400,
        Token::Comment => ZINC_500,
        Token::Punct => ZINC_400,
        Token::Ident | Token::Space => ZINC_200,
    }
}

/// The editor's text as a colored layout job.
pub fn highlight(src: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    let font = mono(13.0);
    for (range, kind) in tokenize(src) {
        job.append(
            &src[range],
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: color(kind),
                italics: kind == Token::Comment,
                ..Default::default()
            },
        );
    }
    job
}

/// The word being typed before `cursor` (a char index): its start (char index), the word,
/// and the table name if it follows `table.`.
pub fn word_before(text: &str, cursor: usize) -> (usize, String, Option<String>) {
    let chars: Vec<char> = text.chars().take(cursor).collect();
    let mut start = chars.len();
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    let word: String = chars[start..].iter().collect();
    let qualifier = (start > 0 && chars[start - 1] == '.').then(|| {
        let end = start - 1;
        let mut s = end;
        while s > 0 && (is_word(chars[s - 1]) || chars[s - 1] == '"') {
            s -= 1;
        }
        chars[s..end]
            .iter()
            .collect::<String>()
            .trim_matches('"')
            .to_string()
    });
    (start, word, qualifier.filter(|q| !q.is_empty()))
}

/// Completions for `word`: columns after `table.`, else tables, views and keywords.
/// Case-insensitive prefix match; keywords are offered in upper case.
pub fn completions(schema: Option<&Schema>, word: &str, qualifier: Option<&str>) -> Vec<String> {
    let lower = word.to_lowercase();
    let matches = |cand: &str| {
        let c = cand.to_lowercase();
        c.starts_with(&lower) && c != lower
    };
    let mut out: Vec<String> = Vec::new();
    let objects = schema
        .into_iter()
        .flat_map(|s| s.tables.iter().chain(&s.views));
    if let Some(q) = qualifier {
        for t in objects {
            if t.name.eq_ignore_ascii_case(q) {
                out.extend(
                    t.columns
                        .iter()
                        .map(|c| c.name.clone())
                        .filter(|c| matches(c)),
                );
            }
        }
        return out;
    }
    if word.is_empty() {
        return out;
    }
    out.extend(objects.map(|t| t.name.clone()).filter(|n| matches(n)));
    out.extend(
        KEYWORDS
            .iter()
            .filter(|k| matches(k))
            .map(|k| k.to_string()),
    );
    out.dedup();
    out.truncate(50);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ColumnInfo, TableInfo};

    fn kinds(src: &str) -> Vec<(&str, Token)> {
        tokenize(src)
            .into_iter()
            .filter(|(_, k)| *k != Token::Space)
            .map(|(r, k)| (&src[r], k))
            .collect()
    }

    #[test]
    fn tokenizes_sql() {
        assert_eq!(
            kinds("SELECT a, 'it''s' FROM \"t x\" -- c\nWHERE n = 1.5 /* x */"),
            vec![
                ("SELECT", Token::Keyword),
                ("a", Token::Ident),
                (",", Token::Punct),
                ("'it''s'", Token::Str),
                ("FROM", Token::Keyword),
                ("\"t x\"", Token::Quoted),
                ("-- c", Token::Comment),
                ("WHERE", Token::Keyword),
                ("n", Token::Ident),
                ("=", Token::Punct),
                ("1.5", Token::Number),
                ("/* x */", Token::Comment),
            ]
        );
        // Unterminated tokens run to the end; every byte is covered exactly once.
        for src in ["'abc", "/* x", "é 'ü", "[a b]"] {
            let total: usize = tokenize(src).iter().map(|(r, _)| r.len()).sum();
            assert_eq!(total, src.len(), "{src}");
        }
        assert_eq!(highlight("select 1").text, "select 1");
    }

    #[test]
    fn completes_words_tables_and_columns() {
        let schema = Schema {
            tables: vec![TableInfo {
                name: "users".into(),
                kind: "table".into(),
                sql: None,
                columns: ["id", "name", "nickname"]
                    .iter()
                    .enumerate()
                    .map(|(i, n)| ColumnInfo {
                        cid: i as i64,
                        name: n.to_string(),
                        data_type: String::new(),
                        not_null: false,
                        default_value: None,
                        pk: 0,
                    })
                    .collect(),
                foreign_keys: vec![],
            }],
            views: vec![],
            indexes: vec![],
        };
        assert_eq!(word_before("SELECT * FROM us", 16), (14, "us".into(), None));
        assert_eq!(
            word_before("users.na", 8),
            (6, "na".into(), Some("users".into()))
        );
        assert_eq!(completions(Some(&schema), "us", None), ["users", "USING"]);
        assert_eq!(completions(Some(&schema), "na", Some("USERS")), ["name"]);
        assert_eq!(completions(Some(&schema), "", Some("users")).len(), 3);
        assert!(completions(Some(&schema), "", None).is_empty());
        assert!(completions(None, "sel", None).contains(&"SELECT".to_string()));
        assert!(!completions(None, "select", None).contains(&"SELECT".to_string()));
    }
}
