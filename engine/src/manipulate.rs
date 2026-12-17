//! Manipulate: reading a control spec and re-rendering the body with new slider values.

use crate::assist::status::{walk_structure, Delimiter};
use crate::json::json_escape;
use crate::plot::{capture_statement, repair_svg_contour};

/// One control of a `Manipulate[...]`, parsed from the source text.
pub(crate) struct Control {
    name: String,
    kind: &'static str, // "continuous" | "discrete" | "checkbox"
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
    values: Vec<String>,
    initial: String,
}

/// Splits `s` on top-level commas, reusing the shared structural scanner (ignores
/// commas inside `()`, `[]`, `{}`, `<|...|>`, strings, and nested `(* ... *)` comments).
pub(crate) fn split_top_level(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut start = 0;
    walk_structure(s, |kind, index, depth| {
        if kind == Delimiter::Comma && depth == 0 {
            parts.push(s[start..index].trim().to_string());
            start = index + 1;
        }
        false
    });
    let tail = s[start..].trim();
    if !tail.is_empty() {
        parts.push(tail.to_string());
    }
    parts
}

pub(crate) fn strip_braces(s: &str) -> &str {
    let t = s.trim();
    if t.starts_with('{') && t.ends_with('}') && t.len() >= 2 {
        &t[1..t.len() - 1]
    } else {
        t
    }
}

/// Parses `Manipulate[body, {name, ...}, ...]` into (body, controls).
pub(crate) fn parse_manipulate(stmt: &str) -> Option<(String, Vec<Control>)> {
    let trimmed = stmt.trim();
    let open = trimmed.find('[')?;
    if !trimmed[..open].trim().eq_ignore_ascii_case("Manipulate") {
        return None;
    }
    if !trimmed.ends_with(']') {
        return None;
    }
    let inner = &trimmed[open + 1..trimmed.len() - 1];
    let args = split_top_level(inner);
    if args.len() < 2 {
        return None;
    }
    let body = args[0].clone();
    let mut controls = Vec::new();
    for spec in &args[1..] {
        let fields = split_top_level(strip_braces(spec));
        if fields.len() < 2 {
            return None; // unsupported control form: fall back to plain output
        }
        let name = fields[0].trim().to_string();
        let rest: Vec<String> = fields[1..].iter().map(|f| f.trim().to_string()).collect();
        let numeric = |s: &str| s.parse::<f64>().ok();

        // {a, 1, 5} | {a, 1, 5, 0.1} | {a, 1, 5, 0.1, 1} | {a, {1, 2, 3}} | {b, True}
        if rest.len() == 1 {
            let value = &rest[0];
            let bare = strip_braces(value).to_string();
            if bare.eq_ignore_ascii_case("true") || bare.eq_ignore_ascii_case("false") {
                controls.push(Control {
                    name,
                    kind: "checkbox",
                    min: None,
                    max: None,
                    step: None,
                    values: Vec::new(),
                    initial: bare.to_lowercase(),
                });
                continue;
            }
            let values = split_top_level(&bare);
            if values.len() > 1 {
                controls.push(Control {
                    name,
                    kind: "discrete",
                    min: None,
                    max: None,
                    step: None,
                    values: values.clone(),
                    initial: values[0].clone(),
                });
                continue;
            }
            return None;
        }

        let (min, max) = (numeric(&rest[0]), numeric(&rest[1]));
        if let (Some(min), Some(max)) = (min, max) {
            let step = rest.get(2).and_then(|s| numeric(s));
            let initial = rest.get(3).and_then(|s| numeric(s)).unwrap_or(min);
            controls.push(Control {
                name,
                kind: if step.is_some() {
                    "discrete"
                } else {
                    "continuous"
                },
                min: Some(min),
                max: Some(max),
                step,
                values: Vec::new(),
                initial: format!("{initial}"),
            });
        } else {
            return None;
        }
    }
    Some((body, controls))
}

pub(crate) fn manipulate_json(
    body: &str,
    controls: &[Control],
    initial: Option<&Rendered>,
) -> String {
    let mut json = String::from("{\"type\":\"manipulate\",\"body\":\"");
    json.push_str(&json_escape(body));
    json.push_str("\",\"controls\":[");
    for (index, control) in controls.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push_str("{\"kind\":\"");
        json.push_str(control.kind);
        json.push_str("\",\"name\":\"");
        json.push_str(&json_escape(&control.name));
        json.push_str("\",\"initial\":\"");
        json.push_str(&json_escape(&control.initial));
        json.push('"');
        if let Some(min) = control.min {
            json.push_str(&format!(",\"min\":{min}"));
        }
        if let Some(max) = control.max {
            json.push_str(&format!(",\"max\":{max}"));
        }
        if let Some(step) = control.step {
            json.push_str(&format!(",\"step\":{step}"));
        }
        if !control.values.is_empty() {
            json.push_str(",\"values\":[");
            for (i, value) in control.values.iter().enumerate() {
                if i > 0 {
                    json.push(',');
                }
                json.push_str(&format!("\"{}\"", json_escape(value)));
            }
            json.push(']');
        }
        json.push('}');
    }
    json.push_str("],\"initial\":");
    json.push_str(&rendered_json(initial));
    json.push('}');
    json
}

/// One evaluated view as the JSON the client reads: the picture, or the text of a body
/// that is not a graphic. `{}` when the body produced neither (the client keeps what it
/// shows).
pub(crate) fn rendered_json(rendered: Option<&Rendered>) -> String {
    match rendered {
        Some(Rendered::Graphic(svg)) => format!("{{\"svg\":\"{}\"}}", json_escape(svg)),
        Some(Rendered::Text(text)) => format!("{{\"text\":\"{}\"}}", json_escape(text)),
        None => "{}".to_string(),
    }
}

/// Renders a `Manipulate` body with its initial control values.
///
/// Evaluating the body (rather than the whole `Manipulate[...]` statement) is what
/// gives the widget its starting view: the statement itself only echoes its source.
pub(crate) fn manipulate_initial(body: &str, controls: &[Control]) -> Option<Rendered> {
    let bindings: Vec<(String, String)> = controls
        .iter()
        .filter(|control| is_plain_symbol(&control.name))
        .map(|control| (control.name.clone(), control.initial.clone()))
        .collect();
    render_body(body, &bindings)
}

/// What a `Manipulate` body evaluated to. The view holds a picture, so a body that is
/// not a graphic - including a typeset result, whose SVG is laid out for a line of text
/// rather than for this box - reports the text the interpreter printed instead.
pub(crate) enum Rendered {
    Graphic(String),
    Text(String),
}

/// Substitutes bindings before the body is evaluated (`With`, not `/.`: with
/// `ReplaceAll` the body would already have been evaluated, and `Plot` never sees the
/// substituted value).
pub(crate) fn render_body(body: &str, bindings: &[(String, String)]) -> Option<Rendered> {
    let expression = if bindings.is_empty() {
        body.to_string()
    } else {
        let assignments: Vec<String> = bindings
            .iter()
            .map(|(name, value)| format!("{name} = {value}"))
            .collect();
        format!("With[{{{}}}, {}]", assignments.join(", "), body)
    };
    let result = woxi::interpret_with_stdout(&expression).ok()?;
    if let Some(svg) = result.graphics.filter(|svg| !svg.trim().is_empty()) {
        // A contour body gets the same junction cleanup as a top-level contour, so
        // a slider view and its saved picture show clean crossings too.
        let svg = if capture_statement(&expression).contour() {
            repair_svg_contour(&svg)
        } else {
            svg
        };
        return Some(Rendered::Graphic(svg));
    }
    let text = result.result.trim();
    (!text.is_empty()).then(|| Rendered::Text(text.to_string()))
}

pub(crate) fn is_plain_symbol(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '@')
}

/// Tiny parser for the flat `{"name":"InputForm"}` binding objects we produce.
pub(crate) fn parse_bindings(json: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes: Vec<char> = json.chars().collect();
    let mut index = 0;
    while index < bytes.len() {
        // key
        while index < bytes.len() && bytes[index] != '"' {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        index += 1;
        let mut key = String::new();
        while index < bytes.len() && bytes[index] != '"' {
            if bytes[index] == '\\' && index + 1 < bytes.len() {
                index += 1;
            }
            key.push(bytes[index]);
            index += 1;
        }
        index += 1;
        // colon + value
        while index < bytes.len() && bytes[index] != '"' {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        index += 1;
        let mut value = String::new();
        while index < bytes.len() && bytes[index] != '"' {
            if bytes[index] == '\\' && index + 1 < bytes.len() {
                index += 1;
                if bytes[index] == 'n' {
                    value.push('\n');
                    index += 1;
                    continue;
                }
            }
            value.push(bytes[index]);
            index += 1;
        }
        index += 1;
        if !key.is_empty() {
            out.push((key, value));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{parse_manipulate, split_top_level};

    #[test]
    fn split_top_level_keeps_associations_strings_and_nested_comments() {
        assert_eq!(
            split_top_level(r#"<|"a" -> x, "b" -> 1|>, {x, 1, 3}"#),
            vec![r#"<|"a" -> x, "b" -> 1|>"#, "{x, 1, 3}"]
        );
        assert_eq!(
            split_top_level(r#"f[(* a, (* b, c *) *) x], "p, q", {x, 1, 2}"#),
            vec!["f[(* a, (* b, c *) *) x]", r#""p, q""#, "{x, 1, 2}"]
        );
        assert_eq!(
            split_top_level(r#"<|"α" -> x, "β" -> 2|>, {x, 0, 1}"#),
            vec![r#"<|"α" -> x, "β" -> 2|>"#, "{x, 0, 1}"]
        );
    }

    #[test]
    fn parse_manipulate_accepts_association_body_and_values() {
        let (body, controls) =
            parse_manipulate(r#"Manipulate[<|"a" -> x, "b" -> 1|>, {x, 1, 3}]"#).unwrap();
        assert_eq!(body, r#"<|"a" -> x, "b" -> 1|>"#);
        assert_eq!(controls.len(), 1);
        assert_eq!(controls[0].name, "x");

        let (_, discrete) =
            parse_manipulate(r#"Manipulate[x, {x, {<|"k" -> 1, "v" -> 2|>, <|"k" -> 3|>}}]"#)
                .unwrap();
        assert_eq!(
            discrete[0].values,
            vec![r#"<|"k" -> 1, "v" -> 2|>"#, r#"<|"k" -> 3|>"#]
        );
    }
}
