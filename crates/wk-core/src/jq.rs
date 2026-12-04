//! The jq semantics the ports share: truthiness, `//` and `tostring`.

use serde_json::Value;

/// jq truthiness: everything except null and false.
fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Null | Value::Bool(false))
}

/// jq `a // b` for two lookups: `a` when it is there and truthy, else `b` as it is.
pub(crate) fn alt<'a>(a: Option<&'a Value>, b: Option<&'a Value>) -> Option<&'a Value> {
    a.filter(|v| truthy(v)).or(b)
}

/// `alt` as a value: null when the result is missing.
pub(crate) fn alt_value(a: Option<&Value>, b: Option<&Value>) -> Value {
    alt(a, b).cloned().unwrap_or(Value::Null)
}

/// jq `tostring` of a value that `//` keeps: `None` when missing, null or false.
pub(crate) fn text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::Null | Value::Bool(false) => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn like_jq() {
        let (s, f, n, e) = (json!("x"), json!(false), Value::Null, json!(""));
        assert_eq!(alt(Some(&s), Some(&f)), Some(&s));
        assert_eq!(alt(Some(&f), Some(&s)), Some(&s));
        assert_eq!(alt(Some(&n), None), None);
        assert_eq!(alt(None, Some(&f)), Some(&f));
        // An empty string is truthy in jq.
        assert_eq!(alt(Some(&e), Some(&s)), Some(&e));
        assert_eq!(alt_value(None, None), Value::Null);
        assert_eq!(alt_value(Some(&n), Some(&f)), f);
        assert_eq!(text(Some(&s)).as_deref(), Some("x"));
        assert_eq!(text(Some(&json!(12))).as_deref(), Some("12"));
        assert_eq!(text(Some(&json!(true))).as_deref(), Some("true"));
        assert_eq!(text(Some(&f)), None);
        assert_eq!(text(Some(&n)), None);
        assert_eq!(text(None), None);
    }
}
