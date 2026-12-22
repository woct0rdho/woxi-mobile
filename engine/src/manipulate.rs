//! Manipulate: reading a control spec and re-rendering the body with new slider values.

use serde_json::{json, Map, Value};

use crate::assist::status::{walk_structure, Delimiter};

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

fn rendered_value(rendered: Option<&Rendered>) -> Value {
    match rendered {
        Some(Rendered::Plot3D(scene)) => serde_json::from_str::<Value>(scene)
            .map(|v| json!({ "plot3d": v }))
            .unwrap_or_else(|_| json!({})),
        Some(Rendered::Graphic(svg)) => json!({ "svg": svg }),
        Some(Rendered::Math { text, mathml }) => json!({ "text": text, "mathml": mathml }),
        Some(Rendered::Text(text)) => json!({ "text": text }),
        None => json!({}),
    }
}

pub(crate) fn manipulate_json(
    body: &str,
    controls: &[Control],
    initial: Option<&Rendered>,
) -> String {
    let encoded_controls: Vec<Value> = controls
        .iter()
        .map(|control| {
            let mut obj = Map::new();
            obj.insert("kind".into(), json!(control.kind));
            obj.insert("name".into(), json!(control.name));
            obj.insert("initial".into(), json!(control.initial));
            if let Some(min) = control.min.filter(|v| v.is_finite()) {
                obj.insert("min".into(), json!(min));
            }
            if let Some(max) = control.max.filter(|v| v.is_finite()) {
                obj.insert("max".into(), json!(max));
            }
            if let Some(step) = control.step.filter(|v| v.is_finite()) {
                obj.insert("step".into(), json!(step));
            }
            if !control.values.is_empty() {
                obj.insert("values".into(), json!(control.values));
            }
            Value::Object(obj)
        })
        .collect();
    json!({
        "type": "manipulate",
        "body": body,
        "controls": encoded_controls,
        "initial": rendered_value(initial),
    })
    .to_string()
}

/// One evaluated view as the JSON the client reads: the picture, typeset math (MathML +
/// plain text), or plain text. `{}` when the body produced none (the client keeps what it
/// shows).
pub(crate) fn rendered_json(rendered: Option<&Rendered>) -> String {
    rendered_value(rendered).to_string()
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

/// What a `Manipulate` body evaluated to: an interactive 3D scene, a picture, typeset math
/// (MathML + plain text), or plain text when neither is available.
pub(crate) enum Rendered {
    Plot3D(String),
    Graphic(String),
    Math { text: String, mathml: String },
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
    if crate::scene3d::is_deferred_3d_statement(body) {
        let silent = format!("{expression};");
        if woxi::interpret_with_stdout(&silent).is_ok() {
            if let Some(output) = woxi::get_last_output() {
                if let Some(scene) = crate::scene3d::scene3d_stateless(&output, body) {
                    return Some(Rendered::Plot3D(scene));
                }
            }
        }
    }
    let result = woxi::interpret_with_stdout(&expression).ok()?;
    let expr = result.expr.as_ref();
    if result.result != "\0" {
        if let Some(formatted) = expr.and_then(crate::eval::format_text_form) {
            return Some(Rendered::Text(formatted));
        }
    }
    if let Some(scene) = expr.and_then(|e| crate::scene3d::scene3d_stateless(e, body)) {
        return Some(Rendered::Plot3D(scene));
    }
    if let Some(svg) = result.graphics.filter(|svg| !svg.trim().is_empty()) {
        if let Some(mathml) = expr.and_then(crate::mathml::math_container_to_mathml) {
            return Some(Rendered::Math {
                text: result.result.trim().to_string(),
                mathml,
            });
        }
        return Some(Rendered::Graphic(crate::svg::normalize_graphic_ink(&svg)));
    }
    if result.result == "\0" {
        return None;
    }
    if let Some(drawing) = result
        .output_svg
        .as_deref()
        .filter(|svg| !svg.trim().is_empty() && crate::svg::is_drawing_svg(svg))
    {
        return Some(Rendered::Graphic(crate::svg::normalize_graphic_ink(
            drawing,
        )));
    }
    if let Some(mathml) = expr.and_then(crate::mathml::expr_to_mathml) {
        return Some(Rendered::Math {
            text: result.result,
            mathml,
        });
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

/// Decodes the flat `{"name":"InputForm"}` binding object sent by the frontend.
pub(crate) fn parse_bindings(json: &str) -> Vec<(String, String)> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    map.into_iter()
        .filter(|(key, _)| !key.is_empty())
        .filter_map(|(key, value)| match value {
            serde_json::Value::String(s) => Some((key, s)),
            serde_json::Value::Number(n) => Some((key, n.to_string())),
            serde_json::Value::Bool(b) => Some((key, if b { "True" } else { "False" }.to_string())),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{parse_bindings, parse_manipulate, split_top_level};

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

    #[test]
    fn parse_bindings_decodes_json_types_and_ignores_invalid() {
        let mut parsed =
            parse_bindings(r#"{"a":"x + \"1\"","n":2.5,"ok":true,"no":false,"":1,"bad":[1]}"#);
        parsed.sort();
        assert_eq!(
            parsed,
            vec![
                ("a".to_string(), "x + \"1\"".to_string()),
                ("n".to_string(), "2.5".to_string()),
                ("no".to_string(), "False".to_string()),
                ("ok".to_string(), "True".to_string()),
            ]
        );
        assert!(parse_bindings("not json").is_empty());
        assert!(parse_bindings("[1, 2]").is_empty());
    }
}
