//! Android JNI wrapper around the Woxi Wolfram Language interpreter.
//!
//! The wrapper exposes the notebook interface the frontend needs, because the helpers
//! that turn interpreter output into these JSON items are internal to Woxi:
//! - `evaluateAll(input)`  -> JSON array of output items
//! - `evaluateManipulate(body, bindingsJson)` -> JSON `{mathml,text}|{svg}|{text}`
//! - `plotRequest(json)` -> JSON reply, see below
//! - `queryRequest(json)` -> JSON reply for typing help, see below
//! - `clear()`, `setDarkMode(enabled)`
//!
//! Item JSON shape, so the notebook frontend can render every kind of output with
//! one code path. It corresponds to Jupyter's output messages: `print` and `warning`
//! are `stream`, `text` is `execute_result`, `graphics` and `manipulate` are
//! `display_data`, `error` is `error`.
//!
//! ```json
//! [{"type":"text","text":"x^3/3","mathml":"<math ...>"},
//!  {"type":"graphics","svg":"<svg ...>","plot":{"id":3,"x":[-6.28,6.28],"y":[-1,1]}},
//!  {"type":"graphics","plot3d":{"camera":{...},"vertices":"...","indices":"..."}},
//!  {"type":"print","text":"..."},
//!  {"type":"warning","text":"...","spans":[["g","Head::tag:"],["t"," ..."]]},
//!  {"type":"error","text":"..."},
//!  {"type":"manipulate","body":"...","controls":[...],"initial":{"svg":"..."}}]
//! ```
//!
//! A 2D plot carries a `plot` field: a handle for the rendered graphic, like a
//! Jupyter `display_id`, the range it shows (`x`/`y`), where that range sits in the
//! picture's own user units (`u`, fitted from the curves, for the pictures evaluated at
//! their range - a two-axis plot), the range its samples cover (`d`/`dy`), and what it
//! can do - `s` says it can be re-sampled (`plot_refine`, rewriting its iterators) and
//! `dn` that it samples a fixed parameter domain and can only be redrawn with more points
//! (`plot_densify`). `data` carries those samples for a canvas: a grid, and per series a
//! color, a width and base64 `u16` pairs. A two-axis plot reports its points mirrored in
//! y and `plot_layer` undoes that, so the points are always in the picture's own data
//! coordinates. Re-evaluating the entry produces a fresh handle, i.e. the original view.
//!
//! A 3D plot carries a `plot3d` field instead of an SVG: its data-space vertices,
//! triangle indices, face colors, line segments and per-endpoint line colors, camera,
//! current `PlotRange` view, sampled coverage and card size are a scene the client draws
//! at display rate (`engine/src/scene3d`). The client owns the camera and data-view
//! gestures. No plot request is made for a rotate, pan or uniform zoom while the view
//! stays inside the scene's gesture bounds.
//!
//! Plot interactions use one request/reply pair per message, in the shape of a
//! Jupyter message (a `msg_type`, a `content` object, and a reply that reports
//! `status` with `ename`/`evalue` on failure):
//!
//! ```json
//! {"msg_type":"plot_view","content":{"handle":3,"x":[-1,1],"y":[-1,1],"aspect":0.618}}
//! {"msg_type":"plot_view_reply","status":"ok","content":{"type":"graphics",...}}
//! {"msg_type":"plot_refine_reply","status":"ok","content":{"type":"graphics","plot":{...},"data":{...}}}
//! {"msg_type":"plot_view_reply","status":"error","ename":"ExpiredHandle","evalue":"..."}
//! ```
//!
//! `plot_release` frees a handle when the frontend no longer shows that plot, so a deleted
//! cell does not keep its data. Plots beyond the cap are evicted least-recently-used.
//!
//! Typing help uses the same envelope, with the names from the Jupyter messaging
//! spec (`complete_request`, `inspect_request`, `is_complete_request`) so the frontend
//! could later talk to a real kernel unchanged:
//!
//! ```json
//! {"msg_type":"complete_request","content":{"code":"Plo","cursor_pos":3,"limit":24,"notebook_codes":["Plo"]}}
//! {"msg_type":"complete_reply","status":"ok","content":{
//!   "matches":["Plot","Plot3D"],"cursor_start":0,"cursor_end":3,
//!   "metadata":{"_jupyter_types_experimental":[{"text":"Plot",...}],
//!               "_woxi":[{"status":"implemented","category":"plotting","arity":[1,2],"option":false,"callOption":false,"value":false}]}}}
//! ```
//!
//! `catalog_request` is a Woxi extension (Jupyter has no message for the whole
//! namespace). It only reports the number of symbols and the version they came from. None of these messages execute the
//! entry they are asked about, and none of them touch `%` history.
//!
//! All evaluation happens in the calling thread. The Kotlin side keeps a single-threaded executor so interpreter
//! state stays consistent, with views served before background re-sampling.

mod assist;
mod eval;
mod expr_opts;
mod json;
mod manipulate;
mod mathml;
mod output;
mod plot;
mod scene3d;
mod svg;
// Link-time `--wrap` multiplexer for Android's 128-key `PTHREAD_KEYS_MAX` cap. Compiled on host
// too so its `#[cfg(test)]` suite runs under `cargo test --lib`.
#[cfg(any(target_os = "android", test))]
mod tls;
mod warnings;

use jni::errors::LogErrorAndDefault;
use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jstring};
use jni::{Env, EnvUnowned};

use crate::assist::query_request;
use crate::eval::{evaluate_all, evaluate_manipulate, replay_statements};
use crate::json::{field_text, parse_request};
use crate::plot::{clear_plot_views, plot_request};
use crate::scene3d::{clear_3d_views, handle_plot3d_request};

// JNI entry points
//
// `jni` 0.22 hands a native method an `EnvUnowned`, which is FFI safe. The usable
// `Env` only exists inside `with_env`. Failures (a JNI error or a Rust panic) are
// resolved through `LogErrorAndDefault`, which logs and returns the default value -
// a null `jstring` here - so nothing unwinds into the JVM.

pub(crate) fn read_string(env: &Env, value: &JString) -> jni::errors::Result<String> {
    value.mutf8_chars(env).map(|chars| chars.to_string())
}

pub(crate) fn write_string(env: &mut Env, text: &str) -> jni::errors::Result<jstring> {
    env.new_string(text).map(|output| output.into_raw())
}

/// Runs `f` with the usable environment, turning a JNI error or a panic into the
/// default return value.
pub(crate) fn with_env<'frame, T: Default>(
    mut unowned: EnvUnowned<'frame>,
    f: impl FnOnce(&mut Env<'frame>) -> jni::errors::Result<T>,
) -> T {
    unowned.with_env(f).resolve::<LogErrorAndDefault>()
}

pub(crate) fn with_string_or<'frame, F>(
    unowned: EnvUnowned<'frame>,
    input: JString<'frame>,
    panic_json: &'static str,
    f: F,
) -> jstring
where
    F: FnOnce(&str) -> String + std::panic::UnwindSafe,
{
    with_env(unowned, |env| {
        let text = read_string(env, &input)?;
        // A Rust panic must not take the app down. Report it in the caller's expected JSON shape.
        let result = match std::panic::catch_unwind(|| f(&text)) {
            Ok(value) => value,
            Err(_) => panic_json.to_string(),
        };
        write_string(env, &result)
    })
}

pub(crate) fn with_string<'frame, F>(
    unowned: EnvUnowned<'frame>,
    input: JString<'frame>,
    f: F,
) -> jstring
where
    F: FnOnce(&str) -> String + std::panic::UnwindSafe,
{
    with_string_or(unowned, input, "{\"error\":\"interpreter panicked\"}", f)
}

#[no_mangle]
pub extern "system" fn Java_com_woctordho_woximobile_NativeEngine_evaluateAll<'frame>(
    unowned: EnvUnowned<'frame>,
    _class: JClass<'frame>,
    input: JString<'frame>,
) -> jstring {
    with_string_or(
        unowned,
        input,
        "[{\"type\":\"error\",\"text\":\"interpreter panicked\"}]",
        |text| {
            let result = evaluate_all(text);
            // `Options[f] = ...` can arrive in this entry. Do not let a cached option name
            // set outlive the evaluation that defined it.
            crate::assist::complete::clear_option_cache();
            result
        },
    )
}

#[no_mangle]
pub extern "system" fn Java_com_woctordho_woximobile_NativeEngine_evaluateManipulate<'frame>(
    unowned: EnvUnowned<'frame>,
    _class: JClass<'frame>,
    body: JString<'frame>,
    bindings: JString<'frame>,
) -> jstring {
    with_env(unowned, |env| {
        let body_text = read_string(env, &body)?;
        let bindings_text = read_string(env, &bindings)?;
        let result =
            match std::panic::catch_unwind(|| evaluate_manipulate(&body_text, &bindings_text)) {
                Ok(value) => value,
                Err(_) => "{\"text\":\"interpreter panicked\"}".to_string(),
            };
        // A Manipulate body can define `Options[f]` too. The option-name cache must not
        // outlive that evaluation.
        crate::assist::complete::clear_option_cache();
        write_string(env, &result)
    })
}

fn dispatch_plot_request(request_json: &str) -> String {
    let parsed = parse_request(request_json);
    if let Some(msg_type) = field_text(&parsed, "msg_type") {
        if let Some(reply) = handle_plot3d_request(&msg_type, &parsed) {
            return reply;
        }
    }
    plot_request(request_json)
}

#[no_mangle]
pub extern "system" fn Java_com_woctordho_woximobile_NativeEngine_replay<'frame>(
    unowned: EnvUnowned<'frame>,
    _class: JClass<'frame>,
    input: JString<'frame>,
) -> jstring {
    with_string_or(unowned, input, "[]", |text| {
        let result = replay_statements(text);
        crate::assist::complete::clear_option_cache();
        result
    })
}

#[no_mangle]
pub extern "system" fn Java_com_woctordho_woximobile_NativeEngine_plotRequest<'frame>(
    unowned: EnvUnowned<'frame>,
    _class: JClass<'frame>,
    request: JString<'frame>,
) -> jstring {
    with_string(unowned, request, dispatch_plot_request)
}

#[no_mangle]
pub extern "system" fn Java_com_woctordho_woximobile_NativeEngine_queryRequest<'frame>(
    unowned: EnvUnowned<'frame>,
    _class: JClass<'frame>,
    request: JString<'frame>,
) -> jstring {
    with_string(unowned, request, query_request)
}

#[no_mangle]
pub extern "system" fn Java_com_woctordho_woximobile_NativeEngine_clear<'frame>(
    _unowned: EnvUnowned<'frame>,
    _class: JClass<'frame>,
) {
    let _ = std::panic::catch_unwind(clear_plot_views);
    let _ = std::panic::catch_unwind(clear_3d_views);
    let _ = std::panic::catch_unwind(woxi::clear_state);
    let _ = std::panic::catch_unwind(crate::assist::complete::clear_usage);
}

#[no_mangle]
pub extern "system" fn Java_com_woctordho_woximobile_NativeEngine_setDarkMode<'frame>(
    _unowned: EnvUnowned<'frame>,
    _class: JClass<'frame>,
    enabled: jboolean,
) {
    // `jboolean` is a plain `bool` since jni 0.22 (it was a `u8` before).
    let _ = std::panic::catch_unwind(move || woxi::set_dark_mode(enabled));
}
