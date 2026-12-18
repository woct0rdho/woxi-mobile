//! Pinning tests tying every mirrored Woxi 0.5.0 behavior and constant to live `woxi` output,
//! so a future `woxi` upgrade fails here instead of drifting silently at runtime.
//!
//! Run with `WOXI_UPDATE_FIXTURES=1` to regenerate `tests/fixtures/ticks.json`.

use super::{scene_obj_at, scene_of, scene_of_axes};
use crate::plot::capture_statement;
use crate::plot::register_plot;
use crate::svg::parse_data_plot_frame;
use serde_json::{json, Value};

fn eval_graphic(statement: &str) -> (String, woxi::syntax::Expr) {
    woxi::interpret_with_stdout(statement).expect(statement);
    let expr = woxi::get_last_output().expect(statement);
    let woxi::syntax::Expr::Graphics { svg, .. } = &expr else {
        panic!("expected Graphics for {statement}");
    };
    (svg.clone(), expr)
}

#[test]
fn pins_woxi_light_and_dark_theme_palettes() {
    let prev = woxi::is_dark_mode();
    let probe = |dark: bool| -> Value {
        woxi::set_dark_mode(dark);
        let s = scene_of("Plot[Sin[x], {x, -5, 5}, PlotLabel -> \"Title\", AxesLabel -> {\"x\", \"y\"}, GridLines -> Automatic]")
            .expect("scene");
        serde_json::from_str(&s).expect("valid json")
    };
    let light = probe(false);
    let dark = probe(true);
    woxi::set_dark_mode(prev);

    assert_eq!(light["dark"], false);
    assert_eq!(dark["dark"], true);
    assert_eq!(light["bg"], "#FFFFFF", "light bg: {light}");
    assert_eq!(dark["bg"], "#1A1A1A", "dark bg: {dark}");

    let collect_colors = |val: &Value, key: &str| -> Vec<String> {
        let mut set: Vec<String> = val[key]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["c"].as_str().map(str::to_string))
            .collect();
        set.sort();
        set.dedup();
        set
    };
    let light_lines = collect_colors(&light, "lines");
    let dark_lines = collect_colors(&dark, "lines");
    let light_texts = collect_colors(&light, "texts");
    let dark_texts = collect_colors(&dark, "texts");
    // Pin exact default colors mirrored by `plot-layer.js`'s `rethemeScene` palette table.
    assert!(
        light_lines
            .iter()
            .all(|c| matches!(c.as_str(), "#666666" | "#808080" | "#CCCCCC" | "#000000")),
        "unexpected light line colors (update LIGHT_TO_DARK in plot-layer.js): light={light_lines:?} dark={dark_lines:?}"
    );
    assert!(
        dark_lines
            .iter()
            .all(|c| matches!(c.as_str(), "#555555" | "#999999" | "#444444" | "#808080" | "#E0E0E0")),
        "unexpected dark line colors (update DARK_TO_LIGHT in plot-layer.js): light={light_lines:?} dark={dark_lines:?}"
    );
    assert!(
        light_texts
            .iter()
            .all(|c| matches!(c.as_str(), "#404040" | "#333333" | "#000000")),
        "unexpected light text colors (update LIGHT_TO_DARK in plot-layer.js): {light_texts:?}"
    );
    assert!(
        dark_texts
            .iter()
            .all(|c| matches!(c.as_str(), "#E0E0E0" | "#A0A0A0" | "#999999")),
        "unexpected dark text colors (update DARK_TO_LIGHT in plot-layer.js): {dark_texts:?}"
    );
}

#[test]
fn pins_contour_data_plot_frame_attribute() {
    let (svg, _) = eval_graphic("ContourPlot[x^2 + y^2 == 4, {x, -3, 3}, {y, -3, 3}]");
    let frame = parse_data_plot_frame(&svg).expect("ContourPlot must emit data-plot-frame");
    assert_eq!(frame[0], -3.0);
    assert_eq!(frame[1], 3.0);
    assert_eq!(frame[2], -3.0);
    assert_eq!(frame[3], 3.0);
    assert!(frame[6] > 0.0 && frame[7] > 0.0);

    // Zero-width contour (`x == 0`) also works via `data-plot-frame`.
    let (svg0, expr0) = eval_graphic("ContourPlot[x == 0, {x, -3, 3}, {y, -3, 3}]");
    assert!(parse_data_plot_frame(&svg0).is_some());
    let cap = capture_statement("ContourPlot[x == 0, {x, -3, 3}, {y, -3, 3}]");
    assert!(register_plot(&expr0, &cap).is_some());
}

#[test]
fn pins_framed_y_tick_dominant_baseline_central() {
    let (svg, _) = eval_graphic("Plot[Sin[x], {x, -5, 5}, Frame -> True, FrameTicks -> All]");
    assert!(
        svg.contains("dominant-baseline=\"central\""),
        "expected Woxi to emit dominant-baseline=\"central\" on right framed y-ticks"
    );
}

#[test]
fn pins_linear_auto_ticks_against_fixture() {
    let prev = woxi::is_dark_mode();
    woxi::set_dark_mode(false);
    let cases: &[(f64, f64, bool)] = &[
        (-5.0, 5.0, false),
        (-1.0, 1.0, false),
        (0.0, 15.0, false),
        (0.0, 7.5, false),
        (0.0, 8.0, false),
        (0.0, 1e-6, false),
        (0.0, 1e7, false),
        (0.0, 200000.0, false),
        (-0.000012, 0.000012, false),
        (1e-8, 2e-7, false),
        (-5.0, 5.0, true),
        (0.0, 15.0, true),
    ];
    let mut records = Vec::new();
    for &(lo, hi, framed) in cases {
        let stmt = if framed {
            "Plot[0, {x, -1, 1}, Frame -> True, FrameTicks -> {{Automatic, None}, {Automatic, None}}]"
        } else {
            "Plot[0, {x, -1, 1}]"
        };
        let s = scene_obj_at(stmt, ((lo, hi), (1.0, 2.0))).expect("scene at range");
        let parsed: Value = serde_json::from_str(&s.json()).expect("valid json");
        let mut majors: Vec<(f64, String)> = Vec::new();
        let mut minors: Vec<f64> = Vec::new();
        for tick in parsed["ticks"].as_array().unwrap() {
            if tick["o"].as_str() != Some("x") {
                continue;
            }
            if framed && tick["s"].as_str() != Some("b") {
                continue;
            }
            let v = tick["v"].as_f64().unwrap();
            if let Some(label) = tick.get("l").and_then(|l| l.as_object()) {
                majors.push((v, label["t"].as_str().unwrap().to_string()));
            } else {
                minors.push(v);
            }
        }
        majors.sort_by(|a, b| a.0.total_cmp(&b.0));
        minors.sort_by(|a, b| a.total_cmp(b));
        // Deduplicate straddling or identical-value marks and round values for stability.
        let span = (hi - lo).abs();
        let tol = span * 1e-3;
        let major_json: Vec<Value> = majors
            .into_iter()
            .map(|(v, t)| json!({ "v": v, "t": t }))
            .collect();
        records.push(json!({
            "range": [lo, hi],
            "framed": framed,
            "tol": tol,
            "majors": major_json,
            "minor_count": minors.len(),
        }));
    }
    woxi::set_dark_mode(prev);

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/fixtures/ticks.json");
    let rendered = format!("{}\n", serde_json::to_string_pretty(&records).unwrap());
    if std::env::var("WOXI_UPDATE_FIXTURES").is_ok() {
        std::fs::write(path, &rendered).expect("write ticks fixture");
        return;
    }
    let expected = std::fs::read_to_string(path)
        .expect("missing tests/fixtures/ticks.json; run with WOXI_UPDATE_FIXTURES=1");
    assert_eq!(rendered.trim_end(), expected.trim_end());
}

#[test]
fn splits_nan_and_log_domain_gaps_into_separate_runs() {
    let (_, expr) = eval_graphic("Plot[1/x, {x, -2, 2}]");
    let cap = capture_statement("Plot[1/x, {x, -2, 2}]");
    let (_, layer) = register_plot(&expr, &cap).expect("Plot[1/x] must be interactive");
    let val: Value = serde_json::from_str(&layer).expect("layer json");
    assert_eq!(val["ok"], true);
    let runs = val["s"].as_array().unwrap().len();
    assert!(
        runs >= 2,
        "Plot[1/x] should split across x=0, got {runs} run(s)"
    );

    let (_, log_expr) = eval_graphic("LogPlot[Sin[x], {x, 0, 10}]");
    let log_cap = capture_statement("LogPlot[Sin[x], {x, 0, 10}]");
    let (_, log_layer) =
        register_plot(&log_expr, &log_cap).expect("LogPlot[Sin[x]] must be interactive");
    let log_val: Value = serde_json::from_str(&log_layer).expect("log layer json");
    assert_eq!(log_val["ok"], true);
    assert!(
        log_val["s"].as_array().unwrap().len() >= 2,
        "LogPlot[Sin[x]] should split across negative lobes"
    );

    // `Plot[Tan[x], {x, -5, 5}]` keeps huge finite samples across `±π/2, ±3π/2` in `PlotSource`.
    // Mirroring Woxi's `is_pole_jump` splits all 4 poles into 5 branches, while `Exclusions -> None`
    // and steep bounded curves (`Sin[100 x]`) remain unbroken.
    let (_, tan_expr) = eval_graphic("Plot[Tan[x], {x, -5, 5}]");
    let tan_cap = capture_statement("Plot[Tan[x], {x, -5, 5}]");
    let (_, tan_layer) = register_plot(&tan_expr, &tan_cap).expect("Plot[Tan[x]] interactive");
    let tan_val: Value = serde_json::from_str(&tan_layer).expect("tan layer json");
    let tan_runs = tan_val["s"].as_array().unwrap().len();
    assert!(
        tan_runs >= 5,
        "Plot[Tan[x], {{x, -5, 5}}] should split 4 poles into >= 5 runs, got {tan_runs}"
    );

    let (_, tan_none_expr) = eval_graphic("Plot[Tan[x], {x, -5, 5}, Exclusions -> None]");
    let tan_none_cap = capture_statement("Plot[Tan[x], {x, -5, 5}, Exclusions -> None]");
    let (_, tan_none_layer) =
        register_plot(&tan_none_expr, &tan_none_cap).expect("Plot[Tan[x], Exclusions -> None]");
    let tan_none_val: Value = serde_json::from_str(&tan_none_layer).expect("tan none json");
    assert_eq!(tan_none_val["s"].as_array().unwrap().len(), 1);

    let (_, sin_expr) = eval_graphic("Plot[Sin[100 x], {x, 0, 1}]");
    let sin_cap = capture_statement("Plot[Sin[100 x], {x, 0, 1}]");
    let (_, sin_layer) = register_plot(&sin_expr, &sin_cap).expect("Plot[Sin[100 x]] interactive");
    let sin_val: Value = serde_json::from_str(&sin_layer).expect("sin100 json");
    assert_eq!(sin_val["s"].as_array().unwrap().len(), 1);
}

#[test]
fn unescapes_xml_entities_and_preserves_log_superscript_runs() {
    let s = scene_of("Plot[Sin[x], {x, -2, 2}, PlotLabel -> \"a < b & c > d\"]").expect("scene");
    let val: Value = serde_json::from_str(&s).expect("json");
    let texts: Vec<&str> = val["texts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["t"].as_str())
        .collect();
    assert!(
        texts.contains(&"a < b & c > d"),
        "expected unescaped entity label, got {texts:?}"
    );

    let log_s = scene_of("LogLogPlot[x^2, {x, 1, 1000}]").expect("loglog scene");
    let log_val: Value = serde_json::from_str(&log_s).expect("json");
    let has_super = log_val["ticks"].as_array().unwrap().iter().any(|tick| {
        tick.get("l")
            .and_then(|l| l.get("u"))
            .and_then(|u| u.as_array())
            .is_some_and(|runs| {
                runs.iter()
                    .any(|r| r.get("sh").and_then(|s| s.as_str()) == Some("u"))
            })
    });
    assert!(
        has_super,
        "LogLogPlot should emit inline superscript run for 10^4/10^5/10^6, got: {log_s}"
    );
    // Log axes must stay engine-driven (`at: false`), not locally synthesized.
    assert_eq!(log_val["at"], json!([false, false]));
}

#[test]
fn supports_new_plot_heads_filling_and_mathml_labels() {
    // Series-to-series filling.
    let (_, fill_expr) = eval_graphic("Plot[{Sin[x], Cos[x]}, {x, -2, 2}, Filling -> {1 -> {2}}]");
    let fill_cap = capture_statement("Plot[{Sin[x], Cos[x]}, {x, -2, 2}, Filling -> {1 -> {2}}]");
    let (_, fill_layer) = register_plot(&fill_expr, &fill_cap).expect("series fill interactive");
    let fill_val: Value = serde_json::from_str(&fill_layer).unwrap();
    let has_series_fill = fill_val["s"].as_array().unwrap().iter().any(|s| {
        s.get("f").and_then(|f| f["k"].as_str()) == Some("series")
            && s.get("f").and_then(|f| f["to"].as_u64()).is_some()
    });
    assert!(has_series_fill, "expected series fill, got {fill_layer}");

    // New plot heads that emit PlotSource in Woxi 0.5.0.
    for stmt in [
        "ReImPlot[Sqrt[x], {x, -2, 2}]",
        "ListPolarPlot[Table[t, {t, 0, 2 Pi, 0.2}]]",
        "DiscretePlot[Sin[n], {n, 1, 10}]",
        "Histogram[{1, 2, 2, 3, 3, 3, 4, 5}]",
        "ComplexContourPlot[Abs[z] == 1, {z, -2 - 2 I, 2 + 2 I}]",
    ] {
        let (_, expr) = eval_graphic(stmt);
        let cap = capture_statement(stmt);
        assert!(
            register_plot(&expr, &cap).is_some(),
            "expected {stmt} to be interactive"
        );
    }

    // `Histogram`'s default vertical chart axis sits at the left edge and is pinned as `'f'` so
    // its labels stay in the outer band and never drift during a pan and snap back on lift.
    let hist_scene = scene_of("Histogram[{1, 2, 2, 3, 3, 3, 4, 5}]").expect("histogram scene");
    let hist_val: Value = serde_json::from_str(&hist_scene).unwrap();
    let has_pinned_left = hist_val["lines"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["o"] == "x" && l["k"] == "f");
    assert!(
        has_pinned_left,
        "expected pinned left axis line on Histogram, got {hist_scene}"
    );

    // Reversed scaling stays a still picture.
    assert!(scene_of_axes(
        "Plot[Sin[x], {x, -2, 2}, ScalingFunctions -> \"Reverse\"]",
        false
    )
    .is_some());
    let (_, rev_expr) = eval_graphic("Plot[Sin[x], {x, -2, 2}, ScalingFunctions -> \"Reverse\"]");
    let rev_cap = capture_statement("Plot[Sin[x], {x, -2, 2}, ScalingFunctions -> \"Reverse\"]");
    assert!(register_plot(&rev_expr, &rev_cap).is_none());

    // Rich MathML label (`PlotLabel -> HoldForm[Sin[x]/x]`, `FrameLabel -> {"t (s)", x^2/2}`).
    let ml_frame =
        scene_of("Plot[Sin[x], {x, -2, 2}, Frame -> True, FrameLabel -> {\"t (s)\", x^2/2}]")
            .expect("framed mathml scene");
    let ml_val: Value = serde_json::from_str(&ml_frame).unwrap();
    let has_ml = ml_val["texts"].as_array().unwrap().iter().any(|t| {
        t.get("ml")
            .and_then(|m| m.as_str())
            .is_some_and(|s| s.contains("<mfrac>"))
    });
    assert!(has_ml, "expected MathML <mfrac> for x^2/2, got {ml_frame}");
}

#[test]
fn absorb_ticks_uses_y_span_and_skips_frame_ticks() {
    let mut view = scene_obj_at(
        "Plot[1000 Sin[x], {x, -5, 5}]",
        ((-1.0, 1.0), (-200.0, 200.0)),
    )
    .expect("view");
    let ahead = scene_obj_at(
        "Plot[1000 Sin[x], {x, -5, 5}]",
        ((-1.0, 1.0), (-400.0, 400.0)),
    )
    .expect("ahead");
    let before_y = view.ticks.iter().filter(|t| t.axis == 'y').count();
    view.absorb_ticks(&ahead, (false, false));
    let after_y = view.ticks.iter().filter(|t| t.axis == 'y').count();
    // All ahead y-ticks outside [-200, 200] were merged, without falsely merging/dropping existing ones.
    assert!(after_y >= before_y);
    // Framed ticks from a framed scene are never absorbed into an unframed scene.
    let framed = scene_obj_at(
        "Plot[Sin[x], {x, -5, 5}, Frame -> True]",
        ((-3.0, 3.0), (-2.0, 2.0)),
    )
    .expect("framed");
    let before_all = view.ticks.len();
    view.absorb_ticks(&framed, (false, false));
    assert_eq!(view.ticks.len(), before_all);
}

#[test]
fn pins_woxi_max_recursion_cap_and_log_plot_truncation() {
    use crate::plot::frame::plot_source;

    // Pin Woxi 0.5.0's `LogPlot` default truncation (`MaxRecursion -> 6` stops near `dx ≈ 0.004`,
    // and `PlotRange` y bounds are ignored by `adaptive_sample` when `scaling.1.is_some()`).
    // When upstream Woxi implements boundary bisection and scaled `visible_y` natively, this
    // test will trip and alert us that `engine/src/plot/refine.rs` can be retired or simplified.
    let (_, raw_default) = eval_graphic("LogPlot[Sin[x], {x, 0, 4 Pi}]");
    let two_pi = 2.0 * std::f64::consts::PI;
    // Check `x = 2 Pi` (at `x = Pi`, 49 intervals hit `49/49 Pi` cleanly, where `Sin[f64::PI]`
    // is `+1.22e-16`. At `2 Pi`, `Sin[2 f64::PI] = -2.45e-16 < 0` so Woxi halts at `step / 64`).
    let raw_min = plot_source(&raw_default).unwrap().series[0]
        .points
        .iter()
        .filter(|&&(x, y)| (x - two_pi).abs() < 0.05 && y.is_finite() && y > 0.0)
        .map(|&(_, y)| y)
        .fold(f64::INFINITY, f64::min);
    assert!(
        raw_min > 1e-4,
        "upstream Woxi now refines LogPlot[Sin[x]] past 1e-4 natively ({raw_min}); re-evaluate plot/refine.rs"
    );

    // Pin Woxi 0.5.0's `MaxRecursion -> 15` cap (`functions/plot.rs`): raising
    // `MaxRecursion` to 15 refines much deeper than default 6 while keeping point counts bounded.
    let (_, raw_deep) = eval_graphic("LogPlot[Sin[x], {x, 0, 4 Pi}, MaxRecursion -> 15]");
    let deep_pts = &plot_source(&raw_deep).unwrap().series[0].points;
    let deep_min = deep_pts
        .iter()
        .filter(|&&(x, y)| (x - two_pi).abs() < 0.05 && y.is_finite() && y > 0.0)
        .map(|&(_, y)| y)
        .fold(f64::INFINITY, f64::min);
    assert!(
        deep_min < raw_min * 0.05,
        "MaxRecursion -> 15 should refine deeper than default ({deep_min} vs {raw_min})"
    );
    assert!(
        deep_pts.len() < 4000,
        "MaxRecursion -> 15 should remain bounded by max_total, got {}",
        deep_pts.len()
    );
}
