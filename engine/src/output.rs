//! Output items: what one evaluated statement renders as, in Jupyter's output shapes.

use crate::json::json_escape;

pub(crate) fn item(kind: &str, text: &str, svg: Option<&str>) -> String {
    match svg {
        Some(svg) => format!(
            "{{\"type\":\"{}\",\"text\":\"{}\",\"svg\":\"{}\"}}",
            kind,
            json_escape(text),
            json_escape(svg)
        ),
        None => format!(
            "{{\"type\":\"{}\",\"text\":\"{}\"}}",
            kind,
            json_escape(text)
        ),
    }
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
    let mut out = String::from("{\"type\":\"graphics\"");
    if let Some(svg) = svg {
        out.push_str(",\"svg\":\"");
        out.push_str(&json_escape(svg));
        out.push('"');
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
        out.push_str(",\"audio\":\"");
        out.push_str(&json_escape(&audio.base64));
        out.push_str("\",\"mime\":\"");
        out.push_str(&json_escape(&audio.mime));
        out.push('"');
    }
    out.push('}');
    out
}

/// A playable sound item: base64 audio, its MIME type, and an optional file label. The
/// frontend turns it into an `<audio controls>` player. An empty `audio` still shows the
/// player chrome (for file-backed `Audio` whose bytes the host cannot read).
pub(crate) fn sound_item(audio: &woxi::AudioOutput) -> String {
    let mut fields = vec![
        "\"type\":\"sound\"".to_string(),
        format!("\"audio\":\"{}\"", json_escape(&audio.base64)),
        format!("\"mime\":\"{}\"", json_escape(&audio.mime)),
    ];
    if let Some(label) = &audio.label {
        fields.push(format!("\"label\":\"{}\"", json_escape(label)));
    }
    format!("{{{}}}", fields.join(","))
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
