//! JSON helpers: escaping, the field readers a request body needs, and the reply envelopes.
//!
//! Request decoding uses `serde_json`: the requests cross the JS bridge as real JSON, so
//! strings, escapes and UTF-16 surrogate pairs are the parser's job, not a hand-written
//! scanner's.

use serde_json::Value;

/// Minimal JSON string escaping (the interpreter output is the payload).
pub(crate) fn json_escape(text: &str) -> String {
    // `to_string` of a `&str` never fails and always yields a quoted JSON string.
    let quoted = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string());
    quoted[1..quoted.len() - 1].to_string()
}

/// A quoted, escaped JSON string literal.
pub(crate) fn json_str(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string())
}

pub(crate) fn json_number(value: f64) -> String {
    if !value.is_finite() {
        return "null".to_string();
    }
    let abs = value.abs();
    if abs != 0.0 && !(1e-6..1e15).contains(&abs) {
        format!("{value:e}")
    } else {
        format!("{value}")
    }
}

/// A JSON array of already-encoded values.
pub(crate) fn json_array(values: impl IntoIterator<Item = String>) -> String {
    let values: Vec<String> = values.into_iter().collect();
    let cap: usize = values.iter().map(String::len).sum::<usize>() + values.len() + 2;
    let mut out = String::with_capacity(cap);
    out.push('[');
    for (i, v) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(v);
    }
    out.push(']');
    out
}

/// A JSON object from its fields, in the order given. `None` leaves a field out, which is
/// how an optional one stays optional without the caller tracking commas.
pub(crate) fn json_object(fields: &[(&str, Option<String>)]) -> String {
    let cap: usize = fields
        .iter()
        .filter_map(|(k, v)| v.as_ref().map(|s| k.len() + s.len() + 4))
        .sum::<usize>()
        + 2;
    let mut out = String::with_capacity(cap);
    out.push('{');
    let mut first = true;
    for (key, value) in fields {
        let Some(value) = value else {
            continue;
        };
        if !first {
            out.push(',');
        }
        first = false;
        out.push('"');
        out.push_str(key);
        out.push_str("\":");
        out.push_str(value);
    }
    out.push('}');
    out
}

/// A `[x, y]` range as JSON.
pub(crate) fn json_range(range: (f64, f64)) -> String {
    json_array([json_number(range.0), json_number(range.1)])
}

/// Parses one request body. Requests are plain JSON objects. An unreadable body behaves
/// like an empty object so every field reader falls back to its default.
pub(crate) fn parse_request(json: &str) -> Value {
    let mut value: Value = serde_json::from_str(json).unwrap_or(Value::Null);
    if !value.is_object() {
        value = Value::Object(Default::default());
    }
    value
}

/// The value of `key` in a decoded request. Requests carry their fields either at the top
/// level or under `content`. A field inside `content` also wins over an unrelated occurrence
/// deeper in a value, so search the top level and then `content` before walking the rest.
fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let object = value.as_object()?;
    if let Some(found) = object.get(key) {
        return Some(found);
    }
    if let Some(content) = object.get("content") {
        if let Some(found) = content.as_object().and_then(|map| map.get(key)) {
            return Some(found);
        }
    }
    for child in object.values() {
        if let Some(found) = field(child, key) {
            return Some(found);
        }
    }
    None
}

pub(crate) fn field_text(value: &Value, key: &str) -> Option<String> {
    field(value, key)?.as_str().map(str::to_string)
}

pub(crate) fn field_number(value: &Value, key: &str) -> Option<f64> {
    field(value, key)?.as_f64()
}

pub(crate) fn field_bool_opt(value: &Value, key: &str) -> Option<bool> {
    let found = field(value, key)?;
    Some(found.as_bool().unwrap_or(false))
}

pub(crate) fn field_numbers(value: &Value, key: &str) -> Option<Vec<f64>> {
    let items = field(value, key)?.as_array()?;
    items.iter().map(Value::as_f64).collect()
}

pub(crate) fn field_string_array(value: &Value, key: &str) -> Vec<String> {
    let Some(items) = field(value, key).and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// The message shape used by the plot-interaction channel: one request object in,
/// one reply object out. `msg_type` says what to do, `content` carries the fields,
/// and a reply reports `status` with an `ename`/`evalue` pair on failure, the way a
/// Jupyter message does.
pub(crate) fn json_field_text(json: &str, key: &str) -> Option<String> {
    field_text(&parse_request(json), key)
}

pub(crate) fn json_field_number(json: &str, key: &str) -> Option<f64> {
    field_number(&parse_request(json), key)
}

pub(crate) fn field_handle(request: &Value) -> Option<u64> {
    field_number(request, "handle")
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(|value| value as u64)
}

/// A two-element finite numeric pair under `key`, e.g. `pd: [lo, hi]`.
pub(crate) fn field_pair(request: &Value, key: &str) -> Option<[f64; 2]> {
    let items = field_numbers(request, key)?;
    if items.len() != 2 || !items[0].is_finite() || !items[1].is_finite() {
        return None;
    }
    Some([items[0], items[1]])
}

/// The range a decoded request asks for, as `((x0, x1), (y0, y1))`.
pub(crate) fn field_view(request: &Value) -> Option<((f64, f64), (f64, f64))> {
    let x = field_numbers(request, "x")?;
    let y = field_numbers(request, "y")?;
    if x.len() != 2 || y.len() != 2 {
        return None;
    }
    if x.iter().chain(y.iter()).any(|value| !value.is_finite()) {
        return None;
    }
    if x[0] >= x[1] || y[0] >= y[1] {
        return None;
    }
    Some(((x[0], x[1]), (y[0], y[1])))
}

pub(crate) fn reply_ok(msg_type: &str, content: &str) -> String {
    format!(
        "{{\"msg_type\":\"{}_reply\",\"status\":\"ok\",\"content\":{}}}",
        msg_type, content
    )
}

pub(crate) fn reply_error(msg_type: &str, ename: &str, evalue: &str) -> String {
    format!(
        "{{\"msg_type\":\"{}_reply\",\"status\":\"error\",\"ename\":\"{}\",\"evalue\":\"{}\"}}",
        msg_type,
        json_escape(ename),
        json_escape(evalue)
    )
}

/// A JSON array of strings under `key`. The notebook queries send arrays of entry
/// texts, which is the only array shape they need.
pub(crate) fn json_string_array(json: &str, key: &str) -> Vec<String> {
    field_string_array(&parse_request(json), key)
}

#[cfg(test)]
mod tests {
    use super::{field_text, json_field_number, json_field_text, json_string_array, parse_request};

    #[test]
    fn a_code_string_that_names_a_field_does_not_win_over_the_real_field() {
        let json = r#"{"content":{"code":"\"cursor_pos\":","cursor_pos":3,"limit":24,"notebook_codes":["Sin[x]",""]}}"#;
        assert_eq!(
            json_field_text(json, "code").as_deref(),
            Some("\"cursor_pos\":")
        );
        assert_eq!(json_field_number(json, "cursor_pos"), Some(3.0));
        assert_eq!(json_field_number(json, "limit"), Some(24.0));
        assert_eq!(
            json_string_array(json, "notebook_codes"),
            vec!["Sin[x]", ""]
        );
    }

    #[test]
    fn a_field_named_in_a_string_is_skipped_even_with_escaped_quotes() {
        let json = r#"{"content":{"code":"\"notebook_codes\": [1]","notebook_codes":["Plot"]}}"#;
        assert_eq!(json_string_array(json, "notebook_codes"), vec!["Plot"]);
    }

    #[test]
    fn unicode_escapes_in_an_array_are_decoded() {
        let json = r#"{"codes":["a\u0000b","c\u00e9"]}"#;
        assert_eq!(json_string_array(json, "codes"), vec!["a\0b", "c\u{e9}"]);
    }

    #[test]
    fn utf16_surrogate_pairs_are_decoded() {
        // JavaScript JSON.stringify writes astral characters as surrogate pairs.
        let json = r#"{"content":{"code":"\"\ud83d\ude00\"","cursor_pos":2}}"#;
        let request = parse_request(json);
        assert_eq!(
            field_text(&request, "code").as_deref(),
            Some("\"\u{1f600}\"")
        );
    }

    #[test]
    fn a_body_that_is_not_json_reads_as_empty() {
        assert_eq!(json_field_text("not json", "code"), None);
        assert_eq!(json_field_number("not json", "cursor_pos"), None);
    }
}
