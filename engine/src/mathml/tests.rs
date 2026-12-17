use super::tokens::emit_leaf_token;
use super::{expr_to_mathml, math_container_to_mathml, Ctx};

fn ml(stmt: &str) -> String {
    let res = woxi::interpret_with_stdout(stmt).expect("eval");
    let expr = res.expr.expect("expr");
    expr_to_mathml(&expr).expect("mathml")
}

#[test]
fn emits_fraction_power_and_scripts() {
    let out = ml("1/2 + x^2");
    assert!(out.contains("<mfrac>"), "{out}");
    assert!(out.contains("<msup>"), "{out}");
    assert!(out.contains("<mi>x</mi>"), "{out}");
}

#[test]
fn keeps_greek_upright_and_latin_italic() {
    let out = ml("HoldForm[{a, α, B[n, k], Β[x, y], Pi}]");
    assert!(out.contains("<mi>a</mi>"), "{out}");
    assert!(
        out.contains("<mi class=\"wm-up\" mathvariant=\"normal\">α</mi>"),
        "{out}"
    );
    assert!(out.contains("<mi>B</mi>"), "{out}");
    assert!(
        out.contains("<mi class=\"wm-up\" mathvariant=\"normal\">Β</mi>"),
        "{out}"
    );
    assert!(
        out.contains("<mi class=\"wm-up\" mathvariant=\"normal\">π</mi>"),
        "{out}"
    );
}

#[test]
fn formats_subsuperscript_and_underoverscript_structurally() {
    assert!(ml("HoldForm[Subsuperscript[x, i, 2 n]]").contains("<msubsup>"));
    assert!(ml("HoldForm[Underoverscript[x, 2 a, 2 b]]").contains("<munderover>"));
}

#[test]
fn formats_precision_numbers_scientific_and_digit_grouping() {
    let sci = ml("1.23456*^8");
    assert!(sci.contains("1.23456"), "{sci}");
    assert!(sci.contains("\u{00D7}"), "{sci}");
    assert!(sci.contains("<mn>10</mn>"), "{sci}");
    let neg_sci = ml("1.5*^-8");
    assert!(
        neg_sci.contains("<mo form=\"prefix\" lspace=\"0\" rspace=\"0\">\u{2212}</mo><mn>8</mn>"),
        "{neg_sci}"
    );
    let big = ml("1234567890");
    assert!(big.contains("<mspace width=\"0.16em\"/>"), "{big}");
    let real = ml("1/3.0");
    assert!(real.contains("0.333333"), "{real}");
    assert!(!real.contains('`'), "{real}");
}

#[test]
fn mixed_thin_space_token_does_not_become_mn() {
    let mut out = String::new();
    emit_leaf_token("x\u{2009}2", Ctx::default(), &mut out).expect("token");
    assert!(out.contains("<mi>x</mi>"), "{out}");
    assert!(out.contains("<mn>2</mn>"), "{out}");
    assert!(!out.contains("<mn>x</mn>"), "{out}");

    let mut dots = String::new();
    emit_leaf_token("1.2.3", Ctx::default(), &mut dots).expect("token");
    assert!(!dots.contains("<mn>1.2.3</mn>"), "{dots}");
}

#[test]
fn handles_matrix_grid_table_framed_and_highlighted_containers() {
    let m = ml("MatrixForm[{{1/2, 2 x}, {Sqrt[3], -y^2}}]");
    assert!(m.contains("<mtable"), "{m}");
    assert!(m.contains("<mfrac>"), "{m}");
    assert!(m.contains("<msqrt>"), "{m}");

    let g = ml("Grid[{{\"A\", \"B\"}, {1, 2}}, Frame -> All, Alignment -> {Left, Right}, FrameStyle -> Blue]");
    assert!(g.contains("wm-grid-all"), "{g}");
    assert!(g.contains("class=\"wm-al\""), "{g}");
    assert!(g.contains("class=\"wm-ar\""), "{g}");
    assert!(g.contains("--wm-border:"), "{g}");

    let div = ml("Grid[{{1, 2}, {3, 4}}, Dividers -> Center, Background -> LightYellow]");
    assert!(div.contains("wm-grid-dividers"), "{div}");
    assert!(div.contains("color:#1b1b1b;"), "{div}");

    let f = ml("Framed[x + 1, Background -> Yellow, RoundingRadius -> 6, FrameMargins -> 8]");
    assert!(f.contains("wm-frame"), "{f}");
    assert!(f.contains("border-radius:6.0px;"), "{f}");
    assert!(f.contains("padding:8.0px;"), "{f}");
    assert!(f.contains("color:#1b1b1b;"), "{f}");

    let t = ml("TableForm[{{a, b}}, TableHeadings -> {{\"r1\"}, {\"c1\", \"c2\"}}]");
    assert!(t.contains("wm-table"), "{t}");

    let h = ml("{Series[Exp[x], {x, 0, 2}], Highlighted[x + 1]}");
    assert!(h.contains("wm-hl"), "{h}");

    let res = woxi::interpret_with_stdout("x + 1").expect("eval");
    assert!(math_container_to_mathml(&res.expr.unwrap()).is_none());
}

#[test]
fn normalizes_nested_style_form_and_display_form() {
    let sf = ml("HoldForm[1 + StyleForm[x, Red]]");
    assert!(sf.contains("color:rgb(229,57,53);"), "{sf}");
    let df = ml("DisplayForm[FractionBox[1, x^2 + 1]]");
    assert!(df.contains("<mfrac>"), "{df}");
    assert!(df.contains("<msup>"), "{df}");
}

#[test]
fn hyperlink_emits_safe_href_only() {
    let ok = ml("Hyperlink[\"Woxi\", \"https://example.com\"]");
    assert!(ok.contains("class=\"wm-link\""), "{ok}");
    assert!(ok.contains("href=\"https://example.com\""), "{ok}");
    let bad = ml("Hyperlink[\"Bad\", \"javascript:alert(1)\"]");
    assert!(!bad.contains("href="), "{bad}");
}

#[test]
fn auto_contrasts_bright_style_background() {
    let out = ml("Style[2 x, Background -> Yellow]");
    assert!(out.contains("color:#1b1b1b;"), "{out}");
    assert!(out.contains("padding:1px 4px;"), "{out}");
}

#[test]
fn skips_input_form_and_graphics() {
    for stmt in ["InputForm[1/2]", "FullForm[1/2]", "Graphics[Circle[]]"] {
        let res = woxi::interpret_with_stdout(stmt).expect("eval");
        if let Some(expr) = res.expr {
            assert!(expr_to_mathml(&expr).is_none(), "{stmt}");
        }
    }
}

#[test]
fn double_struck_constants_emit_solid_ds_class() {
    let out = ml("HoldForm[E^(I Pi) + 1 == 0]");
    assert!(out.contains("class=\"wm-ds\""), "{out}");
}

#[test]
fn respects_explicit_font_family_and_multiline_strings() {
    let out = ml("Style[\"hello sans\", FontFamily -> \"SansSerif\"]");
    assert!(out.contains("var(--woxi-ui)"), "{out}");
    let multi = ml("\"line 1\\n  indented\\n\\nline 4\"");
    assert!(multi.contains("wm-lines"), "{multi}");
    assert!(multi.contains("<mtext>line 1</mtext>"), "{multi}");
    assert!(multi.contains("<mtext>  indented</mtext>"), "{multi}");
    assert!(multi.contains("<mspace height="), "{multi}");
    assert!(multi.contains("<mtext>line 4</mtext>"), "{multi}");
}

#[test]
fn draws_overbar_underbar_and_stretchy_overbrace() {
    let ob = ml("HoldForm[OverBar[x + y]]");
    assert!(ob.contains("class=\"wm-overbar\""), "{ob}");
    let ub = ml("RawBoxes[UnderscriptBox[\"x\", \"_\"]]");
    assert!(ub.contains("class=\"wm-underbar\""), "{ub}");
    let brace = ml("RawBoxes[OverscriptBox[RowBox[{\"a\", \"+\", \"b\"}], \"⏞\"]]");
    assert!(brace.contains("stretchy=\"true\">⏞</mo>"), "{brace}");
}

#[test]
fn unwraps_form_and_style_wrappers_for_math_containers() {
    for stmt in [
        "TraditionalForm[{Binomial[n, k], MatrixForm[{{1, x/2}, {Sin[x], 0}}]}]",
        "Style[MatrixForm[{{1, 2}, {3, 4}}], Red]",
        "HoldForm[MatrixForm[{{a, b}}]]",
    ] {
        let res = woxi::interpret_with_stdout(stmt).expect("eval");
        let expr = res.expr.expect("expr");
        let out = math_container_to_mathml(&expr).unwrap_or_else(|| panic!("no mathml for {stmt}"));
        assert!(out.contains("<mtable"), "{stmt}: {out}");
    }
}

#[test]
fn pairs_bars_context_sensitively_and_leaves_alternatives_unpaired() {
    let paired = ml(
        "RawBoxes[RowBox[{\"|\", FractionBox[\"a\", \"b\"], \"|\", \"+\", \"‖\", \"v\", \"‖\"}]]",
    );
    assert!(
        paired.contains("<mrow><mo form=\"prefix\" stretchy=\"true\" symmetric=\"true\" lspace=\"0\" rspace=\"0.04em\">|</mo><mfrac>"),
        "{paired}"
    );
    assert!(
        paired.contains("<mo lspace=\"0.22em\" rspace=\"0.22em\">+</mo>"),
        "{paired}"
    );
    assert!(
        paired.contains("<mrow><mo form=\"prefix\" stretchy=\"true\" symmetric=\"true\" lspace=\"0\" rspace=\"0.04em\">‖</mo><mi>v</mi><mo form=\"postfix\" stretchy=\"true\" symmetric=\"true\" lspace=\"0.04em\" rspace=\"0\">‖</mo></mrow>"),
        "{paired}"
    );

    let nested = ml("RawBoxes[RowBox[{\"|\", \"|\", \"a\", \"|\", \"-\", \"b\", \"|\"}]]");
    assert_eq!(
        nested.matches("form=\"prefix\" stretchy=\"true\"").count(),
        2,
        "{nested}"
    );
    assert_eq!(
        nested.matches("form=\"postfix\" stretchy=\"true\"").count(),
        2,
        "{nested}"
    );

    let alt = ml("HoldForm[a | b | c]");
    assert!(!alt.contains("stretchy=\"true\""), "{alt}");
    assert!(alt.contains("stretchy=\"false\""), "{alt}");
}

#[test]
fn formats_base_form_with_subscript_and_omits_subscript_for_base_10() {
    let hex = ml("BaseForm[255, 16]");
    assert_eq!(
        hex,
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"block\"><msub><mrow><mn>ff</mn></mrow><mrow><mn>16</mn></mrow></msub></math>"
    );
    let bin = ml("BaseForm[42, 2]");
    assert!(bin.contains("<mn>101010</mn>"), "{bin}");
    assert!(bin.contains("<mn>2</mn>"), "{bin}");
    let neg = ml("BaseForm[-255, 16]");
    assert!(
        neg.contains("<mo form=\"prefix\" lspace=\"0\" rspace=\"0\">\u{2212}</mo><msub><mrow><mn>ff</mn></mrow><mrow><mn>16</mn></mrow></msub>"),
        "{neg}"
    );
    let dec = ml("BaseForm[42, 10]");
    assert!(dec.contains("<mn>42</mn>"), "{dec}");
    assert!(!dec.contains("<msub>"), "{dec}");
    let big = ml("BaseForm[2^128 - 1, 16]");
    assert!(
        big.contains("<mn>ffffffffffffffffffffffffffffffff</mn>"),
        "{big}"
    );
    let real = ml("BaseForm[0.25, 2]");
    assert!(real.contains("<mn>0.01</mn>"), "{real}");
    let list = ml("{BaseForm[10, 16], BaseForm[5, 2]}");
    assert!(
        list.contains("<mn>a</mn>") && list.contains("<mn>101</mn>"),
        "{list}"
    );
}
