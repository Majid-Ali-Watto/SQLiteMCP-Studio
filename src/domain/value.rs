//! How database values become JSON, the same for every engine:
//! integers beyond 2^53 become strings (JavaScript would lose precision), non-finite reals
//! become `null`, and binary data becomes a `<BLOB: N bytes>` placeholder.

use serde_json::Value;

/// Integers above this are sent as strings so JavaScript does not lose precision.
const MAX_SAFE_INT: u64 = 9_007_199_254_740_991;

pub fn integer(i: i64) -> Value {
    if i.unsigned_abs() > MAX_SAFE_INT {
        Value::String(i.to_string())
    } else {
        Value::from(i)
    }
}

pub fn real(f: f64) -> Value {
    serde_json::Number::from_f64(f)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

pub fn text(bytes: &[u8]) -> Value {
    Value::String(String::from_utf8_lossy(bytes).into_owned())
}

pub fn blob(len: usize) -> Value {
    Value::String(format!("<BLOB: {len} bytes>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_integers_become_strings_and_non_finite_reals_become_null() {
        assert_eq!(integer(i64::MAX), Value::from(i64::MAX.to_string()));
        assert_eq!(integer(i64::MIN), Value::from(i64::MIN.to_string()));
        assert_eq!(
            integer(9_007_199_254_740_991),
            Value::from(9_007_199_254_740_991i64)
        );
        assert_eq!(real(1.5), Value::from(1.5));
        assert_eq!(real(f64::NAN), Value::Null);
        assert_eq!(real(f64::INFINITY), Value::Null);
        assert_eq!(blob(2), Value::from("<BLOB: 2 bytes>"));
        assert_eq!(text(b"hi"), Value::from("hi"));
    }
}
