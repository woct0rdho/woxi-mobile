//! Evaluation: one entry at a time, and the items its statements produce.

use crate::manipulate::{
    is_plain_symbol, manipulate_initial, manipulate_json, parse_bindings, parse_manipulate,
    render_body, rendered_json,
};
use crate::output::{
    graphics_item_with_plot, graphics_item_with_plot3d, item, residual_text, sound_item, text_item,
    warning_item,
};
use crate::plot::{capture_statement, register_plot, Capture};
use crate::warnings::{dedupe_stdout, format_warning};

/// The interpreter answers bare numbers, quoted strings and simple braced lists on a fast
/// path that does not record `%`/`Out[]` history, which makes `%` after such a cell resolve
/// to whatever came before it. Parenthesizing the statement routes it through the normal
/// path, which does record it. The value and its typesetting are unchanged.
pub(crate) fn literal_statement(statement: &str) -> String {
    let trimmed = statement.trim();
    if trimmed.is_empty() || trimmed.ends_with(';') {
        return statement.to_string();
    }
    let literal = trimmed.parse::<i64>().is_ok()
        || (trimmed.contains('.') && trimmed.parse::<f64>().is_ok())
        || (trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"'))
        || (trimmed.starts_with('{') && trimmed.ends_with('}'));
    if literal {
        format!("({trimmed})")
    } else {
        statement.to_string()
    }
}

/// Formats single-argument plain-text display wrappers (`TeXForm`, `FullForm`,
/// `CForm`, `FortranForm`, `MathMLForm`) into their converted text, matching a
/// Wolfram notebook.
///
/// Upstream `woxi` 0.5.0 skips SVG generation for these forms in visual mode so
/// they display as plain text, but `format_top_level_result` only unwraps
/// `StandardForm`, `InputForm`, and `Quantity`, leaving the rest in CLI
/// `OutputForm` (e.g. `TeXForm[x^3/3]`). Remove once upstream unwraps them in
/// visual mode (see `docs/output_typesetting.md`).
pub(crate) fn format_text_form(expr: &woxi::syntax::Expr) -> Option<String> {
    let woxi::syntax::Expr::FunctionCall { name, args } = expr else {
        return None;
    };
    if args.len() != 1
        || !matches!(
            name.as_str(),
            "TeXForm" | "FullForm" | "CForm" | "FortranForm" | "MathMLForm"
        )
    {
        return None;
    }
    match woxi::functions::string_ast::to_string_ast(std::slice::from_ref(expr)) {
        Ok(woxi::syntax::Expr::String(ref text)) => Some(text.clone()),
        _ => None,
    }
}

pub(crate) fn evaluate_statement_items(stmt: &str, capture: Capture) -> Vec<String> {
    let mut items = Vec::new();
    // Bare literals are answered by an interpreter fast path that does not record
    // `%` history. See `literal_statement`.
    let evaluated = literal_statement(stmt);
    match woxi::interpret_with_stdout(&evaluated) {
        Ok(mut result) => {
            let stdout = dedupe_stdout(&result.stdout, &result.warnings);
            if !stdout.is_empty() {
                items.push(item("print", &stdout));
            }
            for warning in &result.warnings {
                items.push(warning_item(&format_warning(warning)));
            }

            let output = result.expr.take().or_else(woxi::get_last_output);
            let sound = result.sound.take();
            let graphics = result
                .graphics
                .as_deref()
                .filter(|svg| !svg.trim().is_empty());

            // Interactive controls are emitted with the view they start on.
            if let Some((body, controls)) = parse_manipulate(stmt) {
                let initial = manipulate_initial(&body, &controls);
                items.push(manipulate_json(&body, &controls, initial.as_ref()));
                return items;
            }

            // Playable audio from `Play`, `Sound` or `Audio`. A trailing semicolon (or
            // `EmitSound`, which returns Null) leaves no output item, as in Woxi's own host.
            if let Some(audio) = sound
                .as_ref()
                .filter(|audio| !audio.embedded && result.result != "\0")
            {
                items.push(sound_item(audio));
                return items;
            }
            let embedded_audio = sound.as_ref().filter(|audio| audio.embedded);

            if result.result != "\0" {
                if let Some(formatted) = output.as_ref().and_then(format_text_form) {
                    items.push(item("text", &formatted));
                    return items;
                }
            }

            if let Some(scene3d) = output
                .as_ref()
                .and_then(|expr| crate::scene3d::scene3d(expr, stmt))
            {
                items.push(graphics_item_with_plot3d(&scene3d));
                let residual = residual_text(&result.result);
                if !residual.is_empty() {
                    items.push(item("text", &residual));
                }
            } else if let Some(svg) = graphics {
                // Math formatting containers (`MatrixForm`, `Grid`, `TableForm`, `Row`,
                // `Column`, `Framed`, `Highlighted`, or lists holding them) come through
                // `graphics` in Woxi 0.5.0 without italics or accurate column widths. Emit
                // MathML directly when the expression holds no picture, audio, or unknown
                // option (no redundant SVG fallback).
                let math_container_ml = if embedded_audio.is_none() {
                    output
                        .as_ref()
                        .and_then(crate::mathml::math_container_to_mathml)
                } else {
                    None
                };
                if let Some(mathml) = math_container_ml {
                    items.push(text_item("text", &result.result, Some(&mathml)));
                    return items;
                }
                // The payload and the samples of an interactive plot. The samples are the
                // picture's own points: there is no pre-sample, so the first gesture starts from
                // exactly the range the picture shows.
                let (plot, layer) = match output
                    .as_ref()
                    .and_then(|expr| register_plot(expr, &capture))
                {
                    Some((payload, samples)) => (Some(payload), Some(samples)),
                    None => (None, None),
                };
                let normalized;
                let final_svg = if plot.is_none() {
                    normalized = crate::svg::normalize_graphic_ink(svg);
                    normalized.as_str()
                } else {
                    svg
                };
                items.push(graphics_item_with_plot(
                    Some(final_svg),
                    plot.as_deref(),
                    layer.as_deref(),
                    embedded_audio,
                ));
                let residual = residual_text(&result.result);
                if !residual.is_empty() {
                    items.push(item("text", &residual));
                }
            } else if result.result == "\0" {
                // `Null` (e.g. `Print[...]`, trailing semicolon) is suppressed even when
                // Woxi 0.5.0 still emits a `<text>Null</text>` SVG.
            } else {
                let raw_svg = result
                    .output_svg
                    .as_deref()
                    .filter(|svg| !svg.trim().is_empty());
                if let Some(drawing) = raw_svg.filter(|svg| crate::svg::is_drawing_svg(svg)) {
                    let normalized = crate::svg::normalize_graphic_ink(drawing);
                    items.push(graphics_item_with_plot(Some(&normalized), None, None, None));
                } else {
                    let mathml = output.as_ref().and_then(crate::mathml::expr_to_mathml);
                    items.push(text_item("text", &result.result, mathml.as_deref()));
                }
            }
        }
        Err(error) => items.push(item("error", &format!("{error}"))),
    }
    items
}

pub(crate) fn evaluate_all(input: &str) -> String {
    let mut items = Vec::new();
    for statement in woxi::split_into_statements(input) {
        if statement.trim().is_empty() {
            continue;
        }
        // Captured before the statement runs, so the interpreter's `%` still refers
        // to the previous result while the statement is being evaluated.
        let capture = capture_statement(&statement);
        items.extend(evaluate_statement_items(&statement, capture));
    }
    format!("[{}]", items.join(","))
}

/// Re-renders a `Manipulate` body with new control values.
/// `bindings_json` maps variable names to InputForm values, e.g. `{"a":"2.5"}`.
pub(crate) fn evaluate_manipulate(body: &str, bindings_json: &str) -> String {
    let bindings: Vec<(String, String)> = parse_bindings(bindings_json)
        .into_iter()
        .filter(|(name, _)| is_plain_symbol(name))
        .collect();
    if bindings.is_empty() {
        return "{}".to_string();
    }
    rendered_json(render_body(body, &bindings).as_ref())
}

#[cfg(test)]
mod tests {
    use super::{evaluate_all, literal_statement};

    fn reset() {
        woxi::clear_state();
    }

    #[test]
    fn bare_literals_are_parenthesized() {
        assert_eq!(literal_statement("42"), "(42)");
        assert_eq!(literal_statement(" 3.5 "), "(3.5)");
        assert_eq!(literal_statement("\"hi\""), "(\"hi\")");
        assert_eq!(literal_statement("{1, 2}"), "({1, 2})");
        assert_eq!(literal_statement("42;"), "42;");
        assert_eq!(literal_statement("a = 1"), "a = 1");
        assert_eq!(
            literal_statement("Plot[Sin[x], {x, 0, 1}]"),
            "Plot[Sin[x], {x, 0, 1}]"
        );
    }

    #[test]
    fn percent_sees_bare_literals() {
        reset();
        evaluate_all("42");
        let items = evaluate_all("%");
        assert!(items.contains("\"text\":\"42\""), "{items}");
    }

    #[test]
    fn play_returns_a_sound_item_with_audio() {
        reset();
        let items = evaluate_all("Play[Sin[440 2 Pi t], {t, 0, 0.05}]");
        assert!(items.contains("\"type\":\"sound\""), "{items}");
        assert!(items.contains("\"mime\":\"audio/wav\""), "{items}");
        assert!(items.contains("\"audio\":\"UklGR"), "{items}");
        assert!(!items.contains("\"type\":\"text\""), "{items}");
        assert!(!items.contains("-Sound-"), "{items}");
    }

    #[test]
    fn a_trailing_semicolon_suppresses_the_sound_item() {
        reset();
        let items = evaluate_all("Play[Sin[440 2 Pi t], {t, 0, 0.05}];");
        assert_eq!(items, "[]");
    }

    #[test]
    fn music_score_carries_its_audio_with_the_graphics() {
        reset();
        let items =
            evaluate_all("MusicScore[{MusicNote[\"C4\"], MusicNote[\"E4\"], MusicNote[\"G4\"]}]");
        assert!(items.contains("\"type\":\"graphics\""), "{items}");
        assert!(items.contains("\"audio\":\"UklGR"), "{items}");
        assert!(items.contains("\"mime\":\"audio/wav\""), "{items}");
        assert!(items.contains("music-button"), "{items}");
    }

    #[test]
    fn print_does_not_emit_trailing_null_output() {
        reset();
        let items = evaluate_all("Print[1/2 + x^2]");
        assert!(items.contains("\"type\":\"print\""), "{items}");
        assert!(!items.contains("\"type\":\"text\""), "{items}");
        assert!(!items.contains("\\u0000"), "{items}");
    }

    #[test]
    fn part_warning_is_not_duplicated_in_stdout() {
        reset();
        let items = evaluate_all("Part[{1, 2}, 5]");
        assert!(!items.contains("\"type\":\"print\""), "{items}");
        assert_eq!(items.matches("Part::partw").count(), 2, "{items}"); // text + span
    }

    #[test]
    fn division_by_zero_warning_collapses_to_inline_w1_spans() {
        reset();
        let items = evaluate_all("1/0");
        assert!(
            items.contains("Infinite expression 1/0 encountered."),
            "{items}"
        );
        assert!(items.contains("[\"c\",\"1/0\"]"), "{items}");
    }

    #[test]
    fn manipulate_math_body_carries_mathml_without_svg() {
        reset();
        let items = evaluate_all("Manipulate[1/a + x^a, {a, 2, 5, 1}]");
        assert!(items.contains("\"type\":\"manipulate\""), "{items}");
        assert!(items.contains("\"mathml\":\""), "{items}");
        assert!(!items.contains("\"svg\":"), "{items}");
    }

    #[test]
    fn math_results_emit_mathml_without_redundant_svg() {
        reset();
        for stmt in ["1/2 + x^2", "MatrixForm[{{1, 2}, {3, 4}}]"] {
            let items = evaluate_all(stmt);
            assert!(items.contains("\"mathml\":\""), "{stmt}: {items}");
            assert!(!items.contains("\"svg\":"), "{stmt}: {items}");
        }
    }

    #[test]
    fn text_display_forms_render_converted_text() {
        reset();

        let tex = evaluate_all("TeXForm[Integrate[x^2, x]]");
        assert!(tex.contains(r#""text":"\\frac{x^3}{3}""#), "{tex}");
        assert!(!tex.contains("TeXForm["), "{tex}");
        assert!(!tex.contains("\"mathml\":"), "{tex}");

        let tex_mat = evaluate_all("TeXForm[{{1, 2}, {3, 4}}]");
        assert!(tex_mat.contains("begin{array}{cc}"), "{tex_mat}");
        assert!(!tex_mat.contains("TeXForm["), "{tex_mat}");

        let tex_table = evaluate_all("TeXForm[TableForm[{{1}, {2, 3}}]]");
        assert!(tex_table.contains("begin{array}{cc}"), "{tex_table}");
        assert!(!tex_table.contains("TeXForm["), "{tex_table}");

        let full = evaluate_all("FullForm[1/2 + x^2]");
        assert!(full.contains("Plus[Rational[1, 2], Power[x, 2]]"), "{full}");
        assert!(!full.contains("FullForm["), "{full}");

        let cform = evaluate_all("CForm[x^2 + 1]");
        assert!(cform.contains("Power(x,2)"), "{cform}");
        assert!(!cform.contains("CForm["), "{cform}");

        let fform = evaluate_all("FortranForm[x^2 + 1]");
        assert!(fform.contains("x**2"), "{fform}");
        assert!(!fform.contains("FortranForm["), "{fform}");

        let mml = evaluate_all("MathMLForm[1/2]");
        assert!(mml.contains("<mfrac>"), "{mml}");
        assert!(!mml.contains("MathMLForm["), "{mml}");
        assert!(!mml.contains("\"mathml\":"), "{mml}");

        // Trailing semicolon still suppresses output.
        assert_eq!(evaluate_all("TeXForm[x^2];"), "[]");
    }

    #[test]
    fn manipulate_tex_form_renders_converted_text() {
        reset();
        let items = evaluate_all("Manipulate[TeXForm[x^a/a], {a, 2, 4, 1}]");
        assert!(items.contains("\"type\":\"manipulate\""), "{items}");
        assert!(
            items.contains(r#""initial":{"text":"\\frac{x^2}{2}"}"#),
            "{items}"
        );
    }
}
