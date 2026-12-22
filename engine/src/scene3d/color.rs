//! Colors, themes, and Woxi 0.5.0 lighting presets for 3D scenes.

use woxi::syntax::Expr;

use crate::expr_opts::eval_real;
use crate::json::{json_array, json_number, json_object};

/// Woxi 0.5.0's `lighting3d::Lighting::plot_theme` 10-surface palette, quantized to 8-bit sRGB.
/// Pinned against live Woxi output in `scene3d::tests`.
pub(super) const SURFACE_COLORS: [[u8; 3]; 10] = [
    [225, 156, 36],  // [0.880722, 0.611041, 0.142051]
    [94, 129, 181],  // [0.368417, 0.506779, 0.709798]
    [143, 176, 50],  // [0.560181, 0.691569, 0.194885]
    [235, 98, 53],   // [0.922526, 0.385626, 0.209179]
    [135, 120, 179], // [0.528488, 0.470624, 0.701351]
    [197, 110, 26],  // [0.772079, 0.431554, 0.102387]
    [93, 158, 199],  // [0.363898, 0.618501, 0.782349]
    [255, 191, 0],   // [1.0, 0.75, 0.0]
    [165, 96, 157],  // [0.647624, 0.37816, 0.614037]
    [146, 150, 0],   // [0.571589, 0.586483, 0.0]
];

pub(super) const DEFAULT_COLOR: [u8; 3] = SURFACE_COLORS[0];
pub(super) const DEFAULT_LINE_COLOR: [u8; 3] = [0, 0, 0];

#[derive(Clone, Debug)]
pub(super) struct Theme {
    pub background: String,
    pub axis: [u8; 3],
    pub label: [u8; 3],
    pub custom_bg: bool,
}

pub(super) fn default_theme() -> Theme {
    if woxi::is_dark_mode() {
        Theme {
            background: "#1a1a1a".to_string(),
            axis: [153, 153, 153],
            label: [153, 153, 153],
            custom_bg: false,
        }
    } else {
        Theme {
            background: "#ffffff".to_string(),
            axis: [102, 102, 102],
            label: [102, 102, 102],
            custom_bg: false,
        }
    }
}

pub(super) fn theme_with_background(mut theme: Theme, bg: Option<[u8; 3]>) -> Theme {
    if let Some([r, g, b]) = bg {
        theme.background = format!("#{r:02x}{g:02x}{b:02x}");
        theme.custom_bg = true;
        // Pick contrasting axis/label ink from the custom background's relative luminance
        // so light backgrounds (e.g. LightBlue) stay legible in dark mode and vice versa.
        let luma = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
        if luma > 128.0 {
            theme.axis = [90, 90, 90];
            theme.label = [60, 60, 60];
        } else {
            theme.axis = [153, 153, 153];
            theme.label = [210, 210, 210];
        }
    }
    theme
}

pub(super) fn theme_json(theme: &Theme) -> String {
    json_object(&[
        ("background", Some(format!("\"{}\"", theme.background))),
        (
            "axis",
            Some(json_array(
                theme.axis.iter().map(|v| json_number(f64::from(*v))),
            )),
        ),
        (
            "label",
            Some(json_array(
                theme.label.iter().map(|v| json_number(f64::from(*v))),
            )),
        ),
        ("customBg", Some(theme.custom_bg.to_string())),
    ])
}

/// Parses a WL color expression (`RGBColor`, `GrayLevel`, `Hue`, `CMYKColor`, named color,
/// `Darker`, `Lighter`, `Blend`) into `([r, g, b], optional_alpha)`.
pub(super) fn parse_color_rgba(expr: &Expr) -> Option<([u8; 3], Option<f64>)> {
    match expr {
        Expr::Identifier(name) => named_color(name).map(|rgb| (rgb, None)),
        Expr::FunctionCall { name, args } => match name.as_str() {
            "RGBColor" => {
                // Accepts RGBColor[r,g,b], RGBColor[r,g,b,a], or RGBColor[{r,g,b(,a)}].
                let slice: &[Expr] = match args.as_slice() {
                    [Expr::List(items)] => items.as_slice(),
                    other => other,
                };
                if slice.len() != 3 && slice.len() != 4 {
                    return None;
                }
                let r = to_u8(eval_real(&slice[0])?);
                let g = to_u8(eval_real(&slice[1])?);
                let b = to_u8(eval_real(&slice[2])?);
                let a = if slice.len() == 4 {
                    Some(eval_real(&slice[3])?.clamp(0.0, 1.0))
                } else {
                    None
                };
                Some(([r, g, b], a))
            }
            "GrayLevel" => {
                if args.is_empty() || args.len() > 2 {
                    return None;
                }
                let g = to_u8(eval_real(&args[0])?);
                let a = if args.len() == 2 {
                    Some(eval_real(&args[1])?.clamp(0.0, 1.0))
                } else {
                    None
                };
                Some(([g, g, g], a))
            }
            "Hue" => {
                if args.is_empty() || args.len() > 4 {
                    return None;
                }
                let h = eval_real(&args[0])?.rem_euclid(1.0);
                let s = match args.get(1) {
                    Some(e) => eval_real(e)?.clamp(0.0, 1.0),
                    None => 1.0,
                };
                let v = match args.get(2) {
                    Some(e) => eval_real(e)?.clamp(0.0, 1.0),
                    None => 1.0,
                };
                let a = match args.get(3) {
                    Some(e) => Some(eval_real(e)?.clamp(0.0, 1.0)),
                    None => None,
                };
                Some((hsv_to_rgb(h, s, v), a))
            }
            "CMYKColor" => {
                if args.len() != 4 && args.len() != 5 {
                    return None;
                }
                let c = eval_real(&args[0])?.clamp(0.0, 1.0);
                let m = eval_real(&args[1])?.clamp(0.0, 1.0);
                let y = eval_real(&args[2])?.clamp(0.0, 1.0);
                let k = eval_real(&args[3])?.clamp(0.0, 1.0);
                let a = if args.len() == 5 {
                    Some(eval_real(&args[4])?.clamp(0.0, 1.0))
                } else {
                    None
                };
                let r = to_u8((1.0 - c) * (1.0 - k));
                let g = to_u8((1.0 - m) * (1.0 - k));
                let b = to_u8((1.0 - y) * (1.0 - k));
                Some(([r, g, b], a))
            }
            "Darker" if args.len() == 1 || args.len() == 2 => {
                let (rgb, a) = parse_color_rgba(&args[0])?;
                let f = match args.get(1) {
                    Some(e) => eval_real(e)?.clamp(0.0, 1.0),
                    None => 1.0 / 3.0,
                };
                Some((rgb.map(|c| ((c as f64) * (1.0 - f)).round() as u8), a))
            }
            "Lighter" if args.len() == 1 || args.len() == 2 => {
                let (rgb, a) = parse_color_rgba(&args[0])?;
                let f = match args.get(1) {
                    Some(e) => eval_real(e)?.clamp(0.0, 1.0),
                    None => 1.0 / 3.0,
                };
                Some((
                    rgb.map(|c| {
                        let v = c as f64;
                        (v + (255.0 - v) * f).round() as u8
                    }),
                    a,
                ))
            }
            "Blend" if args.len() == 2 => {
                let Expr::List(pair) = &args[0] else {
                    return None;
                };
                if pair.len() != 2 {
                    return None;
                }
                let (c0, a0) = parse_color_rgba(&pair[0])?;
                let (c1, a1) = parse_color_rgba(&pair[1])?;
                let t = eval_real(&args[1])?.clamp(0.0, 1.0);
                let rgb = [
                    ((c0[0] as f64) * (1.0 - t) + (c1[0] as f64) * t).round() as u8,
                    ((c0[1] as f64) * (1.0 - t) + (c1[1] as f64) * t).round() as u8,
                    ((c0[2] as f64) * (1.0 - t) + (c1[2] as f64) * t).round() as u8,
                ];
                let a = match (a0, a1) {
                    (Some(x), Some(y)) => Some(x * (1.0 - t) + y * t),
                    (Some(x), None) => Some(x * (1.0 - t) + t),
                    (None, Some(y)) => Some((1.0 - t) + y * t),
                    (None, None) => None,
                };
                Some((rgb, a))
            }
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn parse_color_rgb_f32(expr: &Expr) -> Option<[f64; 3]> {
    let (rgb, _) = parse_color_rgba(expr)?;
    Some(rgb.map(|c| f64::from(c) / 255.0))
}

fn to_u8(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> [u8; 3] {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    let (r, g, b) = match (i as i32).rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [to_u8(r), to_u8(g), to_u8(b)]
}

fn named_color(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "Red" => [255, 0, 0],
        "Green" => [0, 255, 0],
        "Blue" => [0, 0, 255],
        "Black" => [0, 0, 0],
        "White" => [255, 255, 255],
        "Gray" => [128, 128, 128],
        "LightGray" => [217, 217, 217],
        "DarkGray" => [85, 85, 85],
        "Cyan" => [0, 255, 255],
        "Magenta" => [255, 0, 255],
        "Yellow" => [255, 255, 0],
        "Brown" => [153, 102, 51],
        "Orange" => [255, 128, 0],
        "Pink" => [255, 128, 128],
        "Purple" => [128, 0, 128],
        "LightRed" => [255, 217, 217],
        "LightGreen" => [217, 255, 217],
        "LightBlue" => [222, 232, 255],
        "LightYellow" => [255, 255, 217],
        "LightOrange" => [255, 230, 204],
        "LightPurple" => [240, 224, 240],
        "LightPink" => [255, 230, 230],
        "LightCyan" => [230, 255, 255],
        "LightMagenta" => [255, 230, 255],
        "LightBrown" => [240, 224, 209],
        _ => return None,
    })
}

/// A single directional light for the WebGL2 Blinn-Phong shader.
#[derive(Clone, Copy, Debug)]
pub(super) struct DirLight {
    pub dir: [f64; 3],
    pub color: [f64; 3],
    /// `true` = camera space `(right, up, toward)` (`ImageScaled`). `false` = world box space.
    pub cam: bool,
}

#[derive(Clone, Debug)]
pub(super) struct SceneLighting {
    pub ambient: [f64; 3],
    pub lights: Vec<DirLight>,
    pub spec_color: [f64; 3],
    pub spec_exp: f64,
    pub glow: [f64; 3],
}

fn norm3(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn view_light(color: [f64; 3], p: [f64; 3]) -> DirLight {
    DirLight {
        dir: norm3(p),
        color,
        cam: true,
    }
}

impl SceneLighting {
    /// Woxi's `Lighting -> "Standard"` / `Automatic` for `Graphics3D`.
    pub(super) fn standard() -> Self {
        Self {
            ambient: [0.4, 0.2, 0.2],
            lights: vec![
                view_light([0.0, 0.18, 0.5], [2.0, 0.0, 2.0]),
                view_light([0.18, 0.5, 0.18], [2.0, 2.0, 3.0]),
                view_light([0.5, 0.18, 0.0], [0.0, 2.0, 2.0]),
                view_light([0.0, 0.0, 0.18], [0.0, 0.0, 2.0]),
            ],
            spec_color: [0.0; 3],
            spec_exp: 0.0,
            glow: [0.0; 3],
        }
    }

    /// Woxi's `Lighting -> "Neutral"` (used by `MoleculePlot3D`, `ColorFunction`, plot default).
    pub(super) fn neutral() -> Self {
        Self {
            ambient: [0.35, 0.35, 0.35],
            lights: vec![
                view_light([0.37, 0.37, 0.37], [2.0, 0.0, 2.0]),
                view_light([0.37, 0.37, 0.37], [2.0, 2.0, 2.0]),
                view_light([0.37, 0.37, 0.37], [0.0, 2.0, 2.0]),
            ],
            spec_color: [0.0; 3],
            spec_exp: 0.0,
            glow: [0.0; 3],
        }
    }

    /// Plot surface default: neutral balanced lighting with subtle white specularity.
    pub(super) fn plot_surface() -> Self {
        let mut s = Self::neutral();
        s.spec_color = [0.22, 0.22, 0.22];
        s.spec_exp = 5.0;
        s
    }

    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "Standard" => Self::standard(),
            "Neutral" => Self::neutral(),
            "Classic" => Self {
                ambient: [0.312, 0.188, 0.4],
                lights: vec![
                    view_light([0.8, 0.0, 0.0], [2.0, 0.0, 2.0]),
                    view_light([0.0, 0.8, 0.0], [2.0, 2.0, 2.0]),
                    view_light([0.0, 0.0, 0.8], [0.0, 2.0, 2.0]),
                ],
                spec_color: [0.0; 3],
                spec_exp: 0.0,
                glow: [0.0; 3],
            },
            "Accent" => Self {
                ambient: [0.0; 3],
                lights: vec![view_light([1.0, 1.0, 1.0], [1.0, 1.0, 4.0])],
                spec_color: [0.0; 3],
                spec_exp: 0.0,
                glow: [0.0; 3],
            },
            "ThreePoint" => Self {
                ambient: [0.0; 3],
                lights: vec![
                    view_light([0.85, 0.85, 0.85], [1.0, 1.0, 2.0]),
                    view_light([0.4, 0.4, 0.4], [-1.0, -2.0, 2.0]),
                    view_light([0.1, 0.1, 0.1], [0.5, 2.0, -1.0]),
                ],
                spec_color: [0.0; 3],
                spec_exp: 0.0,
                glow: [0.0; 3],
            },
            _ => return None,
        })
    }

    /// Parses a `Lighting -> ...` option value. Returns `Some(None)` for `Automatic` (use default),
    /// `Some(Some(rig))` for a supported preset or ambient/directional list, or `None` for
    /// unsupported forms (Point/Spot lights fall back to static SVG).
    pub(super) fn parse_option(expr: &Expr) -> Option<Option<Self>> {
        match expr {
            Expr::Identifier(s) if s == "Automatic" => Some(None),
            Expr::Identifier(s) if s == "None" => Some(Some(Self {
                ambient: [0.0; 3],
                lights: Vec::new(),
                spec_color: [0.0; 3],
                spec_exp: 0.0,
                glow: [0.0; 3],
            })),
            Expr::Identifier(s) | Expr::String(s) => Self::named(s).map(Some),
            Expr::List(items) => {
                let mut ambient = [0.0; 3];
                let mut lights = Vec::new();
                for item in items {
                    if let Some(rgb) = parse_color_rgb_f32(item) {
                        for k in 0..3 {
                            ambient[k] += rgb[k];
                        }
                        continue;
                    }
                    let Expr::List(spec) = item else {
                        return None;
                    };
                    let Some(Expr::String(kind)) = spec.first() else {
                        return None;
                    };
                    match kind.as_str() {
                        "Ambient" if spec.len() == 2 => {
                            let rgb = parse_color_rgb_f32(&spec[1])?;
                            for k in 0..3 {
                                ambient[k] += rgb[k];
                            }
                        }
                        "Directional" if spec.len() == 3 => {
                            let rgb = parse_color_rgb_f32(&spec[1])?;
                            let (dir, cam) = parse_light_dir(&spec[2])?;
                            if lights.len() < 6 {
                                lights.push(DirLight {
                                    dir: norm3(dir),
                                    color: rgb,
                                    cam,
                                });
                            }
                        }
                        // Point/Spot lights fall back to Woxi's static SVG.
                        _ => return None,
                    }
                }
                Some(Some(Self {
                    ambient,
                    lights,
                    spec_color: [0.0; 3],
                    spec_exp: 0.0,
                    glow: [0.0; 3],
                }))
            }
            _ => None,
        }
    }

    pub(super) fn to_json(&self) -> String {
        let vec3 = |v: [f64; 3]| json_array(v.into_iter().map(json_number));
        let lights_json = json_array(self.lights.iter().map(|l| {
            json_object(&[
                ("dir", Some(vec3(l.dir))),
                ("color", Some(vec3(l.color))),
                ("cam", Some(l.cam.to_string())),
            ])
        }));
        json_object(&[
            ("ambient", Some(vec3(self.ambient))),
            ("lights", Some(lights_json)),
            (
                "spec",
                Some(json_array(
                    [
                        self.spec_color[0],
                        self.spec_color[1],
                        self.spec_color[2],
                        self.spec_exp,
                    ]
                    .into_iter()
                    .map(json_number),
                )),
            ),
            ("glow", Some(vec3(self.glow))),
        ])
    }
}

fn parse_light_point(expr: &Expr) -> Option<([f64; 3], bool)> {
    match expr {
        Expr::FunctionCall { name, args } if name == "ImageScaled" && args.len() == 1 => {
            Some((vec3_const(&args[0])?, true))
        }
        Expr::FunctionCall { name, args } if name == "Scaled" && args.len() == 1 => {
            Some((vec3_const(&args[0])?, false))
        }
        other => Some((vec3_const(other)?, false)),
    }
}

fn parse_light_dir(expr: &Expr) -> Option<([f64; 3], bool)> {
    if let Expr::List(items) = expr {
        if items.len() == 2 {
            if let (Some((from, cam_f)), Some((to, cam_t))) =
                (parse_light_point(&items[0]), parse_light_point(&items[1]))
            {
                if cam_f == cam_t {
                    return Some(([from[0] - to[0], from[1] - to[1], from[2] - to[2]], cam_f));
                }
            }
        }
    }
    parse_light_point(expr)
}

pub(super) fn vec3_const(expr: &Expr) -> Option<[f64; 3]> {
    let Expr::List(items) = expr else {
        return None;
    };
    if items.len() != 3 {
        return None;
    }
    Some([
        eval_real(&items[0])?,
        eval_real(&items[1])?,
        eval_real(&items[2])?,
    ])
}
