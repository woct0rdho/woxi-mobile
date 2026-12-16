use crate::assist::complete::{
    clear_usage, rank_band, remember_notebook_usage, remember_usage, was_used, RANKS,
};
use crate::assist::query_request;

fn reset() {
    woxi::clear_state();
}

fn query(msg_type: &str, content: &str) -> String {
    query_request(&format!(
        "{{\"msg_type\":\"{msg_type}\",\"content\":{content}}}"
    ))
}

fn completion(code: &str, cursor: usize) -> String {
    query(
        "complete_request",
        &format!("{{\"code\":{code:?},\"cursor_pos\":{cursor}}}"),
    )
}

/// A request from inside the options region of a call, as the frontend sends it: the
/// call's head and the options it already names.
fn completion_in_options(code: &str, cursor: usize, head: &str, used: &[&str]) -> String {
    let used: Vec<String> = used.iter().map(|name| format!("{name:?}")).collect();
    query(
        "complete_request",
        &format!(
            "{{\"code\":{code:?},\"cursor_pos\":{cursor},\"context_head\":{head:?},\"context_used\":[{}]}}",
            used.join(",")
        ),
    )
}

/// The notebook's used-name set outlives a request by design, so a test that
/// counts names has to start from a clean notebook.
fn reset_used() {
    clear_usage();
}

#[test]
fn the_frequency_table_matches_the_registry() {
    // A handful of anchors from Woxi's own ordering, so a stale copy is noticed.
    assert_eq!(RANKS.get("List"), Some(&1));
    assert_eq!(RANKS.get("Plot"), Some(&21));
    assert_eq!(RANKS.get("Sin"), Some(&22));
    assert!(RANKS.len() > 5000, "{} ranked names", RANKS.len());
    // Unranked names sort after every ranked one, and the prior separates names
    // that the tiers cannot (`pts` means `PlotPoints` before `PetersenGraph`).
    assert_eq!(rank_band("VectorLess"), None);
    assert!(rank_band("PlotPoints") < rank_band("PetersenGraph"));
}

#[test]
fn format_request_normalizes_spacing() {
    let reply = query("format_request", "{\"codes\":[\"a=1+2\",\"\"]}");
    assert!(reply.contains("\"status\":\"ok\""), "{reply}");
    assert!(reply.contains("\"a = 1 + 2\""), "{reply}");
    // An empty entry stays empty.
    assert!(reply.contains("[\"a = 1 + 2\",\"\"]"), "{reply}");
}

#[test]
fn completion_reports_arity_so_a_leaf_call_is_not_wrapped() {
    reset_used();
    // The client decides between "wraps its argument" and "takes no argument" from
    // this, so it must agree with the registry.
    let reply = completion("Sin", 3);
    assert!(reply.contains("\"arity\":[1,1]"), "{reply}");
    let reply = completion("NotebookD", 9);
    assert!(reply.contains("\"arity\":[0,0]"), "{reply}");
}

#[test]
fn completion_prefers_frequent_names() {
    reset_used();
    // `pts` abbreviates several names. The registry's frequency order picks the
    // plotting one, which is what the user meant.
    let reply = completion("pts", 3);
    assert!(reply.contains("\"matches\":[\"PlotPoints\""), "{reply}");
    // `ListPlay` and `ListPlot` both answer `ListP`. `ListPlot` is fundamental.
    let reply = completion("ListP", 5);
    assert!(reply.contains("\"matches\":[\"ListPlot\""), "{reply}");
    // An unranked name is still offered for a short query, at the end.
    let reply = completion("Vec", 3);
    let vector_plot = reply.find("\"VectorPlot\"").expect("VectorPlot");
    let vector_less = reply.find("\"VectorLess\"").expect("VectorLess");
    assert!(vector_plot < vector_less, "{reply}");
}

#[test]
fn completion_hides_rare_names_until_the_query_is_specific() {
    reset_used();
    // `RangeFilter` sits deep in the tail: three letters are not specific enough.
    let reply = completion("Ran", 3);
    assert!(reply.contains("\"Range\""), "{reply}");
    assert!(!reply.contains("\"RangeFilter\""), "{reply}");
    // Four are, and so is abbreviating both of its words.
    let reply = completion("Rang", 4);
    assert!(reply.contains("\"RangeFilter\""), "{reply}");
    let reply = completion("RngFlt", 6);
    assert!(reply.contains("\"RangeFilter\""), "{reply}");
    // A name the notebook already uses is matched at any length.
    remember_usage("RangeFilter[1, 2]");
    let reply = completion("Rng", 3);
    assert!(reply.contains("\"RangeFilter\""), "{reply}");
}

#[test]
fn completion_ranks_prefix_before_subsequence() {
    reset_used();
    let reply = completion("Plo", 3);
    assert!(reply.contains("\"status\":\"ok\""), "{reply}");
    // The prefix matches come first and in alphabetical order.
    let plot = reply.find("\"Plot\"").expect("Plot");
    let plot_points = reply.find("\"PlotPoints\"").expect("PlotPoints");
    assert!(plot < plot_points, "{reply}");
    // Camel-case initials reach a name the prefix cannot.
    let reply = completion("PP", 2);
    assert!(reply.contains("\"PlotPoints\""), "{reply}");
    // A subsequence still matches, after the prefix matches, as long as it starts
    // the name.
    let reply = completion("PltRange", 8);
    assert!(reply.contains("\"PlotRange\""), "{reply}");
    let reply = completion("lt", 2);
    assert!(!reply.contains("\"Plot\""), "{reply}");
}

#[test]
fn completion_finds_a_word_from_the_middle() {
    reset_used();
    // A complete word in the middle of a CamelCase name.
    let reply = completion("Range", 5);
    assert!(reply.contains("\"PlotRange\""), "{reply}");
    // The exact name still comes first.
    assert!(reply.contains("\"matches\":[\"Range\""), "{reply}");
    // Abbreviations that skip letters but start words.
    let reply = completion("Rng", 3);
    assert!(reply.contains("\"PlotRange\""), "{reply}");
    let reply = completion("pts", 3);
    assert!(reply.contains("\"PlotPoints\""), "{reply}");
    // The weak tier is a fallback: when the sharper tiers have answers it stays out
    // of the list, which is what keeps it quiet.
    let reply = completion("Pl", 2);
    assert!(!reply.contains("\"ParametricPlot\""), "{reply}");
    // A word abbreviation beats a mid-word fragment: `lot` reads `Locator`'s word
    // before it reads the middle of `Plot`.
    let reply = completion("lot", 3);
    assert!(reply.contains("\"Locator\""), "{reply}");
    // A fragment that is not a word start, and does not abbreviate words, is the
    // last resort: `otran` still reaches `PlotRange`.
    let reply = completion("otran", 5);
    assert!(reply.contains("\"PlotRange\""), "{reply}");
}

#[test]
fn completion_ranks_the_options_of_the_typed_call_first() {
    reset_used();
    // `Fr` in Plot's options region: Plot's own options come before an unrelated symbol
    // of the same tier (`Framed`), which is the point of the context.
    let code = "Plot[Sin[x], {x, -5, 5}, Fr";
    let reply = completion_in_options(code, code.len(), "Plot", &[]);
    let frame_label = reply.find("\"FrameLabel\"").expect("FrameLabel");
    let framed = reply.find("\"Framed\"").expect("Framed");
    assert!(frame_label < framed, "{reply}");
    // The same prefix outside a call has no reason to put FrameLabel first.
    let plain = completion("Fr", 2);
    assert!(plain.contains("\"FrameLabel\""), "{plain}");
}

#[test]
fn completion_demotes_an_option_the_call_already_names() {
    reset_used();
    // `Frame` is a Plot option and the call already sets it: the options still missing
    // (`FrameLabel`) come first, and `Frame` still comes before a non-option.
    let code = "Plot[Sin[x], {x, -5, 5}, Frame -> True, Fra";
    let reply = completion_in_options(code, code.len(), "Plot", &["Frame"]);
    let frame_label = reply.find("\"FrameLabel\"").expect("FrameLabel");
    let frame = reply.find("\"Frame\"").expect("Frame");
    let framed = reply.find("\"Framed\"").expect("Framed");
    assert!(frame_label < frame, "{reply}");
    assert!(frame < framed, "{reply}");
}

#[test]
fn completion_marks_option_symbols_and_the_calls_options() {
    reset_used();
    // `Axes` is an option symbol: a chip must insert `Axes`, not `Axes[]`.
    let reply = completion("Axe", 3);
    assert!(
        reply.contains("\"option\":true,\"callOption\":false"),
        "{reply}"
    );
    // In Plot's options region it is also one of Plot's options: the chip adds `->`.
    let code = "Plot[Sin[x], {x, -5, 5}, Axe";
    let reply = completion_in_options(code, code.len(), "Plot", &[]);
    assert!(
        reply.contains("\"option\":true,\"callOption\":true"),
        "{reply}"
    );
    // A function that is not an option is neither.
    let reply = completion("Sin", 3);
    assert!(
        reply.contains("\"option\":false,\"callOption\":false"),
        "{reply}"
    );
}

#[test]
fn completion_reports_the_span_to_replace() {
    let reply = completion("Sin[Plo", 7);
    assert!(reply.contains("\"cursor_start\":4"), "{reply}");
    assert!(reply.contains("\"cursor_end\":7"), "{reply}");
    // Outside a name the span is empty, so accepting inserts at the caret.
    let reply = completion("Sin[", 4);
    assert!(reply.contains("\"cursor_start\":4"), "{reply}");
    assert!(reply.contains("\"cursor_end\":4"), "{reply}");
}

#[test]
fn completion_offers_session_symbols_first() {
    reset();
    reset_used();
    let _ = woxi::interpret("myGadget[t_] := t^2");
    let reply = completion("myGad", 6);
    assert!(reply.contains("\"matches\":[\"myGadget\""), "{reply}");
    assert!(reply.contains("\"type\":\"variable\""), "{reply}");
}

#[test]
fn inspect_reports_options_without_touching_history() {
    reset();
    let _ = woxi::interpret("41 + 1");
    let before = woxi::get_last_output().map(|expr| format!("{expr:?}"));
    let reply = query(
        "inspect_request",
        "{\"code\":\"Plot[Sin[x], {x, 0, 1}]\",\"cursor_pos\":2}",
    );
    assert!(reply.contains("\"found\":true"), "{reply}");
    assert!(reply.contains("\"name\":\"Plot\""), "{reply}");
    assert!(reply.contains("\"PlotRange\""), "{reply}");
    // A delayed option default must be listed too.
    assert!(reply.contains("\"PlotTheme\""), "{reply}");
    // Attributes and the four-state status come from the interpreter.
    assert!(reply.contains("\"HoldAll\""), "{reply}");
    assert!(reply.contains("\"status\":\"implemented\""), "{reply}");
    assert!(reply.contains("plotting"), "{reply}");
    let after = woxi::get_last_output().map(|expr| format!("{expr:?}"));
    assert_eq!(before, after, "inspect must not record Out[] history");
    // A name that is only known to Wolfram is reported as unsupported.
    let reply = query(
        "inspect_request",
        "{\"code\":\"PacletInstall\",\"cursor_pos\":5}",
    );
    assert!(
        reply.contains("\"status\":\"not_planned\"")
            || reply.contains("\"status\":\"not_implemented\""),
        "{reply}"
    );
}

#[test]
fn inspect_distinguishes_builtins_from_user_symbols() {
    reset();
    let reply = query(
        "inspect_request",
        "{\"code\":\"ZzzUndefinedSymbol\",\"cursor_pos\":5}",
    );
    assert!(reply.contains("\"found\":false"), "{reply}");
    let _ = woxi::interpret("myUserSymbol = 1");
    let reply = query(
        "inspect_request",
        "{\"code\":\"myUserSymbol\",\"cursor_pos\":5}",
    );
    assert!(reply.contains("\"found\":false"), "{reply}");
    assert!(reply.contains("\"name\":\"myUserSymbol\""), "{reply}");
}

#[test]
fn is_complete_separates_incomplete_from_invalid() {
    for code in [
        "Plot[x, {x, 0, 1",
        "Table[i, {i, 1, ",
        "Sin[1] +",
        "(1 +",
        "\"abc",
        "(* note",
    ] {
        let reply = query("is_complete_request", &format!("{{\"code\":{code:?}}}"));
        assert!(reply.contains("\"incomplete\""), "{code}: {reply}");
    }
    for code in ["1 + * 2", "Sin[1]]", "a = )"] {
        let reply = query("is_complete_request", &format!("{{\"code\":{code:?}}}"));
        assert!(reply.contains("\"invalid\""), "{code}: {reply}");
    }
    for code in [
        "Sin[1]",
        "Plot[Sin[x], {x, -2 Pi, 2 Pi}]",
        "Plot[x, {x, 0, 1}]",
        "a = 1;",
    ] {
        let reply = query("is_complete_request", &format!("{{\"code\":{code:?}}}"));
        assert!(reply.contains("\"complete\""), "{code}: {reply}");
    }
    // Brackets inside a string or a comment do not count.
    let reply = query("is_complete_request", "{\"code\":\"\\\"([\\\"\"}");
    assert!(reply.contains("\"complete\""), "{reply}");
}

#[test]
fn catalog_and_unknown_queries() {
    let reply = query("catalog_request", "{}");
    assert!(reply.contains("\"total\":"), "{reply}");
    assert!(reply.contains("\"version\":"), "{reply}");
    let reply = query("complete_dance", "{}");
    assert!(reply.contains("UnknownMessage"), "{reply}");
}

#[test]
fn completion_converts_javascript_offsets_after_non_ascii_text() {
    reset_used();
    // `θS`: the caret after S is UTF-16 offset 2 but UTF-8 byte offset 3.
    // The reply's cursor span is back in JavaScript units.
    let reply = completion("θS", 2);
    assert!(reply.contains("\"cursor_start\":1"), "{reply}");
    assert!(reply.contains("\"cursor_end\":2"), "{reply}");
    assert!(reply.contains("\"Sin\""), "{reply}");
}

#[test]
fn definitions_convert_byte_ranges_after_non_ascii_text() {
    reset_used();
    let reply = query("definitions_request", "{\"codes\":[\"θ; f[x_] := x\"]}");
    // The name starts at byte 4 but UTF-16 unit 3. `full` ends at byte 14 / unit 13.
    assert!(reply.contains("\"name\":\"f\""), "{reply}");
    assert!(reply.contains("\"start\":3,\"end\":4"), "{reply}");
    assert!(reply.contains("\"full\":[3,13]"), "{reply}");
}

#[test]
fn diagnostics_convert_fix_ranges_after_non_ascii_text() {
    reset_used();
    let reply = query("diagnostics_request", "{\"code\":\"θ; Plott[x]\"}");
    assert!(reply.contains("\"code\":\"spelling\""), "{reply}");
    // `Plott` starts at byte 4 but UTF-16 unit 3. Its end is unit 8.
    assert!(reply.contains("\"start\":3,\"end\":8"), "{reply}");
    assert!(reply.contains("\"insert\":\"Plot\""), "{reply}");
}

#[test]
fn diagnostics_flag_a_misspelling_with_a_fix() {
    let reply = query(
        "diagnostics_request",
        "{\"code\":\"Plott[Sin[x], {x, 0, 1}]\"}",
    );
    assert!(reply.contains("\"code\":\"spelling\""), "{reply}");
    assert!(reply.contains("\"fix\""), "{reply}");
    assert!(reply.contains("\"insert\":\"Plot\""), "{reply}");
}

#[test]
fn diagnostics_stay_quiet_while_typing() {
    let reply = query(
        "diagnostics_request",
        "{\"code\":\"Plot[Sin[x], {x, 0, 1\"}",
    );
    assert!(reply.contains("\"status\":\"incomplete\""), "{reply}");
    assert!(reply.contains("\"items\":[]"), "{reply}");
}

#[test]
fn syntax_errors_have_short_messages_and_token_ranges() {
    for (code, message, range) in [
        ("[1, 2]", "Missing function name before `[`", "[0,1]"),
        ("1 + * 2", "Unexpected `*` after `+`", "[4,5]"),
        ("x ]", "Unmatched `]`", "[2,3]"),
        ("f[1)", "Expected `]` before `)`", "[3,4]"),
        ("a == = b", "Unexpected `=` after `==`", "[5,6]"),
        ("θ; [1, 2]", "Missing function name before `[`", "[3,4]"),
    ] {
        let reply = query("diagnostics_request", &format!("{{\"code\":{code:?}}}"));
        assert!(reply.contains("\"code\":\"syntax\""), "{code}: {reply}");
        assert!(reply.contains(message), "{code}: {reply}");
        assert!(
            reply.contains(&format!("\"range\":{range}")),
            "{code}: {reply}"
        );
        assert!(!reply.contains("Syntax error here"), "{code}: {reply}");
        assert!(!reply.contains("SpanNoLhsSep"), "{code}: {reply}");
    }
}

#[test]
fn diagnostics_report_multiple_issues_in_one_expression() {
    let reply = query(
        "diagnostics_request",
        "{\"code\":\"Sin[] + Cos[1, 2] + Plott[x] + WeatherData[]\"}",
    );
    assert_eq!(reply.matches("\"code\":\"arity\"").count(), 2, "{reply}");
    assert!(reply.contains("`Sin` expects 1 argument, got 0"), "{reply}");
    assert!(reply.contains("`Cos` expects 1 argument, got 2"), "{reply}");
    assert!(reply.contains("\"code\":\"spelling\""), "{reply}");
    assert!(
        reply.contains("`Plott` is not a known symbol; did you mean `Plot`?"),
        "{reply}"
    );
    assert!(reply.contains("\"code\":\"unsupported\""), "{reply}");
    assert!(reply.contains("`WeatherData`"), "{reply}");
    // Issues are ordered by their position in the entry.
    let sin_at = reply.find("`Sin` expects").unwrap();
    let cos_at = reply.find("`Cos` expects").unwrap();
    let plott_at = reply.find("`Plott` is not").unwrap();
    let weather_at = reply.find("`WeatherData`").unwrap();
    assert!(
        sin_at < cos_at && cos_at < plott_at && plott_at < weather_at,
        "{reply}"
    );
}

#[test]
fn prototypes_come_from_the_generated_docs_data() {
    let reply = query("prototypes_request", "{}");
    assert!(reply.contains("\"heads\":{"), "{reply}");
    assert!(!reply.contains("\"gallery\""), "{reply}");
    assert!(reply.contains("\"Table\""), "{reply}");
    assert!(
        reply.contains("\"text\":\"{i, min, max, step}\""),
        "{reply}"
    );
    assert!(reply.contains("\"repeat\":true"), "{reply}");
    assert!(reply.contains("\"text\":\"{x, min, max}\""), "{reply}");
    assert!(reply.contains("\"Plot[Sin[x], {x, 0, Pi}]\""), "{reply}");
}

#[test]
fn inspect_carries_doc_forms_and_examples_with_an_arity_fallback() {
    let reply = query("inspect_request", "{\"code\":\"Table\",\"cursor_pos\":2}");
    assert!(reply.contains("\"forms\":["), "{reply}");
    assert!(reply.contains("\"text\":\"{i, max}\""), "{reply}");
    assert!(reply.contains("\"examples\":[\"Table[x, 3]\""), "{reply}");
    assert!(reply.contains("\"documentation\":[{"), "{reply}");
    assert!(reply.contains("\"Multi-dimensional\""), "{reply}");
    // `Do` has a docs page whose example is not output-validated (Print lines), so no
    // docs form. The engine's declared arity still supplies a generic form, with no
    // invented examples.
    let reply = query("inspect_request", "{\"code\":\"Do\",\"cursor_pos\":1}");
    assert!(reply.contains("\"forms\":["), "{reply}");
    assert!(reply.contains("\"arg1\""), "{reply}");
    assert!(reply.contains("\"examples\":[]"), "{reply}");
}

#[test]
fn definitions_carry_parameters() {
    let reply = query(
        "definitions_request",
        "{\"codes\":[\"f[x_, y_] := x^2 + y\",\"g = 3\"]}",
    );
    assert!(reply.contains("\"name\":\"f\""), "{reply}");
    assert!(reply.contains("\"params\":[\"x\",\"y\"]"), "{reply}");
    assert!(reply.contains("\"name\":\"g\""), "{reply}");
    // `start`/`end` are the name itself (the go-to-definition target), `full` the
    // whole assignment.
    assert!(reply.contains("\"start\":0,\"end\":1"), "{reply}");
    assert!(reply.contains("\"full\":[0,20]"), "{reply}");
}

#[test]
fn definitions_find_patterns_in_compound_expressions() {
    let reply = query(
        "definitions_request",
        "{\"codes\":[\"f[x_ + y_] := x + y\"]}",
    );
    assert!(reply.contains("\"params\":[\"x\",\"y\"]"), "{reply}");
}

#[test]
fn is_complete_understands_associations() {
    let reply = query("is_complete_request", "{\"code\":\"<|a -> 1\"}");
    assert!(reply.contains("\"status\":\"incomplete\""), "{reply}");
    let reply = query("is_complete_request", "{\"code\":\"<|a -> 1|>\"}");
    assert!(reply.contains("\"status\":\"complete\""), "{reply}");
}

#[test]
fn clearing_the_session_forgets_the_used_vocabulary() {
    reset_used();
    remember_usage("Sin[x]");
    assert!(was_used("Sin"));
    clear_usage();
    assert!(!was_used("Sin"));
}

#[test]
fn notebook_usage_follows_the_current_text() {
    reset_used();
    remember_notebook_usage("{\"notebook_codes\":[\"Sin[x]\",\"\"]}");
    assert!(was_used("Sin"));
    remember_notebook_usage("{\"notebook_codes\":[\"Cos[x]\",\"Sin[x]\"]}");
    assert!(was_used("Cos"));
    assert!(was_used("Sin"));
    // Removing Sin from the notebook removes its ranking boost again.
    remember_notebook_usage("{\"notebook_codes\":[\"Cos[x]\"]}");
    assert!(!was_used("Sin"));
    assert!(was_used("Cos"));
    // Emptying the notebook clears the vocabulary even when every entry is an empty string.
    remember_notebook_usage("{\"notebook_codes\":[\"\"]}");
    assert!(!was_used("Cos"));
}

#[test]
fn completion_keeps_long_session_names_reachable() {
    reset();
    reset_used();
    // A long user-defined function has no registry band and would be caught by the
    // rare-name gate if session symbols were treated like the registry's tail.
    let name = "myVeryLongSessionFunction";
    let _ = woxi::interpret(&format!("{name}[t_] := t"));
    let reply = completion("myV", 3);
    assert!(reply.contains(name), "{reply}");
}

#[test]
fn completion_prefers_a_short_name_inside_the_same_band() {
    reset_used();
    // `Integer` and `IntegerQ` are prefix matches in the same frequency band. The
    // shorter name wins. `Integrate` is in a better band and still comes first.
    let reply = completion("Int", 3);
    let integer = reply.find("\"Integer\"").expect("Integer");
    let integer_q = reply.find("\"IntegerQ\"").expect("IntegerQ");
    assert!(integer < integer_q, "{reply}");
}

#[test]
fn catalog_reports_the_interpreter_version() {
    let reply = query("catalog_request", "{}");
    assert!(reply.contains("\"version\":\"0.5.0\""), "{reply}");
    assert!(reply.contains("\"total\":"), "{reply}");
}

#[test]
fn value_symbols_are_marked_for_the_client() {
    reset_used();
    // `Red` evaluates to a color and `Dashed` to a dashing directive: accepting one must
    // insert the bare name, not `Red[]`. Symbolic constants (`Pi`, `Full`) and the
    // style token `TraditionalForm` carry the same flag.
    for name in ["Red", "Dashed", "Thick", "Pi", "Full", "TraditionalForm"] {
        let reply = completion(name, name.len());
        assert!(reply.contains("\"value\":true"), "{name}: {reply}");
    }
    // A real callable head is not a value.
    let reply = completion("Sin", 3);
    assert!(reply.contains("\"value\":false"), "{reply}");
}

#[test]
fn pure_functions_are_complete_and_get_diagnostics() {
    reset_used();
    // `&` is postfix Function, not a trailing infix operator waiting for an operand.
    let reply = query("diagnostics_request", "{\"code\":\"#^2 &\"}");
    assert!(reply.contains("\"status\":\"complete\""), "{reply}");
    let reply = query("diagnostics_request", "{\"code\":\"Plott[#] &\"}");
    assert!(reply.contains("\"code\":\"spelling\""), "{reply}");
}

#[test]
fn calls_outside_the_declared_arity_are_flagged() {
    reset_used();
    let reply = query("diagnostics_request", "{\"code\":\"Sin[]\"}");
    assert!(reply.contains("\"code\":\"arity\""), "{reply}");
    assert!(reply.contains("`Sin` expects 1 argument, got 0"), "{reply}");
    assert!(reply.contains("\"range\":[0,3]"), "{reply}");
    let reply = query("diagnostics_request", "{\"code\":\"Sin[x, y]\"}");
    assert!(reply.contains("\"code\":\"arity\""), "{reply}");
    assert!(reply.contains("`Sin` expects 1 argument, got 2"), "{reply}");
    let reply = query("diagnostics_request", "{\"code\":\"Sin[x]\"}");
    assert!(!reply.contains("\"code\":\"arity\""), "{reply}");
    // A positional rule (`x -> x0`) is still an argument, not an option of `Limit`.
    let reply = query(
        "diagnostics_request",
        "{\"code\":\"Limit[Sin[x]/x, x -> 0]\"}",
    );
    assert!(!reply.contains("\"code\":\"arity\""), "{reply}");
    // An option rule (`Frame -> True`) does not count as a positional argument.
    let reply = query(
        "diagnostics_request",
        "{\"code\":\"Plot[Sin[x], {x, -5, 5}, Frame -> True]\"}",
    );
    assert!(!reply.contains("\"code\":\"arity\""), "{reply}");
    // An unfinished call is still quiet.
    let reply = query("diagnostics_request", "{\"code\":\"Sin[\"}");
    assert!(reply.contains("\"status\":\"incomplete\""), "{reply}");
}

#[test]
fn diagnostics_carry_ranges_for_navigation() {
    reset_used();
    let reply = query("diagnostics_request", "{\"code\":\"θ; Plott[x]\"}");
    assert!(reply.contains("\"code\":\"spelling\""), "{reply}");
    assert!(reply.contains("\"range\":[3,8]"), "{reply}");
}

#[test]
fn a_session_symbol_shadows_its_builtin_instead_of_duplicating() {
    reset();
    reset_used();
    let _ = woxi::interpret("Unprotect[SolarTime]; SolarTime = 1");
    let reply = completion("SolarTi", 7);
    assert!(reply.contains("\"matches\":[\"SolarTime\"]"), "{reply}");
    assert!(!reply.contains("\"SolarTime\",\"SolarTime\""), "{reply}");
}

#[test]
fn two_letter_abbreviations_do_not_flood_the_list() {
    reset_used();
    // `si` is a prefix query (`Sin`, `Simplify`, ...), not an abbreviation of every word
    // that starts with S and contains an i later (`StringJoin`).
    let reply = completion("si", 2);
    assert!(reply.contains("\"Sin\""), "{reply}");
    assert!(!reply.contains("\"StringJoin\""), "{reply}");
    // `Pl` is a prefix query. It must not reach `ArrayPlot` through its second word.
    let reply = completion("Pl", 2);
    assert!(reply.contains("\"Plot\""), "{reply}");
    assert!(!reply.contains("\"ArrayPlot\""), "{reply}");
    // Two-letter CamelCase initials keep working.
    let reply = completion("PP", 2);
    assert!(reply.contains("\"PlotPoints\""), "{reply}");
}

#[test]
fn an_operator_before_an_auto_closed_bracket_is_unfinished() {
    for code in [
        "Plot[Sin[x], {x, -5, 5}, Frame -> ]",
        "(1 + )",
        "Sin[x +]",
        "Plot[Sin[x], {x, -5, 5}, Frame -> , ]",
        "<|a -> |>",
    ] {
        let reply = query("is_complete_request", &format!("{{\"code\":{code:?}}}"));
        assert!(reply.contains("\"incomplete\""), "{code}: {reply}");
    }
    // Empty brackets and an empty argument stay complete.
    for code in ["Sin[]", "f[x, ]"] {
        let reply = query("is_complete_request", &format!("{{\"code\":{code:?}}}"));
        assert!(!reply.contains("\"incomplete\""), "{code}: {reply}");
    }
}

#[test]
fn an_under_filled_call_containing_the_caret_is_not_warned() {
    reset_used();
    // A function key inserts `Sin[]` with the caret between the brackets: while the
    // caret is still inside the call, a missing argument is unfinished input.
    let reply = query(
        "diagnostics_request",
        "{\"code\":\"Sin[]\",\"cursor_pos\":4}",
    );
    assert!(!reply.contains("\"code\":\"arity\""), "{reply}");
    // Moving out of the call (or no cursor: the end of the text) is finished input.
    let reply = query(
        "diagnostics_request",
        "{\"code\":\"Sin[]\",\"cursor_pos\":5}",
    );
    assert!(reply.contains("\"code\":\"arity\""), "{reply}");
    let reply = query("diagnostics_request", "{\"code\":\"Sin[]\"}");
    assert!(reply.contains("\"code\":\"arity\""), "{reply}");
    // `Plot[Sin[x]]` while typing the first argument: the range is still to come.
    let reply = query(
        "diagnostics_request",
        "{\"code\":\"Plot[Sin[x]]\",\"cursor_pos\":10}",
    );
    assert!(!reply.contains("\"code\":\"arity\""), "{reply}");
    // A rule with no value yet is unfinished, not a syntax error.
    let reply = query(
        "diagnostics_request",
        "{\"code\":\"Plot[Sin[x], {x, -5, 5}, Frame -> ]\",\"cursor_pos\":34}",
    );
    assert!(reply.contains("\"status\":\"incomplete\""), "{reply}");
    assert!(!reply.contains("\"code\":\"syntax\""), "{reply}");
}

#[test]
fn definitions_are_cached_per_entry() {
    reset_used();
    let first = query(
        "definitions_request",
        "{\"codes\":[\"f[x_] := x\",\"g[y_] := y\"]}",
    );
    assert!(first.contains("\"name\":\"f\""), "{first}");
    assert!(first.contains("\"name\":\"g\""), "{first}");
    // A second call reuses the cached rows. Editing one entry updates that entry.
    let again = query(
        "definitions_request",
        "{\"codes\":[\"f[x_] := x\",\"g[y_] := y\"]}",
    );
    assert_eq!(first, again);
    let changed = query(
        "definitions_request",
        "{\"codes\":[\"f[x_] := x\",\"h[z_] := z\"]}",
    );
    assert!(changed.contains("\"name\":\"f\""), "{changed}");
    assert!(changed.contains("\"name\":\"h\""), "{changed}");
    assert!(!changed.contains("\"name\":\"g\""), "{changed}");
    // Inserting an entry shifts indexes. Hashes detect the shift instead of serving a
    // stale row for the shifted index.
    let shifted = query(
        "definitions_request",
        "{\"codes\":[\"\",\"f[x_] := x\",\"h[z_] := z\"]}",
    );
    assert!(shifted.contains("\"entries\":[[],"), "{shifted}");
    assert!(shifted.contains("\"name\":\"f\""), "{shifted}");
    assert!(shifted.contains("\"name\":\"h\""), "{shifted}");
}
