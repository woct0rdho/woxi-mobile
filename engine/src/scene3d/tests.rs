use super::{
    handle_plot3d_request, is_deferred_3d_statement, scene3d, scene3d_replay_handle, Extract,
};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use serde_json::{json, Value};

fn scene_json(statement: &str) -> Option<String> {
    woxi::clear_state();
    woxi::set_dark_mode(false);
    if is_deferred_3d_statement(statement) {
        let silent = format!("{};", statement.trim());
        woxi::interpret_with_stdout(&silent).ok()?;
    } else {
        woxi::interpret_with_stdout(statement).ok()?;
    }
    let output = woxi::get_last_output()?;
    scene3d(&output, statement)
}

fn scene(statement: &str) -> Option<Value> {
    let raw = scene_json(statement)?;
    Some(serde_json::from_str(&raw).expect("valid scene3d JSON"))
}

fn decode_f32(b64: &str) -> Vec<f32> {
    let bytes = BASE64.decode(b64).expect("base64");
    assert_eq!(bytes.len() % 4, 0);
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

fn decode_indices(part: &Value) -> Vec<u32> {
    let bytes = BASE64
        .decode(part["i"].as_str().expect("indices"))
        .expect("base64");
    if part["it"].as_str() == Some("u16") {
        assert_eq!(bytes.len() % 2, 0);
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c) as u32)
            .collect()
    } else {
        assert_eq!(bytes.len() % 4, 0);
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect()
    }
}

fn decode_u8(b64: &str) -> Vec<u8> {
    BASE64.decode(b64).expect("base64")
}

fn mesh_part_faces(part: &Value) -> usize {
    if part.is_null() {
        return 0;
    }
    decode_indices(part).len() / 3
}

fn face_count(v: &Value) -> usize {
    mesh_part_faces(&v["mesh"]["opaque"]) + mesh_part_faces(&v["mesh"]["alpha"])
}

fn segment_count(v: &Value) -> usize {
    if v["lines"].is_null() {
        return 0;
    }
    decode_indices(&v["lines"]).len() / 2
}

fn inst_count(v: &Value, key: &str, stride: usize) -> usize {
    let Some(b64) = v["inst"][key].as_str() else {
        return 0;
    };
    let bytes = decode_u8(b64);
    assert_eq!(bytes.len() % stride, 0, "{key} stride mismatch");
    bytes.len() / stride
}

fn validate_mesh_part(part: &Value, label: &str) {
    if part.is_null() {
        return;
    }
    let verts = decode_f32(part["v"].as_str().expect("v"));
    let norms = decode_u8(part["n"].as_str().expect("n"));
    let indices = decode_indices(part);
    assert_eq!(verts.len() % 3, 0, "{label}");
    let vcount = verts.len() / 3;
    assert_eq!(norms.len(), vcount * 3, "{label}");
    assert_eq!(indices.len() % 3, 0, "{label}");
    assert!(verts.iter().all(|x| x.is_finite()), "{label}");
    assert!(
        indices.iter().all(|&i| (i as usize) < vcount),
        "{label}: index out of bounds"
    );
    if let Some(c) = part["c"].as_str() {
        assert_eq!(decode_u8(c).len(), vcount * 4, "{label}");
    } else {
        assert_eq!(part["u"].as_array().map(Vec::len), Some(4), "{label}");
    }
}

fn validate_lines_part(part: &Value, label: &str) {
    if part.is_null() {
        return;
    }
    let verts = decode_f32(part["v"].as_str().expect("v"));
    let indices = decode_indices(part);
    assert_eq!(verts.len() % 3, 0, "{label}");
    let vcount = verts.len() / 3;
    assert_eq!(indices.len() % 2, 0, "{label}");
    assert!(verts.iter().all(|x| x.is_finite()), "{label}");
    assert!(
        indices.iter().all(|&i| (i as usize) < vcount),
        "{label}: line index out of bounds"
    );
    if let Some(c) = part["c"].as_str() {
        assert_eq!(decode_u8(c).len(), vcount * 4, "{label}");
    } else {
        assert_eq!(part["u"].as_array().map(Vec::len), Some(4), "{label}");
    }
}

#[test]
fn core_3d_heads_produce_valid_scenes() {
    for statement in [
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]",
        "ContourPlot3D[x^2 + y^2 + z^2 == 1, {x, -1.2, 1.2}, {y, -1.2, 1.2}, {z, -1.2, 1.2}]",
        "SphericalPlot3D[1 + 0.3 Sin[5 t] Sin[6 p], {t, 0, Pi}, {p, 0, 2 Pi}]",
        "ParametricPlot3D[{Cos[u] (2 + Cos[v]), Sin[u] (2 + Cos[v]), Sin[v]}, {u, 0, 2 Pi}, {v, 0, 2 Pi}]",
        "ParametricPlot3D[{Cos[t], Sin[t], t/5}, {t, 0, 4 Pi}]",
        "RegionPlot3D[x^2 + y^2 + z^2 <= 1, {x, -1, 1}, {y, -1, 1}, {z, -1, 1}]",
        "ListPlot3D[Table[Sin[i/5] Cos[j/5], {i, 0, 10}, {j, 0, 10}]]",
        "RevolutionPlot3D[Sin[t], {t, 0, Pi}]",
        "ComplexPlot3D[(z^2 - 1)/(z^2 + 1), {z, -2 - 2 I, 2 + 2 I}]",
        "ListPointPlot3D[Table[{Cos[t], Sin[t], t/5}, {t, 0, 4 Pi, 0.4}]]",
        "DiscretePlot3D[Sin[i/2] Cos[j/2], {i, 0, 4}, {j, 0, 4}]",
        "MoleculePlot3D[\"caffeine\"]",
        "VectorPlot3D[{y, -x, 0}, {x, -2, 2}, {y, -2, 2}, {z, -2, 2}]",
        "Graphics3D[{Red, Sphere[{0, 0, 0}, 1], Blue, Cuboid[{1, 1, 1}, {2, 2, 2}], Green, Cylinder[{{0, 0, 0}, {0, 0, 2}}, 0.2], Yellow, Cone[{{0, 0, 2}, {0, 0, 3}}, 0.4]}]",
        "Show[Plot3D[Sin[x] Cos[y], {x, -2, 2}, {y, -2, 2}], Graphics3D[{Red, Sphere[{0, 0, 0.5}, 0.4]}]]",
        "PolyhedronData[\"Icosahedron\"]",
    ] {
        let v = scene(statement).unwrap_or_else(|| panic!("expected scene for {statement}"));
        validate_mesh_part(&v["mesh"]["opaque"], statement);
        validate_mesh_part(&v["mesh"]["alpha"], statement);
        validate_lines_part(&v["lines"], statement);
        let total = face_count(&v)
            + segment_count(&v)
            + inst_count(&v, "spheres", 20)
            + inst_count(&v, "cylinders", 32)
            + inst_count(&v, "cones", 32)
            + inst_count(&v, "cuboids", 28)
            + inst_count(&v, "points", 20);
        assert!(total > 0, "{statement}: no geometry");
    }
}

#[test]
fn gpu_instancing_handles_molecules_vectors_and_primitives() {
    let mol = scene("MoleculePlot3D[\"caffeine\"]").expect("caffeine scene");
    assert_eq!(inst_count(&mol, "spheres", 20), 24, "caffeine atoms");
    assert_eq!(inst_count(&mol, "cylinders", 32), 58, "caffeine bonds");
    assert_eq!(mol["boxed"], json!(false));
    assert_eq!(mol["axes"], json!([false, false, false]));
    assert!(mol["resample"].is_null());
    // Woxi's 3-D molecule layout runs an iterative force field seeded with libm `sin`, so
    // the last bits of the auto box ratios vary slightly across OSes. Pin them structurally
    // (positive, normalized, finite) and leave exact box-ratio snapshots to primitive scenes.
    let ratios = mol["box"].as_array().expect("molecule box");
    assert_eq!(ratios.len(), 3);
    assert!(ratios.iter().all(|v| {
        v.as_f64()
            .is_some_and(|x| x.is_finite() && x > 0.0 && x <= 1.0)
    }));
    assert_eq!(ratios[1].as_f64(), Some(1.0));
    // Compressed JSON should be tiny compared to Woxi's 5.58 MB SVG!
    let mol_raw = scene_json("MoleculePlot3D[\"caffeine\"]").unwrap();
    assert!(
        mol_raw.len() < 32_000,
        "caffeine JSON unexpectedly large: {} bytes",
        mol_raw.len()
    );

    let vec = scene("VectorPlot3D[{y, -x, 0.3}, {x, -2, 2}, {y, -2, 2}, {z, -2, 2}]")
        .expect("vector scene");
    let vec_insts = inst_count(&vec, "cylinders", 32) + inst_count(&vec, "cones", 32);
    assert!(
        vec_insts > 0 || segment_count(&vec) > 0,
        "vector plot should have instanced arrows or lines"
    );

    let pts = scene("ListPointPlot3D[{{0, 0, 0}, {1, 2, 3}, {2, 1, 0}}]").expect("points");
    assert_eq!(inst_count(&pts, "points", 20), 3);
}

#[test]
fn option_matrix_keeps_unsupported_options_static_and_accepts_supported() {
    for statement in [
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Ticks -> None]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotStyle -> Directive[Red, Dashing[Small]]]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotStyle -> RGBColor[1, 0]]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotStyle -> Opacity[Red]]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Mesh -> All]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotLegends -> Automatic]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotLabels -> Automatic]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Mesh -> 3]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, MeshFunctions -> {#1 &}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ViewProjection -> \"Bogus\"]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, MeshShading -> {Red, Blue}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Background -> None]",
        "ParametricPlot3D[{Cos[u] (2 + Cos[v]), Sin[u] (2 + Cos[v]), Sin[v]}, {u, 0, 2 Pi}, {v, 0, 2 Pi}, MeshShading -> {Red, Blue}]",
        "ParametricPlot3D[{Cos[u] (2 + Cos[v]), Sin[u] (2 + Cos[v]), Sin[v]}, {u, 0, 2 Pi}, {v, 0, 2 Pi}, BoxRatios -> {1, 2}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, RegionFunction -> Function[{x, y, z}, x^2 + y^2 < 1]]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotRange -> 2]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, AspectRatio -> Automatic]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Texture -> Automatic]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ImageSize -> {Automatic}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotRange :> {{-1, 1}, {-1, 1}, {-1, 1}}]",
        "ContourPlot3D[x^2 + y^2 + z^2 == 1, {x, -1.2, 1.2}, {y, -1.2, 1.2}, {z, -1.2, 1.2}, BoxRatios -> {1, 2, 3}]",
        "ListPlot3D[Table[Sin[i/5] Cos[j/5], {i, 0, 10}, {j, 0, 10}], Boxed -> False]",
        // Scattered ListPlot3D falls back to static SVG (Woxi renders triangles differently).
        "ListPlot3D[{{0, 0, 0}, {1, 0, 1}, {0, 1, 1}, {1, 1, 0}}]",
    ] {
        assert!(scene(statement).is_none(), "expected static fallback for {statement}");
    }

    // Supported interactive options.
    for statement in [
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Filling -> Bottom]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, BoxRatios -> {1, 1, 1}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, BoxRatios -> 2]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Axes -> False]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Axes -> {True, False, True}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Boxed -> False]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ViewPoint -> {0, 0, 3}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ViewPoint -> Top]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ViewPoint -> {0, 0, Infinity}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ViewProjection -> \"Orthographic\"]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ViewVertical -> {0, 1, 0}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ViewAngle -> 0.5]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, SphericalRegion -> True]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotLabel -> \"surface\"]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotLabel -> Sin[x] Cos[y]]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, AxesLabel -> {\"x\", \"y\", \"z\"}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Background -> LightBlue]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Lighting -> \"Neutral\"]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, FaceGrids -> All]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotRangePadding -> None]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotStyle -> RGBColor[1, 0, 0, 0.5]]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotStyle -> Directive[Blue, Opacity[0.6]]]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotStyle -> Directive[Red, Thick]]",
        "Plot3D[1*^12 + x + y, {x, 0, 1}, {y, 0, 1}]",
        "p = Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]",
        "RegionPlot3D[x^2 + y^2 + z^2 <= 1, {x, -1, 1}, {y, -1, 1}, {z, -1, 1}, Axes -> False]",
    ] {
        assert!(
            scene(statement).is_some(),
            "expected interactive scene for {statement}"
        );
    }
}

#[test]
fn center_relative_rebasing_handles_huge_offsets_and_narrow_spans() {
    let huge = scene("Plot3D[1*^12 + x + y, {x, 0, 1}, {y, 0, 1}]").expect("huge offset");
    let origin_z = huge["origin"][2].as_f64().unwrap();
    assert!((origin_z - 1e12).abs() < 10.0, "origin_z={origin_z}");
    let verts = decode_f32(huge["mesh"]["opaque"]["v"].as_str().unwrap());
    // Rebased local coordinates sit near [-1, 1], preserving full 24-bit mantissa precision!
    assert!(
        verts.iter().all(|v| v.abs() <= 2.0),
        "local coords should be normalized"
    );

    let narrow = scene(
        "ParametricPlot3D[{1*^6 + 1000 u + 0.03, v, Sin[2 Pi u]}, {u, 0, 1}, {v, 0, 1}, PlotRange -> {{1*^6, 1*^6 + 1}, {0, 1}, {-1, 1}}, BoxRatios -> {1, 1, 1}]",
    )
    .expect("narrow parametric view");
    assert!((narrow["origin"][0].as_f64().unwrap() - 1_000_000.5).abs() < 1e-6);
}

#[test]
fn pins_woxi_050_boxed_axes_and_box_ratios_semantics() {
    // Woxi 0.5.0: `Boxed -> False` hides only box edges. Axes stay visible.
    let unboxed = scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Boxed -> False]").unwrap();
    assert_eq!(unboxed["boxed"], json!(false));
    assert_eq!(unboxed["axes"], json!([true, true, true]));

    // Pin against Woxi's actual SVG: `Boxed -> False` still emits tick text elements.
    woxi::clear_state();
    woxi::set_dark_mode(false);
    let r = woxi::interpret_with_stdout(
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Boxed -> False]",
    )
    .unwrap();
    let svg = r.graphics.unwrap();
    assert!(
        svg.contains("<text"),
        "Woxi 0.5.0 Plot3D[Boxed->False] should keep axis tick labels"
    );

    // Woxi 0.5.0: Plot3D honors explicit BoxRatios (including scalar -> [s, s, s])
    let br =
        scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, BoxRatios -> {1, 2, 0.5}]").unwrap();
    assert_eq!(br["box"], json!([1, 2, 0.5]));
    let br_scalar = scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, BoxRatios -> 2]").unwrap();
    assert_eq!(br_scalar["box"], json!([2, 2, 2]));

    // Per-axis Axes -> {True, False, True}
    let ax = scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, Axes -> {True, False, True}]")
        .unwrap();
    assert_eq!(ax["axes"], json!([true, false, true]));
}

#[test]
fn pins_woxi_050_surface_colors_and_padding() {
    // Woxi 0.5.0 default Plot3D surface color is amber `rgb(225, 156, 36)` and multi-surface
    // uses SURFACE_COLORS `[amber, blue(94,129,181), ...]`.
    let single = scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]").unwrap();
    assert_eq!(
        single["mesh"]["opaque"]["u"],
        json!([225, 156, 36, 255]),
        "uniform amber color should compress to u:[225,156,36,255]"
    );
    assert!(single["mesh"]["opaque"]["c"].is_null());

    // Woxi 0.5.0 Plot3D pads default ranges by Scaled[0.02]: [-3, 3] -> [-3.125, 3.125].
    let x0 = single["ranges"][0][0].as_f64().unwrap();
    let x1 = single["ranges"][0][1].as_f64().unwrap();
    assert!(
        (x0 - (-3.125)).abs() < 1e-9 && (x1 - 3.125).abs() < 1e-9,
        "x=[{x0},{x1}]"
    );

    // Explicit PlotRangePadding -> None suppresses padding.
    let unpadded =
        scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotRangePadding -> None]").unwrap();
    assert_eq!(unpadded["ranges"][0], json!([-3, 3]));

    // ParametricPlot3D default padding is Scaled[0.05]. SphericalPlot3D is Scaled[0.0].
    let sph = scene("SphericalPlot3D[1, {t, 0, Pi}, {p, 0, 2 Pi}]").unwrap();
    let s0 = sph["ranges"][0][0].as_f64().unwrap();
    let s1 = sph["ranges"][0][1].as_f64().unwrap();
    assert!(
        (s0 - (-1.0)).abs() < 1e-3 && (s1 - 1.0).abs() < 1e-3,
        "SphericalPlot3D should use Scaled[0.0] padding: [{s0},{s1}]"
    );

    // Pin default light/dark theme colors against live Woxi SVGs.
    woxi::clear_state();
    woxi::set_dark_mode(false);
    let light_svg = woxi::interpret_with_stdout("Plot3D[x, {x, 0, 1}, {y, 0, 1}]")
        .unwrap()
        .graphics
        .unwrap();
    assert!(
        light_svg.contains("#ffffff") || light_svg.contains("rgb(255,255,255)"),
        "light bg changed in Woxi"
    );
    woxi::set_dark_mode(true);
    let dark_svg = woxi::interpret_with_stdout("Plot3D[x, {x, 0, 1}, {y, 0, 1}]")
        .unwrap()
        .graphics
        .unwrap();
    assert!(
        dark_svg.contains("#1a1a1a") || dark_svg.contains("rgb(26,26,26)"),
        "dark bg changed in Woxi"
    );
    woxi::set_dark_mode(false);
}

#[test]
fn pins_woxi_050_camera_labels_background_and_lighting() {
    let default = scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]").unwrap();
    let expected_dist = 2.0 * (1.3_f64 * 1.3 + 2.4_f64 * 2.4 + 2.0_f64 * 2.0).sqrt();
    assert!((default["camera"]["dist"].as_f64().unwrap() - expected_dist).abs() < 1e-12);

    let finite_vp =
        scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ViewPoint -> {0, 0, 3}]").unwrap();
    assert_eq!(finite_vp["camera"]["perspective"], json!(true));
    assert!(
        (finite_vp["camera"]["el"].as_f64().unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-12
    );
    assert!((finite_vp["camera"]["dist"].as_f64().unwrap() - 6.0).abs() < 1e-12);

    let top_inf =
        scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ViewPoint -> {0, 0, Infinity}]")
            .unwrap();
    assert_eq!(top_inf["camera"]["perspective"], json!(false));

    let labeled = scene(
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotLabel -> Sin[x] Cos[y], AxesLabel -> {x, \"y axis\", z^2}, Background -> LightBlue, FaceGrids -> All]",
    )
    .unwrap();
    assert!(labeled["labels"]["plot"]["ml"]
        .as_str()
        .unwrap()
        .contains("<math"));
    assert!(labeled["labels"]["axes"][0]["ml"]
        .as_str()
        .unwrap()
        .contains("<math"));
    assert_eq!(labeled["labels"]["axes"][1]["t"], json!("y axis"));
    assert!(labeled["labels"]["axes"][2]["ml"]
        .as_str()
        .unwrap()
        .contains("<msup>"));
    assert_eq!(labeled["theme"]["customBg"], json!(true));
    assert_eq!(labeled["faceGrids"], json!(true));
}

#[test]
fn transparent_surfaces_split_into_alpha_mesh_with_4arg_rgbcolor() {
    let s =
        scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, PlotStyle -> RGBColor[1, 0, 0, 0.5]]")
            .unwrap();
    assert!(s["mesh"]["opaque"].is_null());
    assert_eq!(mesh_part_faces(&s["mesh"]["alpha"]), 5000);
    assert_eq!(s["mesh"]["alpha"]["u"], json!([255, 0, 0, 128]));
}

#[test]
fn plot3d_boundary_and_mesh_style_match_woxi() {
    let default = scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]").unwrap();
    assert_eq!(face_count(&default), 5000);
    assert_eq!(segment_count(&default), 1900);

    let without =
        scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, BoundaryStyle -> None]").unwrap();
    assert_eq!(segment_count(&without), 1700);

    let no_mesh = scene(
        "ParametricPlot3D[{Cos[u] (2 + Cos[v]), Sin[u] (2 + Cos[v]), Sin[v]}, {u, 0, 2 Pi}, {v, 0, 2 Pi}, Mesh -> None]",
    )
    .unwrap();
    assert_eq!(segment_count(&no_mesh), 0);
}

#[test]
fn list_scoping_and_literal_vs_indexed_extraction_are_exact() {
    // Nested list directives must not leak color/opacity into sibling primitives!
    let expr = woxi::syntax::string_to_expr(
        "{{Red, Opacity[0.5], Polygon[{{0,0,0},{1,0,0},{0,1,0}}]}, Polygon[{{0,0,1},{1,0,1},{0,1,1}}]}",
    )
    .unwrap();
    let mut extract = Extract::new(false, false);
    assert!(extract.walk(&expr));
    assert_eq!(extract.tris.len(), 2);
    assert_eq!(extract.tris[0].colors[0], [255, 0, 0, 128]);
    assert_eq!(extract.tris[1].colors[0][3], 255); // opacity did not leak

    // Texture directive falls back cleanly
    let textured = woxi::syntax::string_to_expr(
        "GraphicsComplex[{{0,0,0},{1,0,0},{0,1,0}}, {Texture[\"t\"], Polygon[{1,2,3}]}]",
    )
    .unwrap();
    let mut ex2 = Extract::new(false, false);
    assert!(!ex2.walk(&textured));

    // Malformed line falls back cleanly
    let bad_line = woxi::syntax::string_to_expr(
        "GraphicsComplex[{{0,0,0},{1,0,0},{0,1,0}}, {Polygon[{1,2,3}], Line[{{1,2},{3,\"x\"}}]}]",
    )
    .unwrap();
    let mut ex3 = Extract::new(false, false);
    assert!(!ex3.walk(&bad_line));
}

#[test]
fn plot3d_resample_and_release_rewrite_domain_cleanly() {
    let initial = scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]").expect("Plot3D");
    let id = initial["id"].as_u64().expect("resample handle id");
    assert_eq!(initial["resample"], json!("domain2d"));

    // Pan well outside the initial [-3, 3]^2 domain to [4, 10] x [2, 8]
    let req = json!({
        "msg_type": "plot3d_resample",
        "content": {
            "handle": id,
            "ranges": [[4.0, 10.0], [2.0, 8.0], [-1.0, 1.0]]
        }
    });
    let reply_raw = handle_plot3d_request("plot3d_resample", &req).expect("handled");
    let reply: Value = serde_json::from_str(&reply_raw).unwrap();
    assert_eq!(reply["status"], json!("ok"), "{reply}");
    let content = &reply["content"];
    assert_eq!(content["coverage"][0], json!([4, 10]));
    assert_eq!(content["coverage"][1], json!([2, 8]));
    assert!((content["origin"][0].as_f64().unwrap() - 7.0).abs() < 1e-9);
    assert_eq!(mesh_part_faces(&content["mesh"]["opaque"]), 5000);

    // Release invalidates handle cleanly
    let rel = json!({ "msg_type": "plot3d_release", "content": { "handle": id } });
    let rel_reply: Value =
        serde_json::from_str(&handle_plot3d_request("plot3d_release", &rel).unwrap()).unwrap();
    assert_eq!(rel_reply["status"], json!("ok"));

    let after_raw = handle_plot3d_request("plot3d_resample", &req).unwrap();
    let after: Value = serde_json::from_str(&after_raw).unwrap();
    assert_eq!(after["status"], json!("error"));
    assert_eq!(after["ename"], json!("ExpiredHandle"));
}

#[test]
fn contour_plot3d_resamples_all_three_axes() {
    let initial = scene(
        "ContourPlot3D[x^2 + y^2 + z^2 == 1, {x, -1.2, 1.2}, {y, -1.2, 1.2}, {z, -1.2, 1.2}]",
    )
    .unwrap();
    let id = initial["id"].as_u64().expect("contour handle");
    assert_eq!(initial["resample"], json!("domain3d"));

    let req = json!({
        "msg_type": "plot3d_resample",
        "content": {
            "handle": id,
            "ranges": [[-1.5, 1.5], [-1.5, 1.5], [-1.5, 1.5]]
        }
    });
    let reply: Value =
        serde_json::from_str(&handle_plot3d_request("plot3d_resample", &req).unwrap()).unwrap();
    assert_eq!(reply["status"], json!("ok"), "{reply}");
    assert!(mesh_part_faces(&reply["content"]["mesh"]["opaque"]) > 0);
}

#[test]
fn non_resamplable_and_impure_calls_do_not_register_handles() {
    let mol = scene("MoleculePlot3D[\"caffeine\"]").unwrap();
    assert!(mol["id"].is_null());

    let impure = scene("Plot3D[RandomReal[] + Sin[x] Cos[y], {x, -2, 2}, {y, -2, 2}]").unwrap();
    assert!(
        impure["id"].is_null(),
        "RandomReal must not register resample handle"
    );
}

#[test]
fn scene_fingerprint_matches_fixture() {
    let scenes = [
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]",
        "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}, ColorFunction -> \"Rainbow\"]",
        "ParametricPlot3D[{Cos[u] (2 + Cos[v]), Sin[u] (2 + Cos[v]), Sin[v]}, {u, 0, 2 Pi}, {v, 0, 2 Pi}]",
        "ContourPlot3D[x^2 + y^2 + z^2 == 1, {x, -1.2, 1.2}, {y, -1.2, 1.2}, {z, -1.2, 1.2}]",
        "SphericalPlot3D[1 + 0.3 Sin[5 t] Sin[6 p], {t, 0, Pi}, {p, 0, 2 Pi}]",
        // Explicit primitives pin the instancing path and auto box ratios deterministically.
        // MoleculePlot3D's Woxi force-field coordinates are covered by
        // `gpu_instancing_handles_molecules_vectors_and_primitives` instead.
        "Graphics3D[{Red, Sphere[{0, 0, 0}, 1], Blue, Cuboid[{1, 1, 1}, {2, 2, 2}], Green, Cylinder[{{0, 0, 0}, {0, 0, 2}}, 0.2], Yellow, Cone[{{0, 0, 2}, {0, 0, 3}}, 0.4]}]",
    ];
    let mut actual = String::new();
    for statement in scenes {
        actual.push_str(statement);
        actual.push_str("\n  ");
        if let Some(v) = scene(statement) {
            let line = format!(
                "faces={} segments={} inst={}/{}/{}/{}/{} box={} axes={} boxed={} resample={}",
                face_count(&v),
                segment_count(&v),
                inst_count(&v, "spheres", 20),
                inst_count(&v, "cylinders", 32),
                inst_count(&v, "cones", 32),
                inst_count(&v, "cuboids", 28),
                inst_count(&v, "points", 20),
                v["box"],
                v["axes"],
                v["boxed"],
                v["resample"],
            );
            actual.push_str(&line);
        } else {
            actual.push_str("none");
        }
        actual.push('\n');
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/fixtures/scenes3d.txt"
    );
    if std::env::var("WOXI_UPDATE_FIXTURES").is_ok() {
        std::fs::write(path, &actual).expect("write scene fixture");
        return;
    }
    let expected = std::fs::read_to_string(path).expect("read scene fixture");
    assert_eq!(actual, expected, "scene fingerprints changed");
}

#[test]
fn custom_background_chooses_contrasting_ink() {
    woxi::set_dark_mode(true);
    let light_bg =
        scene("Plot3D[Sin[x] Cos[y], {x, -2, 2}, {y, -2, 2}, Background -> LightBlue]").unwrap();
    assert_eq!(light_bg["theme"]["customBg"], json!(true));
    assert!(
        light_bg["theme"]["label"][0].as_f64().unwrap() < 90.0,
        "light custom background in dark mode should use dark label ink: {}",
        light_bg["theme"]
    );

    woxi::set_dark_mode(false);
    let dark_bg =
        scene("Plot3D[Sin[x] Cos[y], {x, -2, 2}, {y, -2, 2}, Background -> Black]").unwrap();
    assert_eq!(dark_bg["theme"]["customBg"], json!(true));
    assert!(
        dark_bg["theme"]["label"][0].as_f64().unwrap() > 180.0,
        "dark custom background in light mode should use light label ink: {}",
        dark_bg["theme"]
    );
}

#[test]
fn initial_coverage_covers_padded_ranges_and_empty_contour_resample_succeeds() {
    let p = scene("Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]").unwrap();
    for axis in 0..2 {
        let r0 = p["ranges"][axis][0].as_f64().unwrap();
        let r1 = p["ranges"][axis][1].as_f64().unwrap();
        let c0 = p["coverage"][axis][0].as_f64().unwrap();
        let c1 = p["coverage"][axis][1].as_f64().unwrap();
        assert!(
            c0 <= r0 + 1e-9 && c1 >= r1 - 1e-9,
            "axis {axis}: cov=[{c0},{c1}] range=[{r0},{r1}]"
        );
    }

    let c = scene(
        "ContourPlot3D[x^2 + y^2 + z^2 == 1, {x, -1.2, 1.2}, {y, -1.2, 1.2}, {z, -1.2, 1.2}]",
    )
    .unwrap();
    let id = c["id"].as_u64().unwrap();
    let req = json!({
        "msg_type": "plot3d_resample",
        "content": {
            "handle": id,
            "ranges": [[5.0, 8.0], [5.0, 8.0], [5.0, 8.0]]
        }
    });
    let reply: Value =
        serde_json::from_str(&handle_plot3d_request("plot3d_resample", &req).unwrap()).unwrap();
    assert_eq!(
        reply["status"],
        json!("ok"),
        "empty region resample should succeed: {reply}"
    );
    assert!(reply["content"]["mesh"].is_null());
    assert_eq!(reply["content"]["coverage"][0], json!([5, 8]));
}

#[test]
fn a_2d_graphics_is_not_a_3d_scene() {
    assert!(scene("Plot[Sin[x], {x, 0, 1}]").is_none());
}

#[test]
fn scene3d_replay_handle_registers_resample_handles_without_packing() {
    woxi::clear_state();
    super::clear_3d_views();
    let stmt = "Plot3D[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]";
    woxi::interpret_with_stdout(&format!("{stmt};")).unwrap();
    let expr = woxi::get_last_output().unwrap();
    let id = scene3d_replay_handle(&expr, stmt)
        .flatten()
        .expect("resample handle");
    let req = json!({
        "msg_type": "plot3d_resample",
        "content": {"handle": id, "ranges": [[-4.0, 4.0], [-4.0, 4.0], [-1.0, 1.0]]}
    });
    let reply: Value =
        serde_json::from_str(&handle_plot3d_request("plot3d_resample", &req).unwrap()).unwrap();
    assert_eq!(reply["status"], json!("ok"), "{reply}");
    assert!(reply["content"]["mesh"].is_object(), "{reply}");

    // Non-resamplable 3D scenes still report Some(None) so replay descriptors stay aligned.
    woxi::interpret_with_stdout("MoleculePlot3D[\"caffeine\"];").unwrap();
    let mol = woxi::get_last_output().unwrap();
    assert_eq!(
        scene3d_replay_handle(&mol, "MoleculePlot3D[\"caffeine\"]"),
        Some(None)
    );
    // A 2D Plot is not a 3D scene.
    woxi::interpret_with_stdout("Plot[Sin[x], {x, -3, 3}];").unwrap();
    let plot2d = woxi::get_last_output().unwrap();
    assert_eq!(
        scene3d_replay_handle(&plot2d, "Plot[Sin[x], {x, -3, 3}]"),
        None
    );
}
