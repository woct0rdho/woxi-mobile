use crate::json::{json_array, json_number, json_object, json_str};

use super::{AXIS_ALIGNED_SLACK, TICK_MATCH_SHARE};

/// One segment of the picture: a value line or fixed partial-frame edge.
/// - `'a'`: axis line (ticks hang off it, or the single unframed axis when `Ticks -> None`).
/// - `'g'`: grid line (moves with data).
/// - `'f'`: fixed partial-frame edge (stays pinned to the frame rectangle).
#[derive(Clone)]
pub(super) struct Segment {
    pub(super) x1: f64,
    pub(super) y1: f64,
    pub(super) x2: f64,
    pub(super) y2: f64,
    pub(super) width: f64,
    pub(super) color: String,
    pub(super) dashes: Option<Vec<f64>>,
    pub(super) kind: char,
    /// An axis line's origin, in drawing space: 0 (or the user's `AxesOrigin`). The client clamps
    /// it to the rail while outside the view. For `'g'`, `None` derives the value from position.
    /// For `'f'`, encodes which frame side (`0.0` = low edge left/top, `1.0` = high edge
    /// right/bottom).
    pub(super) value: Option<f64>,
}

impl Segment {
    pub(super) fn horizontal(&self) -> bool {
        (self.y1 - self.y2).abs() <= AXIS_ALIGNED_SLACK
    }

    pub(super) fn vertical(&self) -> bool {
        (self.x1 - self.x2).abs() <= AXIS_ALIGNED_SLACK
    }
}

/// One inline styled run inside a `<text>` line (e.g. `10` followed by superscript `4` from
/// `10<tspan baseline-shift="super" font-size="70%">4</tspan>`).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextRun {
    pub(super) text: String,
    /// `'n'` normal, `'u'` superscript, `'d'` subscript.
    pub(super) shift: char,
    /// Font-size multiplier relative to the parent line's `size`.
    pub(super) scale: f64,
    pub(super) italic: bool,
    pub(super) bold: bool,
    pub(super) color: Option<String>,
    /// Extra horizontal shift in user units before this run.
    pub(super) dx: f64,
}

pub(super) fn is_plain_runs(runs: &[TextRun], parent_italic: bool, parent_bold: bool) -> bool {
    runs.iter().all(|run| {
        run.shift == 'n'
            && (run.scale - 1.0).abs() < 1e-6
            && run.italic == parent_italic
            && run.bold == parent_bold
            && run.color.is_none()
            && run.dx == 0.0
    })
}

fn runs_json(runs: &[TextRun]) -> Option<String> {
    if runs.is_empty() {
        return None;
    }
    Some(json_array(runs.iter().map(|run| {
        json_object(&[
            ("t", Some(json_str(&run.text))),
            (
                "sh",
                (run.shift != 'n').then(|| json_str(&run.shift.to_string())),
            ),
            (
                "sc",
                ((run.scale - 1.0).abs() >= 1e-6).then(|| json_number(run.scale)),
            ),
            ("i", run.italic.then(|| "true".to_string())),
            ("b", run.bold.then(|| "true".to_string())),
            ("c", run.color.as_deref().map(json_str)),
            ("dx", (run.dx != 0.0).then(|| json_number(run.dx))),
        ])
    })))
}

/// One tick: it carries a value on `axis`, spans `base..tip` across that axis in user units, sits
/// at `at` along its own axis, and may have the label the renderer printed for it, as an offset
/// from the base point.
#[derive(Clone)]
pub(super) struct Tick {
    pub(super) axis: char,
    pub(super) value: f64,
    pub(super) at: f64,
    pub(super) base: f64,
    pub(super) tip: f64,
    /// `a` when the tick hangs off an axis line and `f` when it sits on a frame edge.
    pub(super) kind: char,
    /// The frame edge an `f` tick sits on (`l`, `r`, `t`, `b`). `None` for an axis tick.
    pub(super) side: Option<char>,
    pub(super) color: String,
    pub(super) width: f64,
    pub(super) label: Option<Label>,
}

#[derive(Clone)]
pub(super) struct Label {
    pub(super) text: String,
    /// Non-empty only when the label contains inline styled runs (e.g. log superscripts).
    pub(super) runs: Vec<TextRun>,
    pub(super) dx: f64,
    pub(super) dy: f64,
    pub(super) anchor: String,
    pub(super) size: f64,
    pub(super) color: String,
}

/// One text the renderer placed: its own baseline point (or center when `mathml` is `Some`),
/// optional inline styled runs, optional MathML markup, and rotation about `(cx, cy)`.
#[derive(Clone)]
pub(super) struct Text {
    pub(super) text: String,
    pub(super) runs: Vec<TextRun>,
    pub(super) mathml: Option<String>,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) anchor: String,
    pub(super) size: f64,
    pub(super) color: String,
    pub(super) italic: bool,
    pub(super) bold: bool,
    pub(super) opacity: f64,
    /// Degrees clockwise about `(cx, cy)`, in the picture's y-down space.
    pub(super) rotation: f64,
    pub(super) cx: f64,
    pub(super) cy: f64,
}

impl Text {
    pub(super) fn rotated(&self) -> bool {
        self.rotation != 0.0
    }

    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty() && self.runs.is_empty() && self.mathml.is_none()
    }
}

/// The decimal places every label on `axis` uses, when they are all plain decimal numbers.
/// `None` for a custom label, an exponent/superscript run, or an axis with no label.
pub(super) fn label_decimals(scene: &Scene, axis: char) -> Option<usize> {
    let mut places: Option<usize> = None;
    let mut seen = false;
    for tick in &scene.ticks {
        if tick.axis != axis {
            continue;
        }
        let Some(label) = &tick.label else {
            continue;
        };
        if !label.runs.is_empty() {
            return None;
        }
        let text = label.text.trim();
        if text.is_empty() {
            continue;
        }
        let body = text.strip_prefix('-').unwrap_or(text);
        let mut dots = 0;
        let mut digits = 0;
        for ch in body.chars() {
            if ch == '.' {
                dots += 1;
            } else if ch.is_ascii_digit() {
                digits += 1;
            } else {
                return None;
            }
        }
        if digits == 0 || dots > 1 {
            return None;
        }
        let here = body.split('.').nth(1).map_or(0, |part| part.len());
        places = Some(places.map_or(here, |current| current.max(here)));
        seen = true;
    }
    seen.then_some(places.unwrap_or(0))
}

/// The text a view printing `places` decimals would give this tick value. A logarithmic axis's
/// tick value is a decade. The label is its data value.
pub(super) fn label_text(value: f64, places: usize, logarithmic: bool) -> Option<String> {
    let value = if logarithmic {
        10f64.powf(value)
    } else {
        value
    };
    if !value.is_finite() {
        return None;
    }
    let value = if value == 0.0 { 0.0 } else { value };
    Some(format!("{:.1$}", value, places))
}

/// One picture as the client draws it, before it becomes JSON.
pub(crate) struct Scene {
    pub(super) view_box: [f64; 4],
    pub(super) frame: [f64; 4],
    pub(super) data: [f64; 4],
    pub(super) background: String,
    pub(super) style: Option<(String, f64)>,
    pub(super) lines: Vec<Segment>,
    pub(super) ticks: Vec<Tick>,
    pub(super) texts: Vec<Text>,
    /// Whether each axis (`[x, y]`) uses Woxi's automatic ticks, so the client can synthesize
    /// ticks locally at 60 fps during pan/zoom without a round trip.
    pub(super) auto_ticks: [bool; 2],
    /// Whether the rendered picture's background is dark (used for instant dark <-> light re-theming).
    pub(super) dark: bool,
    /// The drawing-space -> user mapping the values in `lines` are recovered with.
    pub(super) ax: f64,
    pub(super) bx: f64,
    pub(super) ay: f64,
    pub(super) by: f64,
}

impl Scene {
    /// The scene as the client reads it.
    pub(crate) fn json(&self) -> String {
        let lines: Vec<String> = self
            .lines
            .iter()
            .map(|segment| {
                let (axis, value) = if segment.horizontal() {
                    (
                        'y',
                        segment
                            .value
                            .unwrap_or_else(|| (segment.y1 - self.by) / self.ay),
                    )
                } else {
                    (
                        'x',
                        segment
                            .value
                            .unwrap_or_else(|| (segment.x1 - self.bx) / self.ax),
                    )
                };
                let mut axis_buf = [0u8; 4];
                let mut kind_buf = [0u8; 4];
                json_object(&[
                    ("o", Some(json_str(axis.encode_utf8(&mut axis_buf)))),
                    ("v", Some(json_number(value))),
                    ("c", Some(json_str(&segment.color))),
                    ("w", Some(json_number(segment.width))),
                    ("k", Some(json_str(segment.kind.encode_utf8(&mut kind_buf)))),
                    (
                        "d",
                        segment
                            .dashes
                            .as_ref()
                            .map(|dashes| json_array(dashes.iter().copied().map(json_number))),
                    ),
                ])
            })
            .collect();
        let ticks: Vec<String> = self
            .ticks
            .iter()
            .map(|tick| {
                let label = tick.label.as_ref().map(|label| {
                    json_object(&[
                        ("t", Some(json_str(&label.text))),
                        ("u", runs_json(&label.runs)),
                        ("dx", Some(json_number(label.dx))),
                        ("dy", Some(json_number(label.dy))),
                        ("a", Some(json_str(&label.anchor))),
                        ("s", Some(json_number(label.size))),
                        ("c", Some(json_str(&label.color))),
                    ])
                });
                let mut axis_buf = [0u8; 4];
                let mut kind_buf = [0u8; 4];
                let mut side_buf = [0u8; 4];
                json_object(&[
                    ("o", Some(json_str(tick.axis.encode_utf8(&mut axis_buf)))),
                    ("v", Some(json_number(tick.value))),
                    ("at", Some(json_number(tick.at))),
                    ("b", Some(json_number(tick.base))),
                    ("e", Some(json_number(tick.tip))),
                    ("k", Some(json_str(tick.kind.encode_utf8(&mut kind_buf)))),
                    (
                        "s",
                        tick.side
                            .map(|side| json_str(side.encode_utf8(&mut side_buf))),
                    ),
                    ("c", Some(json_str(&tick.color))),
                    ("w", Some(json_number(tick.width))),
                    ("l", label),
                ])
            })
            .collect();
        let texts: Vec<String> = self
            .texts
            .iter()
            .map(|text| {
                json_object(&[
                    ("t", Some(json_str(&text.text))),
                    ("u", runs_json(&text.runs)),
                    ("ml", text.mathml.as_deref().map(json_str)),
                    ("x", Some(json_number(text.x))),
                    ("y", Some(json_number(text.y))),
                    ("a", Some(json_str(&text.anchor))),
                    ("s", Some(json_number(text.size))),
                    ("c", Some(json_str(&text.color))),
                    ("i", text.italic.then(|| "true".to_string())),
                    ("b", text.bold.then(|| "true".to_string())),
                    ("o", (text.opacity < 1.0).then(|| json_number(text.opacity))),
                    (
                        "r",
                        text.rotated().then(|| {
                            json_object(&[
                                ("a", Some(json_number(text.rotation))),
                                ("x", Some(json_number(text.cx))),
                                ("y", Some(json_number(text.cy))),
                            ])
                        }),
                    ),
                ])
            })
            .collect();
        json_object(&[
            (
                "box",
                Some(json_array(self.view_box.iter().copied().map(json_number))),
            ),
            (
                "frame",
                Some(json_array(self.frame.iter().copied().map(json_number))),
            ),
            (
                "rect",
                Some(json_array(self.data.iter().copied().map(json_number))),
            ),
            ("bg", Some(json_str(&self.background))),
            (
                "fs",
                self.style.as_ref().map(|(color, width)| {
                    json_object(&[
                        ("c", Some(json_str(color))),
                        ("w", Some(json_number(*width))),
                    ])
                }),
            ),
            ("lines", Some(json_array(lines))),
            ("ticks", Some(json_array(ticks))),
            ("texts", Some(json_array(texts))),
            (
                "at",
                Some(format!("[{},{}]", self.auto_ticks[0], self.auto_ticks[1])),
            ),
            ("dark", Some(self.dark.to_string())),
        ])
    }

    /// Whether a gesture frame needs a second padded `Show` render to pre-fetch ticks just
    /// outside the view: only when at least one axis line uses custom (non-automatic) ticks.
    pub(crate) fn needs_ahead_ticks(&self) -> bool {
        self.lines.iter().any(|line| {
            line.kind == 'a'
                && ((line.horizontal() && !self.auto_ticks[0])
                    || (line.vertical() && !self.auto_ticks[1]))
        })
    }

    /// Adds axis ticks `other` has and this scene does not, by axis and value, rescaling tick
    /// mark lengths and label offsets from `other`'s viewBox width into `self`'s.
    pub(crate) fn absorb_ticks(&mut self, other: &Scene, logs: (bool, bool)) {
        let span = |slope: f64, lo: f64, hi: f64| {
            if slope == 0.0 || !slope.is_finite() {
                0.0
            } else {
                ((hi - lo) / slope).abs()
            }
        };
        let tolerances = (
            span(self.ax, self.data[0], self.data[2]) * TICK_MATCH_SHARE,
            span(self.ay, self.data[1], self.data[3]) * TICK_MATCH_SHARE,
        );
        let scale = if other.view_box[2] > 0.0 && self.view_box[2] > 0.0 {
            self.view_box[2] / other.view_box[2]
        } else {
            1.0
        };
        let x_axis_y = self
            .lines
            .iter()
            .find(|line| line.kind == 'a' && line.horizontal())
            .map(|line| line.y1);
        let y_axis_x = self
            .lines
            .iter()
            .find(|line| line.kind == 'a' && line.vertical())
            .map(|line| line.x1);
        let decimals = (label_decimals(self, 'x'), label_decimals(self, 'y'));
        for tick in &other.ticks {
            if tick.kind != 'a' || tick.side.is_some() {
                continue;
            }
            let (tolerance, axis_pos) = if tick.axis == 'x' {
                (tolerances.0, x_axis_y)
            } else {
                (tolerances.1, y_axis_x)
            };
            let Some(base) = axis_pos else {
                continue;
            };
            let known = self
                .ticks
                .iter()
                .any(|mine| mine.axis == tick.axis && (mine.value - tick.value).abs() <= tolerance);
            if known {
                continue;
            }
            let mut tick = tick.clone();
            tick.tip = base + (tick.tip - tick.base) * scale;
            tick.base = base;
            tick.width *= scale;
            if let Some(label) = &mut tick.label {
                label.dx *= scale;
                label.dy *= scale;
                label.size *= scale;
                let places = if tick.axis == 'x' {
                    decimals.0
                } else {
                    decimals.1
                };
                let expected = places.and_then(|places| {
                    label_text(
                        tick.value,
                        places,
                        if tick.axis == 'x' { logs.0 } else { logs.1 },
                    )
                });
                if expected.as_deref() != Some(label.text.trim()) || !label.runs.is_empty() {
                    tick.label = None;
                }
            }
            self.ticks.push(tick);
        }
    }
}
