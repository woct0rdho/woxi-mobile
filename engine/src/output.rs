//! Output items: what one evaluated statement renders as, in Jupyter's output shapes.

use serde_json::{json, Map, Value};

use crate::warnings::FormattedWarning;

pub(crate) fn item(kind: &str, text: &str) -> String {
    text_item(kind, text, None)
}

pub(crate) fn text_item(kind: &str, text: &str, mathml: Option<&str>) -> String {
    let mut obj = Map::new();
    obj.insert("type".into(), json!(kind));
    obj.insert("text".into(), json!(text));
    if let Some(mathml) = mathml {
        obj.insert("mathml".into(), json!(mathml));
    }
    Value::Object(obj).to_string()
}

pub(crate) fn warning_item(warning: &FormattedWarning) -> String {
    json!({
        "type": "warning",
        "text": warning.text,
        "spans": warning.spans,
    })
    .to_string()
}

/// A `graphics` item: the markup, and optionally the interactive-view handle of a 2D plot
/// (the range its picture shows) and the samples a gesture draws the curve from. Either
/// may be absent: a re-sample brings samples for the picture already on screen. Embedded
/// audio (`MusicScore`'s play/stop buttons) travels with the picture.
pub(crate) fn graphics_item_with_plot(
    svg: Option<&str>,
    plot: Option<&str>,
    data: Option<&str>,
    audio: Option<&woxi::AudioOutput>,
) -> String {
    let cap = 32
        + svg.map_or(0, |s| s.len() + s.len() / 16 + 16)
        + plot.map_or(0, |s| s.len() + 12)
        + data.map_or(0, |s| s.len() + 12)
        + audio.map_or(0, |a| a.base64.len() + a.mime.len() + 32);
    let mut out = String::with_capacity(cap);
    out.push_str("{\"type\":\"graphics\"");
    if let Some(svg) = svg {
        out.push_str(",\"svg\":");
        out.push_str(&crate::json::json_str(svg));
    }
    if let Some(plot) = plot {
        out.push_str(",\"plot\":");
        out.push_str(plot);
    }
    if let Some(data) = data {
        out.push_str(",\"data\":");
        out.push_str(data);
    }
    if let Some(audio) = audio {
        out.push_str(",\"audio\":");
        out.push_str(&crate::json::json_str(&audio.base64));
        out.push_str(",\"mime\":");
        out.push_str(&crate::json::json_str(&audio.mime));
    }
    out.push('}');
    out
}

/// A playable sound item: base64 audio, its MIME type, and an optional file label. The
/// frontend turns it into an `<audio controls>` player. An empty `audio` still shows the
/// player chrome (for file-backed `Audio` whose bytes the host cannot read).
pub(crate) fn sound_item(audio: &woxi::AudioOutput) -> String {
    let mut obj = Map::new();
    obj.insert("type".into(), json!("sound"));
    obj.insert("audio".into(), json!(audio.base64));
    obj.insert("mime".into(), json!(audio.mime));
    if let Some(label) = &audio.label {
        obj.insert("label".into(), json!(label));
    }
    Value::Object(obj).to_string()
}

/// A `graphics` item for a 3D picture whose geometry is drawn by the client. The SVG is
/// deliberately absent: the scene is the picture, and the notebook keeps the scene.
pub(crate) fn graphics_item_with_plot3d(scene3d: &str) -> String {
    format!("{{\"type\":\"graphics\",\"plot3d\":{scene3d}}}")
}

/// Result text with the graphics placeholders removed (`-Graphics-` etc.).
pub(crate) fn residual_text(result: &str) -> String {
    result
        .replace("-Graphics-", "")
        .replace("-Graphics3D-", "")
        .replace("-Image-", "")
        .replace("-Sound-", "")
        .replace("-Audio-", "")
        .trim()
        .to_string()
}
