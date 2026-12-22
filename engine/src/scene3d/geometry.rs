//! 3D primitive extraction, affine transforms, boundary reconstruction, crease-aware normal
//! generation, center-relative f32 rebasing, and compact binary packing for WebGL2.

use std::collections::HashMap;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use woxi::syntax::Expr;

use super::color::{
    parse_color_rgb_f32, parse_color_rgba, vec3_const, DEFAULT_COLOR, DEFAULT_LINE_COLOR,
    SURFACE_COLORS,
};
use crate::expr_opts::{eval_real, is_empty_opt, option_pair};
use crate::json::{json_array, json_number, json_object};

#[derive(Clone, Copy, Debug)]
pub(super) struct Style {
    pub color: Option<[u8; 3]>,
    pub opacity: f64,
    pub edge_color: Option<[u8; 4]>,
    pub edge_none: bool,
    pub point_px: f64,
    pub spec_color: Option<[f64; 3]>,
    pub spec_exp: Option<f64>,
    pub glow: Option<[f64; 3]>,
    pub arrow_scale: f64,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: None,
            opacity: 1.0,
            edge_color: None,
            edge_none: false,
            point_px: 5.0,
            spec_color: None,
            spec_exp: None,
            glow: None,
            arrow_scale: 0.04,
        }
    }
}

/// 4x4 row-major affine matrix for `Translate`/`Rotate`/`Scale`/`GeometricTransformation`.
#[derive(Clone, Copy, Debug)]
struct Mat4([[f64; 4]; 4]);

impl Mat4 {
    const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    fn is_identity(&self) -> bool {
        self.0 == Self::IDENTITY.0
    }

    fn mul(&self, rhs: &Self) -> Self {
        let mut out = [[0.0; 4]; 4];
        for r in 0..4 {
            for c in 0..4 {
                out[r][c] = self.0[r][0] * rhs.0[0][c]
                    + self.0[r][1] * rhs.0[1][c]
                    + self.0[r][2] * rhs.0[2][c]
                    + self.0[r][3] * rhs.0[3][c];
            }
        }
        Self(out)
    }

    fn transform_point(&self, p: [f64; 3]) -> [f64; 3] {
        [
            self.0[0][0] * p[0] + self.0[0][1] * p[1] + self.0[0][2] * p[2] + self.0[0][3],
            self.0[1][0] * p[0] + self.0[1][1] * p[1] + self.0[1][2] * p[2] + self.0[1][3],
            self.0[2][0] * p[0] + self.0[2][1] * p[1] + self.0[2][2] * p[2] + self.0[2][3],
        ]
    }

    fn transform_normal(&self, n: [f64; 3]) -> [f64; 3] {
        let out = [
            self.0[0][0] * n[0] + self.0[0][1] * n[1] + self.0[0][2] * n[2],
            self.0[1][0] * n[0] + self.0[1][1] * n[1] + self.0[1][2] * n[2],
            self.0[2][0] * n[0] + self.0[2][1] * n[1] + self.0[2][2] * n[2],
        ];
        norm3(out)
    }

    fn avg_scale(&self) -> f64 {
        let sx = (self.0[0][0].powi(2) + self.0[1][0].powi(2) + self.0[2][0].powi(2)).sqrt();
        let sy = (self.0[0][1].powi(2) + self.0[1][1].powi(2) + self.0[2][1].powi(2)).sqrt();
        let sz = (self.0[0][2].powi(2) + self.0[1][2].powi(2) + self.0[2][2].powi(2)).sqrt();
        (sx * sy * sz).cbrt()
    }

    fn translate(t: [f64; 3]) -> Self {
        Self([
            [1.0, 0.0, 0.0, t[0]],
            [0.0, 1.0, 0.0, t[1]],
            [0.0, 0.0, 1.0, t[2]],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    fn scale(s: [f64; 3], center: [f64; 3]) -> Self {
        Self::translate(center)
            .mul(&Self([
                [s[0], 0.0, 0.0, 0.0],
                [0.0, s[1], 0.0, 0.0],
                [0.0, 0.0, s[2], 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ]))
            .mul(&Self::translate([-center[0], -center[1], -center[2]]))
    }

    fn rotate(angle: f64, axis: [f64; 3], center: [f64; 3]) -> Self {
        let [ux, uy, uz] = norm3(axis);
        let c = angle.cos();
        let s = angle.sin();
        let t = 1.0 - c;
        let rot = Self([
            [
                t * ux * ux + c,
                t * ux * uy - s * uz,
                t * ux * uz + s * uy,
                0.0,
            ],
            [
                t * ux * uy + s * uz,
                t * uy * uy + c,
                t * uy * uz - s * ux,
                0.0,
            ],
            [
                t * ux * uz - s * uy,
                t * uy * uz + s * ux,
                t * uz * uz + c,
                0.0,
            ],
            [0.0, 0.0, 0.0, 1.0],
        ]);
        Self::translate(center)
            .mul(&rot)
            .mul(&Self::translate([-center[0], -center[1], -center[2]]))
    }
}

#[derive(Clone, Copy)]
pub(super) struct SphereInst {
    pub center: [f64; 3],
    pub radius: f64,
    pub color: [u8; 4],
}

#[derive(Clone, Copy)]
pub(super) struct SegmentInst {
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub radius: f64,
    pub color: [u8; 4],
}

#[derive(Clone, Copy)]
pub(super) struct CuboidInst {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub color: [u8; 4],
}

#[derive(Clone, Copy)]
pub(super) struct PointInst {
    pub pos: [f64; 3],
    pub size_px: f64,
    pub color: [u8; 4],
}

#[derive(Clone, Copy)]
pub(super) struct RawTri {
    idx: [u32; 3],
    pub colors: [[u8; 4]; 3],
    /// Optional explicit vertex normals (from Woxi's `VertexNormals`).
    normals: Option<[[f64; 3]; 3]>,
}

struct SurfaceMesh {
    base: usize,
    point_count: usize,
    /// Original polygon rings (quads and clipped rim triangles) for boundary edge reconstruction.
    rings: Vec<Vec<u32>>,
}

pub(super) type LineSegment = ([f64; 3], [f64; 3], [u8; 4], [u8; 4]);

pub(super) struct Extract {
    pub points: Vec<[f64; 3]>,
    point_normals: Vec<Option<[f64; 3]>>,
    point_colors: Vec<Option<[u8; 4]>>,
    pub tris: Vec<RawTri>,
    pub lines: Vec<LineSegment>,
    pub spheres: Vec<SphereInst>,
    pub cylinders: Vec<SegmentInst>,
    pub cones: Vec<SegmentInst>,
    pub cuboids: Vec<CuboidInst>,
    pub dots: Vec<PointInst>,
    style: Style,
    transform: Mat4,
    in_complex: bool,
    base: usize,
    surface_index: usize,
    quad_diagonal_ac: bool,
    collect_boundary: bool,
    surfaces: Vec<SurfaceMesh>,
    pub material_spec: Option<([f64; 3], f64)>,
    pub material_glow: Option<[f64; 3]>,
}

impl Extract {
    pub(super) fn new(collect_boundary: bool, quad_diagonal_ac: bool) -> Self {
        Self {
            points: Vec::new(),
            point_normals: Vec::new(),
            point_colors: Vec::new(),
            tris: Vec::new(),
            lines: Vec::new(),
            spheres: Vec::new(),
            cylinders: Vec::new(),
            cones: Vec::new(),
            cuboids: Vec::new(),
            dots: Vec::new(),
            style: Style::default(),
            transform: Mat4::IDENTITY,
            in_complex: false,
            base: 0,
            surface_index: 0,
            quad_diagonal_ac,
            collect_boundary,
            surfaces: Vec::new(),
            material_spec: None,
            material_glow: None,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.tris.is_empty()
            && self.lines.is_empty()
            && self.spheres.is_empty()
            && self.cylinders.is_empty()
            && self.cones.is_empty()
            && self.cuboids.is_empty()
            && self.dots.is_empty()
    }

    pub(super) fn has_only_lines_or_points(&self) -> bool {
        self.tris.is_empty()
            && self.spheres.is_empty()
            && self.cylinders.is_empty()
            && self.cones.is_empty()
            && self.cuboids.is_empty()
    }

    fn current_rgba(&self, default_rgb: [u8; 3]) -> [u8; 4] {
        let [r, g, b] = self.style.color.unwrap_or(default_rgb);
        let a = (self.style.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        [r, g, b, a]
    }

    fn push_point(&mut self, p: [f64; 3], normal: Option<[f64; 3]>, color: Option<[u8; 4]>) -> u32 {
        let id = self.points.len() as u32;
        self.points.push(self.transform.transform_point(p));
        self.point_normals
            .push(normal.map(|n| self.transform.transform_normal(n)));
        self.point_colors.push(color);
        id
    }

    fn complex(&mut self, args: &[Expr]) -> bool {
        let [points_expr, primitives, options @ ..] = args else {
            return false;
        };
        let Expr::List(points) = points_expr else {
            return false;
        };

        // Parse allowed GraphicsComplex options (`VertexNormals`, `VertexColors`). Reject textures.
        let mut v_normals: Option<Vec<[f64; 3]>> = None;
        let mut v_colors: Option<Vec<[u8; 4]>> = None;
        for opt in options {
            let Some((name, val)) = option_pair(opt) else {
                return false;
            };
            match name {
                "VertexNormals" => {
                    if let Expr::List(ns) = val {
                        if ns.len() == points.len() {
                            let parsed: Option<Vec<[f64; 3]>> = ns.iter().map(vec3_const).collect();
                            v_normals = parsed;
                        }
                    }
                }
                "VertexColors" => {
                    if let Expr::List(cs) = val {
                        if cs.len() == points.len() {
                            let parsed: Option<Vec<[u8; 4]>> = cs
                                .iter()
                                .map(|c| {
                                    let (rgb, a) = parse_color_rgba(c)?;
                                    Some([
                                        rgb[0],
                                        rgb[1],
                                        rgb[2],
                                        (a.unwrap_or(1.0) * 255.0).round() as u8,
                                    ])
                                })
                                .collect();
                            if parsed.is_none() {
                                return false;
                            }
                            v_colors = parsed;
                        } else {
                            return false;
                        }
                    } else if !is_empty_opt(val) {
                        return false;
                    }
                }
                "VertexTextureCoordinates" | "Texture" => return false,
                _ => return false,
            }
        }

        let outer_base = self.base;
        let outer_in_complex = self.in_complex;
        let outer_style = self.style;
        if self.style.color.is_none() {
            self.style.color = Some(SURFACE_COLORS[self.surface_index % SURFACE_COLORS.len()]);
        }
        self.surface_index += 1;

        let base = self.points.len();
        self.base = base;
        self.in_complex = true;

        for (i, point) in points.iter().enumerate() {
            let Some(value) = vec3_const(point) else {
                self.base = outer_base;
                self.in_complex = outer_in_complex;
                self.style = outer_style;
                return false;
            };
            let n = v_normals.as_ref().map(|ns| ns[i]);
            let c = v_colors.as_ref().map(|cs| cs[i]);
            self.push_point(value, n, c);
        }

        if self.collect_boundary {
            self.surfaces.push(SurfaceMesh {
                base,
                point_count: self.points.len() - base,
                rings: Vec::new(),
            });
        }
        let ok = self.walk(primitives);
        self.base = outer_base;
        self.in_complex = outer_in_complex;
        self.style = outer_style;
        ok
    }

    pub(super) fn walk(&mut self, expr: &Expr) -> bool {
        if let Some((rgb, alpha)) = parse_color_rgba(expr) {
            self.style.color = Some(rgb);
            if let Some(a) = alpha {
                self.style.opacity = a;
            }
            return true;
        }
        match expr {
            Expr::List(items) => {
                // WL scoping: every `{...}` list establishes a local style scope so directives
                // never leak across sibling lists.
                let saved = self.style;
                for item in items {
                    if !self.walk(item) {
                        self.style = saved;
                        return false;
                    }
                }
                self.style = saved;
                true
            }
            Expr::Rule { .. } | Expr::RuleDelayed { .. } => {
                let Some((name, _val)) = option_pair(expr) else {
                    return false;
                };
                match name {
                    // Plot surfaces embed default theme `Lighting -> ...` rules inside Directive.
                    "Lighting" | "VertexNormals" => true,
                    "VertexColors" | "Texture" | "VertexTextureCoordinates" => false,
                    _ => true,
                }
            }
            Expr::Identifier(name) => matches!(
                name.as_str(),
                "False" | "None" | "Null" | "Automatic" | "Thick" | "Thin"
            ),
            Expr::FunctionCall { name, args } => match name.as_str() {
                "GraphicsComplex" => self.complex(args),
                "Polygon" => self.polygon(args),
                "Triangle" => self.polygon(args),
                "Line" => self.line(args),
                "Point" => self.point_prim(args),
                "Sphere" | "Ball" => self.sphere(args),
                "Cylinder" => self.cylinder_or_cone(args, false),
                "Cone" => self.cylinder_or_cone(args, true),
                "Cuboid" => self.cuboid(args),
                "Tube" => self.tube(args),
                "Arrow" => self.arrow(args),
                "Opacity" => {
                    let Some(a) = args.first().and_then(eval_real) else {
                        return false;
                    };
                    self.style.opacity = a.clamp(0.0, 1.0);
                    if let Some(col_expr) = args.get(1) {
                        let Some((rgb, _)) = parse_color_rgba(col_expr) else {
                            return false;
                        };
                        self.style.color = Some(rgb);
                    }
                    true
                }
                "Directive" => args.iter().all(|arg| self.walk(arg)),
                "Style" => {
                    let Some((content, directives)) = args.split_first() else {
                        return false;
                    };
                    let saved = self.style;
                    for directive in directives {
                        if !self.walk(directive) {
                            self.style = saved;
                            return false;
                        }
                    }
                    let ok = self.walk(content);
                    self.style = saved;
                    ok
                }
                "Translate" => self.apply_translate(args),
                "Scale" => self.apply_scale(args),
                "Rotate" => self.apply_rotate(args),
                "EdgeForm" => self.parse_edge_form(args),
                "FaceForm" => {
                    // Use front face directive (or first directive).
                    if let Some(first) = args.first() {
                        if !is_empty_opt(first) {
                            return self.walk(first);
                        }
                    }
                    true
                }
                "Specularity" => {
                    if let Some(first) = args.first() {
                        let (rgb, exp) = if let Some(rgb) = parse_color_rgb_f32(first) {
                            let e = args.get(1).and_then(eval_real).unwrap_or(5.0);
                            (rgb, e)
                        } else if let Some(g) = eval_real(first) {
                            let c = g.clamp(0.0, 1.0);
                            let e = args.get(1).and_then(eval_real).unwrap_or(5.0);
                            ([c, c, c], e)
                        } else {
                            return false;
                        };
                        self.style.spec_color = Some(rgb);
                        self.style.spec_exp = Some(exp.max(0.5));
                        if self.material_spec.is_none() {
                            self.material_spec = Some((rgb, exp.max(0.5)));
                        }
                    }
                    true
                }
                "Glow" => {
                    if let Some(rgb) = args.first().and_then(parse_color_rgb_f32) {
                        self.style.glow = Some(rgb);
                        if self.material_glow.is_none() {
                            self.material_glow = Some(rgb);
                        }
                        true
                    } else {
                        false
                    }
                }
                "PointSize" => {
                    if let Some(v) = args.first().and_then(eval_real) {
                        self.style.point_px = (v * 360.0).clamp(2.0, 28.0);
                    }
                    true
                }
                "AbsolutePointSize" => {
                    if let Some(v) = args.first().and_then(eval_real) {
                        self.style.point_px = v.clamp(2.0, 28.0);
                    }
                    true
                }
                "Arrowheads" => {
                    if let Some(v) = args.first().and_then(eval_real) {
                        self.style.arrow_scale = v.clamp(0.0, 0.35);
                    }
                    true
                }
                "AbsoluteThickness" | "Thickness" | "CapForm" | "JoinForm" | "VertexNormals" => {
                    true
                }
                // Unsupported visual primitives/directives fall back to Woxi's static SVG.
                "Dashing" | "AbsoluteDashing" | "Texture" | "Text" | "Inset" | "Raster3D"
                | "BezierCurve" | "BSplineCurve" | "BSplineSurface" | "InfiniteLine"
                | "InfinitePlane" | "HalfLine" | "HalfPlane" => false,
                _ => false,
            },
            _ => false,
        }
    }

    fn parse_edge_form(&mut self, args: &[Expr]) -> bool {
        if args.is_empty() {
            self.style.edge_none = true;
            self.style.edge_color = None;
            return true;
        }
        if args.len() == 1 {
            if is_empty_opt(&args[0]) || eval_real(&args[0]) == Some(0.0) {
                self.style.edge_none = true;
                self.style.edge_color = None;
                return true;
            }
            if let Some((rgb, a)) = parse_color_rgba(&args[0]) {
                self.style.edge_none = false;
                self.style.edge_color = Some([
                    rgb[0],
                    rgb[1],
                    rgb[2],
                    (a.unwrap_or(1.0) * 255.0).round() as u8,
                ]);
                return true;
            }
            let items: Option<&[Expr]> = match &args[0] {
                Expr::List(items) => Some(items.as_slice()),
                Expr::FunctionCall { name, args: da } if name == "Directive" => Some(da.as_slice()),
                Expr::FunctionCall { name, .. } if name == "Opacity" => Some(&args[..1]),
                _ => None,
            };
            if let Some(items) = items {
                let mut col = [0u8, 0, 0];
                let mut alpha = 255u8;
                for it in items {
                    if let Some((rgb, a)) = parse_color_rgba(it) {
                        col = rgb;
                        if let Some(a) = a {
                            alpha = (a * 255.0).round() as u8;
                        }
                    } else if let Expr::FunctionCall { name, args: oa } = it {
                        match name.as_str() {
                            "Opacity" if !oa.is_empty() => {
                                let Some(a) = eval_real(&oa[0]) else {
                                    return false;
                                };
                                alpha = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
                            }
                            "AbsoluteThickness" | "Thickness" => {}
                            _ => return false,
                        }
                    } else if matches!(it, Expr::Identifier(s) if s == "Thin" || s == "Thick") {
                    } else {
                        return false;
                    }
                }
                self.style.edge_none = false;
                self.style.edge_color = Some([col[0], col[1], col[2], alpha]);
                return true;
            }
        }
        false
    }

    fn apply_translate(&mut self, args: &[Expr]) -> bool {
        if args.len() != 2 {
            return false;
        }
        let saved = self.transform;
        if let Some(v) = vec3_const(&args[1]) {
            self.transform = saved.mul(&Mat4::translate(v));
            let ok = self.walk(&args[0]);
            self.transform = saved;
            return ok;
        }
        if let Expr::List(vecs) = &args[1] {
            for item in vecs {
                let Some(v) = vec3_const(item) else {
                    self.transform = saved;
                    return false;
                };
                self.transform = saved.mul(&Mat4::translate(v));
                if !self.walk(&args[0]) {
                    self.transform = saved;
                    return false;
                }
            }
            self.transform = saved;
            return true;
        }
        false
    }

    fn apply_scale(&mut self, args: &[Expr]) -> bool {
        if args.len() < 2 || args.len() > 3 {
            return false;
        }
        let s = if let Some(u) = eval_real(&args[1]) {
            [u, u, u]
        } else if let Some(v) = vec3_const(&args[1]) {
            v
        } else {
            return false;
        };
        let center = if let Some(c) = args.get(2) {
            let Some(cv) = vec3_const(c) else {
                return false;
            };
            cv
        } else {
            [0.0; 3]
        };
        let saved = self.transform;
        self.transform = saved.mul(&Mat4::scale(s, center));
        let ok = self.walk(&args[0]);
        self.transform = saved;
        ok
    }

    fn apply_rotate(&mut self, args: &[Expr]) -> bool {
        if args.len() < 2 || args.len() > 4 {
            return false;
        }
        let Some(angle) = eval_real(&args[1]) else {
            return false;
        };
        let axis = if let Some(a) = args.get(2) {
            let Some(av) = vec3_const(a) else {
                return false;
            };
            av
        } else {
            [0.0, 0.0, 1.0]
        };
        let center = if let Some(c) = args.get(3) {
            let Some(cv) = vec3_const(c) else {
                return false;
            };
            cv
        } else {
            [0.0; 3]
        };
        let saved = self.transform;
        self.transform = saved.mul(&Mat4::rotate(angle, axis, center));
        let ok = self.walk(&args[0]);
        self.transform = saved;
        ok
    }

    fn resolve_index_point(&self, expr: &Expr) -> Option<[f64; 3]> {
        if self.in_complex {
            if let Some(i) = index_1based(expr) {
                let idx = self.base + i as usize - 1;
                return self.points.get(idx).copied();
            }
        }
        vec3_const(expr).map(|p| self.transform.transform_point(p))
    }

    fn polygon(&mut self, args: &[Expr]) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let mut poly_vcolors: Option<Vec<[u8; 4]>> = None;
        for opt in &args[1..] {
            let Some((name, val)) = option_pair(opt) else {
                return false;
            };
            match name {
                "VertexColors" => {
                    let Expr::List(cs) = val else {
                        return false;
                    };
                    let parsed: Option<Vec<[u8; 4]>> = cs
                        .iter()
                        .map(|c| {
                            let (rgb, a) = parse_color_rgba(c)?;
                            Some([
                                rgb[0],
                                rgb[1],
                                rgb[2],
                                (a.unwrap_or(1.0) * 255.0).round() as u8,
                            ])
                        })
                        .collect();
                    let Some(parsed) = parsed else {
                        return false;
                    };
                    poly_vcolors = Some(parsed);
                }
                "VertexNormals" => {}
                _ => return false,
            }
        }
        let Expr::List(items) = arg else {
            return false;
        };
        if items.is_empty() {
            return true;
        }
        // Inside GraphicsComplex: integer indices take priority over literal coords!
        if self.in_complex {
            if items.iter().all(is_index) {
                return self.indexed_cell(items, poly_vcolors.as_deref());
            }
            if items
                .iter()
                .all(|it| matches!(it, Expr::List(c) if !c.is_empty() && c.iter().all(is_index)))
            {
                return items.iter().all(|it| match it {
                    Expr::List(cell) => self.indexed_cell(cell, None),
                    _ => false,
                });
            }
        }
        // Literal 3D coordinates (single polygon or list of polygons).
        if items.iter().all(|it| vec3_const(it).is_some()) {
            return self.literal_cell(items, poly_vcolors.as_deref());
        }
        if items.iter().all(|it| matches!(it, Expr::List(pts) if !pts.is_empty() && pts.iter().all(|p| vec3_const(p).is_some()))) {
            return items.iter().all(|it| match it {
                Expr::List(pts) => self.literal_cell(pts, None),
                _ => false,
            });
        }
        false
    }

    fn emit_ring_tris(
        &mut self,
        ring: &[u32],
        vcolors: Option<&[[u8; 4]]>,
        default_color: [u8; 4],
    ) {
        let vert_color = |slot: usize, pt_idx: u32| -> [u8; 4] {
            if let Some(vc) = vcolors.and_then(|c| c.get(slot)) {
                return *vc;
            }
            if let Some(Some(pc)) = self.point_colors.get(pt_idx as usize) {
                return *pc;
            }
            default_color
        };
        let vert_normals = |i0: u32, i1: u32, i2: u32| -> Option<[[f64; 3]; 3]> {
            let n0 = (*self.point_normals.get(i0 as usize)?)?;
            let n1 = (*self.point_normals.get(i1 as usize)?)?;
            let n2 = (*self.point_normals.get(i2 as usize)?)?;
            Some([n0, n1, n2])
        };

        if let Some(ec) = self.style.edge_color {
            if !self.style.edge_none {
                for k in 0..ring.len() {
                    let a = self.points[ring[k] as usize];
                    let b = self.points[ring[(k + 1) % ring.len()] as usize];
                    self.lines.push((a, b, ec, ec));
                }
            }
        }

        if ring.len() == 4 {
            let [a, b, c, d] = [ring[0], ring[1], ring[2], ring[3]];
            if self.quad_diagonal_ac {
                // Woxi's ListPlot3D splits quads on the a-c diagonal.
                self.tris.push(RawTri {
                    idx: [a, b, c],
                    colors: [vert_color(0, a), vert_color(1, b), vert_color(2, c)],
                    normals: vert_normals(a, b, c),
                });
                self.tris.push(RawTri {
                    idx: [a, c, d],
                    colors: [vert_color(0, a), vert_color(2, c), vert_color(3, d)],
                    normals: vert_normals(a, c, d),
                });
            } else {
                // Woxi's Plot3D / ParametricPlot3D split quads on the b-d diagonal.
                self.tris.push(RawTri {
                    idx: [a, b, d],
                    colors: [vert_color(0, a), vert_color(1, b), vert_color(3, d)],
                    normals: vert_normals(a, b, d),
                });
                self.tris.push(RawTri {
                    idx: [c, d, b],
                    colors: [vert_color(2, c), vert_color(3, d), vert_color(1, b)],
                    normals: vert_normals(c, d, b),
                });
            }
        } else {
            for k in 1..ring.len() - 1 {
                let (i0, i1, i2) = (ring[0], ring[k], ring[k + 1]);
                self.tris.push(RawTri {
                    idx: [i0, i1, i2],
                    colors: [vert_color(0, i0), vert_color(k, i1), vert_color(k + 1, i2)],
                    normals: vert_normals(i0, i1, i2),
                });
            }
        }
    }

    fn indexed_cell(&mut self, items: &[Expr], vcolors: Option<&[[u8; 4]]>) -> bool {
        let indices: Vec<u32> = items.iter().filter_map(index_1based).collect();
        if indices.len() != items.len() || indices.len() < 3 {
            return false;
        }
        let available = self.points.len();
        if indices
            .iter()
            .any(|idx| self.base + *idx as usize > available)
        {
            return false;
        }
        let base = self.base as u32;
        let ring: Vec<u32> = indices.iter().map(|i| base + *i - 1).collect();
        if let Some(surf) = self.surfaces.last_mut() {
            surf.rings.push(indices.iter().map(|i| *i - 1).collect());
        }
        let col = self.current_rgba(DEFAULT_COLOR);
        self.emit_ring_tris(&ring, vcolors, col);
        true
    }

    fn literal_cell(&mut self, items: &[Expr], vcolors: Option<&[[u8; 4]]>) -> bool {
        let pts: Vec<[f64; 3]> = items.iter().filter_map(vec3_const).collect();
        if pts.len() != items.len() || pts.len() < 3 {
            return false;
        }
        let mut ring = Vec::with_capacity(pts.len());
        for p in pts {
            ring.push(self.push_point(p, None, None));
        }
        let col = self.current_rgba(DEFAULT_COLOR);
        self.emit_ring_tris(&ring, vcolors, col);
        true
    }

    fn line(&mut self, args: &[Expr]) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let mut line_vcolors: Option<Vec<[u8; 4]>> = None;
        for opt in &args[1..] {
            let Some((name, val)) = option_pair(opt) else {
                return false;
            };
            if name == "VertexColors" {
                if is_empty_opt(val) || matches!(val, Expr::Identifier(s) if s == "Automatic") {
                    continue;
                }
                let Expr::List(cs) = val else {
                    return false;
                };
                let parsed: Option<Vec<[u8; 4]>> = cs
                    .iter()
                    .map(|c| {
                        let (rgb, a) = parse_color_rgba(c)?;
                        Some([
                            rgb[0],
                            rgb[1],
                            rgb[2],
                            (a.unwrap_or(1.0) * 255.0).round() as u8,
                        ])
                    })
                    .collect();
                let Some(parsed) = parsed else {
                    return false;
                };
                line_vcolors = Some(parsed);
            } else {
                return false;
            }
        }
        let Expr::List(items) = arg else {
            return false;
        };
        if items.is_empty() {
            return true;
        }
        let default_col = self.current_rgba(DEFAULT_LINE_COLOR);
        if self.in_complex {
            if items.iter().all(is_index) {
                return self.indexed_polyline(items, default_col, line_vcolors.as_deref());
            }
            if items
                .iter()
                .all(|it| matches!(it, Expr::List(p) if p.iter().all(is_index)))
            {
                return items.iter().all(|it| match it {
                    Expr::List(p) => self.indexed_polyline(p, default_col, None),
                    _ => false,
                });
            }
        }
        if items.iter().all(|it| vec3_const(it).is_some()) {
            return self.literal_polyline(items, default_col, line_vcolors.as_deref());
        }
        if items
            .iter()
            .all(|it| matches!(it, Expr::List(p) if p.iter().all(|q| vec3_const(q).is_some())))
        {
            return items.iter().all(|it| match it {
                Expr::List(p) => self.literal_polyline(p, default_col, None),
                _ => false,
            });
        }
        false
    }

    fn indexed_polyline(
        &mut self,
        items: &[Expr],
        col: [u8; 4],
        vcolors: Option<&[[u8; 4]]>,
    ) -> bool {
        let indices: Vec<u32> = items.iter().filter_map(index_1based).collect();
        if indices.len() != items.len() {
            return false;
        }
        let available = self.points.len();
        if indices
            .iter()
            .any(|idx| self.base + *idx as usize > available)
        {
            return false;
        }
        for (k, pair) in indices.windows(2).enumerate() {
            let ia = self.base + pair[0] as usize - 1;
            let ib = self.base + pair[1] as usize - 1;
            let ca = vcolors
                .and_then(|c| c.get(k).copied())
                .or(self.point_colors[ia])
                .unwrap_or(col);
            let cb = vcolors
                .and_then(|c| c.get(k + 1).copied())
                .or(self.point_colors[ib])
                .unwrap_or(col);
            self.lines.push((self.points[ia], self.points[ib], ca, cb));
        }
        true
    }

    fn literal_polyline(
        &mut self,
        items: &[Expr],
        col: [u8; 4],
        vcolors: Option<&[[u8; 4]]>,
    ) -> bool {
        let pts: Vec<[f64; 3]> = items
            .iter()
            .filter_map(vec3_const)
            .map(|p| self.transform.transform_point(p))
            .collect();
        if pts.len() != items.len() {
            return false;
        }
        for (k, pair) in pts.windows(2).enumerate() {
            let ca = vcolors.and_then(|c| c.get(k).copied()).unwrap_or(col);
            let cb = vcolors.and_then(|c| c.get(k + 1).copied()).unwrap_or(col);
            self.lines.push((pair[0], pair[1], ca, cb));
        }
        true
    }

    fn point_prim(&mut self, args: &[Expr]) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let col = self.current_rgba(DEFAULT_COLOR);
        let size_px = self.style.point_px;
        if let Some(p) = self.resolve_index_point(arg) {
            self.dots.push(PointInst {
                pos: p,
                size_px,
                color: col,
            });
            return true;
        }
        let Expr::List(items) = arg else {
            return false;
        };
        for item in items {
            let Some(p) = self.resolve_index_point(item) else {
                return false;
            };
            self.dots.push(PointInst {
                pos: p,
                size_px,
                color: col,
            });
        }
        true
    }

    fn sphere(&mut self, args: &[Expr]) -> bool {
        let col = self.current_rgba(DEFAULT_COLOR);
        let scale = self.transform.avg_scale();
        if args.is_empty() {
            self.spheres.push(SphereInst {
                center: self.transform.transform_point([0.0; 3]),
                radius: scale,
                color: col,
            });
            return true;
        }
        let radius = match args.get(1) {
            None => 1.0,
            Some(r_expr) => {
                let Some(r) = eval_real(r_expr) else {
                    return false;
                };
                if r <= 0.0 {
                    return false;
                }
                r
            }
        };
        if let Some(c) = self.resolve_index_point(&args[0]) {
            self.spheres.push(SphereInst {
                center: c,
                radius: radius * scale,
                color: col,
            });
            return true;
        }
        if let Expr::List(centers) = &args[0] {
            for item in centers {
                let Some(c) = self.resolve_index_point(item) else {
                    return false;
                };
                self.spheres.push(SphereInst {
                    center: c,
                    radius: radius * scale,
                    color: col,
                });
            }
            return true;
        }
        false
    }

    fn cylinder_or_cone(&mut self, args: &[Expr], is_cone: bool) -> bool {
        let col = self.current_rgba(DEFAULT_COLOR);
        let scale = self.transform.avg_scale();
        if args.is_empty() {
            let inst = SegmentInst {
                a: self.transform.transform_point([0.0, 0.0, -1.0]),
                b: self.transform.transform_point([0.0, 0.0, 1.0]),
                radius: scale,
                color: col,
            };
            if is_cone {
                self.cones.push(inst);
            } else {
                self.cylinders.push(inst);
            }
            return true;
        }
        let radius = match args.get(1) {
            None => 1.0,
            Some(r_expr) => {
                let Some(r) = eval_real(r_expr) else {
                    return false;
                };
                if r <= 0.0 {
                    return false;
                }
                r
            }
        };
        let Expr::List(items) = &args[0] else {
            return false;
        };
        let push_seg = |this: &mut Self, a: [f64; 3], b: [f64; 3]| {
            let inst = SegmentInst {
                a,
                b,
                radius: radius * scale,
                color: col,
            };
            if is_cone {
                this.cones.push(inst);
            } else {
                this.cylinders.push(inst);
            }
        };
        if items.len() == 2 {
            if let (Some(a), Some(b)) = (
                self.resolve_index_point(&items[0]),
                self.resolve_index_point(&items[1]),
            ) {
                push_seg(self, a, b);
                return true;
            }
        }
        // Multi-segment list: {{{a1, b1}, {a2, b2}, ...}}
        for item in items {
            let Expr::List(pair) = item else {
                return false;
            };
            if pair.len() != 2 {
                return false;
            }
            let (Some(a), Some(b)) = (
                self.resolve_index_point(&pair[0]),
                self.resolve_index_point(&pair[1]),
            ) else {
                return false;
            };
            push_seg(self, a, b);
        }
        true
    }

    fn cuboid(&mut self, args: &[Expr]) -> bool {
        let (pmin, pmax) = match args {
            [] => ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            [a] => {
                if let Some(p) = vec3_const(a) {
                    (p, [p[0] + 1.0, p[1] + 1.0, p[2] + 1.0])
                } else if let Expr::List(pair) = a {
                    if pair.len() == 2 {
                        let (Some(lo), Some(hi)) = (vec3_const(&pair[0]), vec3_const(&pair[1]))
                        else {
                            return false;
                        };
                        (lo, hi)
                    } else {
                        return false;
                    }
                } else {
                    return false;
                }
            }
            [a, b] => {
                let (Some(lo), Some(hi)) = (vec3_const(a), vec3_const(b)) else {
                    return false;
                };
                (lo, hi)
            }
            _ => return false,
        };
        let col = self.current_rgba(DEFAULT_COLOR);
        // Under an arbitrary rotation, emit 6 transformed polygon faces instead of axis-aligned cuboid.
        if !self.transform.is_identity() {
            let [x0, y0, z0] = pmin;
            let [x1, y1, z1] = pmax;
            let c = [
                self.push_point([x0, y0, z0], None, None),
                self.push_point([x1, y0, z0], None, None),
                self.push_point([x1, y1, z0], None, None),
                self.push_point([x0, y1, z0], None, None),
                self.push_point([x0, y0, z1], None, None),
                self.push_point([x1, y0, z1], None, None),
                self.push_point([x1, y1, z1], None, None),
                self.push_point([x0, y1, z1], None, None),
            ];
            for quad in [
                [c[0], c[3], c[2], c[1]],
                [c[4], c[5], c[6], c[7]],
                [c[0], c[1], c[5], c[4]],
                [c[2], c[3], c[7], c[6]],
                [c[1], c[2], c[6], c[5]],
                [c[3], c[0], c[4], c[7]],
            ] {
                self.emit_ring_tris(&quad, None, col);
            }
            return true;
        }
        let lo = [
            pmin[0].min(pmax[0]),
            pmin[1].min(pmax[1]),
            pmin[2].min(pmax[2]),
        ];
        let hi = [
            pmin[0].max(pmax[0]),
            pmin[1].max(pmax[1]),
            pmin[2].max(pmax[2]),
        ];
        self.cuboids.push(CuboidInst {
            min: lo,
            max: hi,
            color: col,
        });
        if let Some(ec) = self.style.edge_color {
            if !self.style.edge_none {
                self.push_box_edges(lo, hi, ec);
            }
        }
        true
    }

    fn push_box_edges(&mut self, lo: [f64; 3], hi: [f64; 3], col: [u8; 4]) {
        let c = [
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [lo[0], hi[1], hi[2]],
            [hi[0], hi[1], hi[2]],
        ];
        for (i, j) in [
            (0, 1),
            (0, 2),
            (1, 3),
            (2, 3),
            (4, 5),
            (4, 6),
            (5, 7),
            (6, 7),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ] {
            self.lines.push((c[i], c[j], col, col));
        }
    }

    fn tube_points(&self, expr: &Expr) -> Option<Vec<Vec<[f64; 3]>>> {
        let Expr::List(items) = expr else {
            return None;
        };
        if items.is_empty() {
            return Some(Vec::new());
        }
        // Single polyline: list of points (or indices in GraphicsComplex)
        if let Some(pts) = items
            .iter()
            .map(|it| self.resolve_index_point(it))
            .collect::<Option<Vec<_>>>()
        {
            return Some(vec![pts]);
        }
        // Multiple polylines
        items
            .iter()
            .map(|it| {
                let Expr::List(sub) = it else {
                    return None;
                };
                sub.iter().map(|p| self.resolve_index_point(p)).collect()
            })
            .collect()
    }

    fn tube(&mut self, args: &[Expr]) -> bool {
        let Some(first) = args.first() else {
            return false;
        };
        let radius = match args.get(1) {
            None => 0.03,
            Some(r_expr) => {
                let Some(r) = eval_real(r_expr) else {
                    return false;
                };
                if r <= 0.0 {
                    return false;
                }
                r
            }
        } * self.transform.avg_scale();
        let Some(chains) = self.tube_points(first) else {
            return false;
        };
        let col = self.current_rgba(DEFAULT_COLOR);
        for chain in chains {
            for pair in chain.windows(2) {
                self.cylinders.push(SegmentInst {
                    a: pair[0],
                    b: pair[1],
                    radius,
                    color: col,
                });
            }
            // Add rounded joint spheres at interior vertices (capped for performance).
            if chain.len() <= 256 {
                for &pt in chain.iter().skip(1).take(chain.len().saturating_sub(2)) {
                    self.spheres.push(SphereInst {
                        center: pt,
                        radius,
                        color: col,
                    });
                }
            }
        }
        true
    }

    fn arrow(&mut self, args: &[Expr]) -> bool {
        let Some(first) = args.first() else {
            return false;
        };
        let col = self.current_rgba(DEFAULT_COLOR);
        let scale = self.transform.avg_scale();
        // Arrow[Tube[pts, r]] used by VectorPlot3D and GraphPlot3D
        if let Expr::FunctionCall { name, args: targs } = first {
            if name == "Tube" {
                let Some(tfirst) = targs.first() else {
                    return false;
                };
                let r = targs.get(1).and_then(eval_real).unwrap_or(0.03) * scale;
                if r <= 0.0 {
                    return false;
                }
                let Some(chains) = self.tube_points(tfirst) else {
                    return false;
                };
                let draw_head = self.style.arrow_scale > 0.0;
                for chain in chains {
                    if chain.len() < 2 {
                        continue;
                    }
                    let last = chain.len() - 1;
                    for k in 0..last - 1 {
                        self.cylinders.push(SegmentInst {
                            a: chain[k],
                            b: chain[k + 1],
                            radius: r,
                            color: col,
                        });
                    }
                    let a = chain[last - 1];
                    let b = chain[last];
                    let dx = b[0] - a[0];
                    let dy = b[1] - a[1];
                    let dz = b[2] - a[2];
                    let len = (dx * dx + dy * dy + dz * dz).sqrt();
                    if len <= 1e-12 {
                        continue;
                    }
                    if draw_head {
                        let head_len = (r * 5.2).min(len * 0.45);
                        let head_rad = r * 2.3;
                        let t = (len - head_len) / len;
                        let neck = [a[0] + dx * t, a[1] + dy * t, a[2] + dz * t];
                        if t > 1e-4 {
                            self.cylinders.push(SegmentInst {
                                a,
                                b: neck,
                                radius: r,
                                color: col,
                            });
                        }
                        self.cones.push(SegmentInst {
                            a: neck,
                            b,
                            radius: head_rad,
                            color: col,
                        });
                    } else {
                        self.cylinders.push(SegmentInst {
                            a,
                            b,
                            radius: r,
                            color: col,
                        });
                    }
                }
                return true;
            }
        }
        // Plain Arrow[{a, b, ...}] -> polyline + cone head
        let Some(chains) = self.tube_points(first) else {
            return false;
        };
        let draw_head = self.style.arrow_scale > 0.0;
        for chain in chains {
            if chain.len() < 2 {
                continue;
            }
            for pair in chain.windows(2) {
                self.lines.push((pair[0], pair[1], col, col));
            }
            if draw_head {
                let a = chain[chain.len() - 2];
                let b = chain[chain.len() - 1];
                let dx = b[0] - a[0];
                let dy = b[1] - a[1];
                let dz = b[2] - a[2];
                let len = (dx * dx + dy * dy + dz * dz).sqrt();
                if len > 1e-12 {
                    let head_len = len * 0.22;
                    let t = (len - head_len) / len;
                    let neck = [a[0] + dx * t, a[1] + dy * t, a[2] + dz * t];
                    self.cones.push(SegmentInst {
                        a: neck,
                        b,
                        radius: head_len * 0.35,
                        color: col,
                    });
                }
            }
        }
        true
    }

    /// Reconstructs `Plot3D`'s default boundary from all one-use polygon edges (both quads and
    /// clipped rim triangles for partial domains like `Sqrt[1 - x^2 - y^2]`).
    pub(super) fn add_boundary_lines(&mut self, color: [u8; 4]) {
        for surf in &self.surfaces {
            let mut edges: HashMap<(u32, u32), usize> = HashMap::new();
            for ring in &surf.rings {
                let n = ring.len();
                for k in 0..n {
                    let a = ring[k];
                    let b = ring[(k + 1) % n];
                    let key = if a < b { (a, b) } else { (b, a) };
                    *edges.entry(key).or_default() += 1;
                }
            }
            let mut boundary: Vec<(u32, u32)> = edges
                .into_iter()
                .filter_map(|(edge, count)| (count == 1).then_some(edge))
                .collect();
            boundary.sort_unstable();
            for (a, b) in boundary {
                if (a as usize) < surf.point_count && (b as usize) < surf.point_count {
                    let pa = self.points[surf.base + a as usize];
                    let pb = self.points[surf.base + b as usize];
                    self.lines.push((pa, pb, color, color));
                }
            }
        }
    }

    /// Bounding box across ALL primitives (mesh vertices, lines, spheres, cylinders, cones, cuboids, points).
    pub(super) fn bounds(&self) -> Option<[(f64, f64); 3]> {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut grow = |p: [f64; 3], pad: f64| {
            for k in 0..3 {
                if p[k].is_finite() {
                    lo[k] = lo[k].min(p[k] - pad);
                    hi[k] = hi[k].max(p[k] + pad);
                }
            }
        };
        for &p in &self.points {
            grow(p, 0.0);
        }
        for &(a, b, _, _) in &self.lines {
            grow(a, 0.0);
            grow(b, 0.0);
        }
        for s in &self.spheres {
            grow(s.center, s.radius);
        }
        for c in self.cylinders.iter().chain(self.cones.iter()) {
            grow(c.a, c.radius);
            grow(c.b, c.radius);
        }
        for b in &self.cuboids {
            grow(b.min, 0.0);
            grow(b.max, 0.0);
        }
        for d in &self.dots {
            grow(d.pos, 0.0);
        }
        if lo.iter().chain(hi.iter()).any(|v| !v.is_finite()) {
            return None;
        }
        Some([(lo[0], hi[0]), (lo[1], hi[1]), (lo[2], hi[2])])
    }
}

fn is_index(expr: &Expr) -> bool {
    matches!(expr, Expr::Integer(v) if *v >= 1)
}

fn index_1based(expr: &Expr) -> Option<u32> {
    match expr {
        Expr::Integer(v) if *v >= 1 && *v <= u32::MAX as i128 => Some(*v as u32),
        _ => None,
    }
}

fn norm3(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-15 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Center-relative rebasing parameters: `v_local = (v_data - origin) / scale` in `f64`.
/// Guarantees full `f32` precision regardless of coordinate offset or tiny/huge amplitude.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rebase {
    pub origin: [f64; 3],
    pub scale: [f64; 3],
}

impl Rebase {
    pub(super) fn from_ranges(ranges: [(f64, f64); 3]) -> Self {
        let mut origin = [0.0; 3];
        let mut scale = [1.0; 3];
        for k in 0..3 {
            let (lo, hi) = ranges[k];
            origin[k] = 0.5 * (lo + hi);
            let half = 0.5 * (hi - lo).abs();
            scale[k] = if half.is_finite() && half > 1e-30 {
                half
            } else {
                1.0
            };
        }
        Self { origin, scale }
    }

    fn local(&self, p: [f64; 3]) -> [f32; 3] {
        [
            ((p[0] - self.origin[0]) / self.scale[0]) as f32,
            ((p[1] - self.origin[1]) / self.scale[1]) as f32,
            ((p[2] - self.origin[2]) / self.scale[2]) as f32,
        ]
    }
}

/// Cos(45 deg) crease threshold for splitting sharp edges (e.g. RegionPlot3D cut planes, Cuboids).
const CREASE_COS: f64 = std::f64::consts::FRAC_1_SQRT_2;

struct PackedMesh {
    positions: Vec<f32>,
    normals: Vec<i8>,
    indices: Vec<u32>,
    colors: Vec<u8>,
    uniform_color: Option<[u8; 4]>,
}

impl PackedMesh {
    fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    fn to_json(&self) -> String {
        if self.is_empty() {
            return "null".to_string();
        }
        let vert_count = self.positions.len() / 3;
        let use_u16 = vert_count <= u16::MAX as usize;
        let mut pos_bytes = Vec::with_capacity(self.positions.len() * 4);
        for &v in &self.positions {
            pos_bytes.extend_from_slice(&v.to_le_bytes());
        }
        let norm_bytes: Vec<u8> = self.normals.iter().map(|&n| n as u8).collect();
        let idx_bytes = if use_u16 {
            let mut b = Vec::with_capacity(self.indices.len() * 2);
            for &i in &self.indices {
                b.extend_from_slice(&(i as u16).to_le_bytes());
            }
            b
        } else {
            let mut b = Vec::with_capacity(self.indices.len() * 4);
            for &i in &self.indices {
                b.extend_from_slice(&i.to_le_bytes());
            }
            b
        };
        let v_b64 = BASE64.encode(&pos_bytes);
        let n_b64 = BASE64.encode(&norm_bytes);
        let i_b64 = BASE64.encode(&idx_bytes);
        let c_field = if self.uniform_color.is_some() {
            None
        } else {
            Some(format!("\"{}\"", BASE64.encode(&self.colors)))
        };
        let u_field = self
            .uniform_color
            .map(|u| json_array(u.iter().map(|v| json_number(f64::from(*v)))));
        json_object(&[
            ("v", Some(format!("\"{v_b64}\""))),
            ("n", Some(format!("\"{n_b64}\""))),
            ("i", Some(format!("\"{i_b64}\""))),
            (
                "it",
                Some(if use_u16 { "\"u16\"" } else { "\"u32\"" }.to_string()),
            ),
            ("c", c_field),
            ("u", u_field),
        ])
    }
}

fn pack_snorm8(n: [f64; 3]) -> [i8; 3] {
    let n = norm3(n);
    [
        (n[0].clamp(-1.0, 1.0) * 127.0).round() as i8,
        (n[1].clamp(-1.0, 1.0) * 127.0).round() as i8,
        (n[2].clamp(-1.0, 1.0) * 127.0).round() as i8,
    ]
}

/// Builds crease-aware indexed opaque & transparent triangle meshes in box-space normals.
fn build_packed_meshes(
    extract: &Extract,
    rebase: Rebase,
    ranges: [(f64, f64); 3],
    box_ratios: [f64; 3],
) -> (PackedMesh, PackedMesh) {
    // Map data-space vertex to box space for accurate geometric normals.
    let box_scale = [
        2.0 * box_ratios[0] / (ranges[0].1 - ranges[0].0).max(1e-30),
        2.0 * box_ratios[1] / (ranges[1].1 - ranges[1].0).max(1e-30),
        2.0 * box_ratios[2] / (ranges[2].1 - ranges[2].0).max(1e-30),
    ];
    let to_box = |p: [f64; 3]| {
        [
            p[0] * box_scale[0],
            p[1] * box_scale[1],
            p[2] * box_scale[2],
        ]
    };

    // Precompute face area-weighted normals in box space + incident triangle lists per source vertex.
    let n_pts = extract.points.len();
    let mut face_normals: Vec<[f64; 3]> = Vec::with_capacity(extract.tris.len());
    let mut face_unit: Vec<[f64; 3]> = Vec::with_capacity(extract.tris.len());
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); n_pts];
    for (ti, tri) in extract.tris.iter().enumerate() {
        let a = to_box(extract.points[tri.idx[0] as usize]);
        let b = to_box(extract.points[tri.idx[1] as usize]);
        let c = to_box(extract.points[tri.idx[2] as usize]);
        let fn_vec = cross3(
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        face_normals.push(fn_vec);
        face_unit.push(norm3(fn_vec));
        for &vi in &tri.idx {
            incident[vi as usize].push(ti);
        }
    }

    let mut opaque = MeshBuilder::default();
    let mut alpha = MeshBuilder::default();

    for (ti, tri) in extract.tris.iter().enumerate() {
        let is_alpha = tri.colors.iter().any(|c| c[3] < 255);
        let builder = if is_alpha { &mut alpha } else { &mut opaque };
        let fn_u = face_unit[ti];

        let mut out_idx = [0u32; 3];
        for corner in 0..3 {
            let src_v = tri.idx[corner] as usize;
            let color = tri.colors[corner];
            let normal = if let Some(explicit) = tri.normals {
                // Transform Woxi's data-space VertexNormal into box space: n_box ~ n_data / box_scale
                let n = explicit[corner];
                norm3([
                    n[0] / box_scale[0],
                    n[1] / box_scale[1],
                    n[2] / box_scale[2],
                ])
            } else {
                // Crease-aware area-weighted average across incident triangles within 45 deg.
                let mut acc = [0.0; 3];
                for &other_ti in &incident[src_v] {
                    let other_u = face_unit[other_ti];
                    let d = dot3(fn_u, other_u);
                    if d >= CREASE_COS {
                        let w = face_normals[other_ti];
                        acc[0] += w[0];
                        acc[1] += w[1];
                        acc[2] += w[2];
                    } else if d <= -CREASE_COS && other_ti != ti {
                        // Two-sided surface with opposite adjacent winding: align before smoothing.
                        let w = face_normals[other_ti];
                        acc[0] -= w[0];
                        acc[1] -= w[1];
                        acc[2] -= w[2];
                    }
                }
                if dot3(acc, acc) > 1e-24 {
                    norm3(acc)
                } else {
                    fn_u
                }
            };
            let qn = pack_snorm8(normal);
            let pos = rebase.local(extract.points[src_v]);
            out_idx[corner] = builder.intern(src_v as u32, pos, qn, color);
        }
        builder.indices.extend_from_slice(&out_idx);
    }

    (opaque.finish(), alpha.finish())
}

#[derive(Default)]
struct MeshBuilder {
    positions: Vec<f32>,
    normals: Vec<i8>,
    colors: Vec<u8>,
    indices: Vec<u32>,
    /// Deduplicates `(src_vertex_index, quantized_normal, rgba)` -> packed vertex index.
    dedup: HashMap<(u32, [i8; 3], [u8; 4]), u32>,
    first_color: Option<[u8; 4]>,
    uniform: bool,
}

impl MeshBuilder {
    fn intern(&mut self, src_v: u32, pos: [f32; 3], n: [i8; 3], col: [u8; 4]) -> u32 {
        match self.first_color {
            None => {
                self.first_color = Some(col);
                self.uniform = true;
            }
            Some(c0) if c0 != col => {
                self.uniform = false;
            }
            _ => {}
        }
        if let Some(&existing) = self.dedup.get(&(src_v, n, col)) {
            return existing;
        }
        let id = (self.positions.len() / 3) as u32;
        self.positions.extend_from_slice(&pos);
        self.normals.extend_from_slice(&n);
        self.colors.extend_from_slice(&col);
        self.dedup.insert((src_v, n, col), id);
        id
    }

    fn finish(self) -> PackedMesh {
        let uniform_color = if self.uniform { self.first_color } else { None };
        PackedMesh {
            positions: self.positions,
            normals: self.normals,
            indices: self.indices,
            colors: if uniform_color.is_some() {
                Vec::new()
            } else {
                self.colors
            },
            uniform_color,
        }
    }
}

/// Deduplicates and indexes line segments with uniform color compression.
fn pack_lines_json(lines: &[LineSegment], rebase: Rebase) -> String {
    if lines.is_empty() {
        return "null".to_string();
    }
    let mut positions: Vec<f32> = Vec::new();
    let mut colors: Vec<u8> = Vec::new();
    let mut indices: Vec<u32> = Vec::with_capacity(lines.len() * 2);
    let mut dedup: HashMap<([u32; 3], [u8; 4]), u32> = HashMap::new();
    let first_col = lines[0].2;
    let mut uniform = true;

    let mut intern = |p: [f64; 3], col: [u8; 4]| -> u32 {
        if col != first_col {
            uniform = false;
        }
        let lp = rebase.local(p);
        let key = ([lp[0].to_bits(), lp[1].to_bits(), lp[2].to_bits()], col);
        if let Some(&id) = dedup.get(&key) {
            return id;
        }
        let id = (positions.len() / 3) as u32;
        positions.extend_from_slice(&lp);
        colors.extend_from_slice(&col);
        dedup.insert(key, id);
        id
    };

    for &(a, b, ca, cb) in lines {
        let ia = intern(a, ca);
        let ib = intern(b, cb);
        indices.push(ia);
        indices.push(ib);
    }

    let vert_count = positions.len() / 3;
    let use_u16 = vert_count <= u16::MAX as usize;
    let mut pos_bytes = Vec::with_capacity(positions.len() * 4);
    for &v in &positions {
        pos_bytes.extend_from_slice(&v.to_le_bytes());
    }
    let idx_bytes = if use_u16 {
        let mut b = Vec::with_capacity(indices.len() * 2);
        for &i in &indices {
            b.extend_from_slice(&(i as u16).to_le_bytes());
        }
        b
    } else {
        let mut b = Vec::with_capacity(indices.len() * 4);
        for &i in &indices {
            b.extend_from_slice(&i.to_le_bytes());
        }
        b
    };

    json_object(&[
        ("v", Some(format!("\"{}\"", BASE64.encode(&pos_bytes)))),
        ("i", Some(format!("\"{}\"", BASE64.encode(&idx_bytes)))),
        (
            "it",
            Some(if use_u16 { "\"u16\"" } else { "\"u32\"" }.to_string()),
        ),
        (
            "c",
            if uniform {
                None
            } else {
                Some(format!("\"{}\"", BASE64.encode(&colors)))
            },
        ),
        (
            "u",
            if uniform {
                Some(json_array(
                    first_col.iter().map(|v| json_number(f64::from(*v))),
                ))
            } else {
                None
            },
        ),
    ])
}

fn pack_spheres_b64(items: &[SphereInst], rebase: Rebase) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    // 20 bytes per sphere: f32x4 (cx, cy, cz, r_data) + u8x4 rgba
    let mut bytes = Vec::with_capacity(items.len() * 20);
    for s in items {
        let c = rebase.local(s.center);
        for v in c {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&(s.radius as f32).to_le_bytes());
        bytes.extend_from_slice(&s.color);
    }
    Some(format!("\"{}\"", BASE64.encode(&bytes)))
}

fn pack_segments_b64(items: &[SegmentInst], rebase: Rebase) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    // 32 bytes per cylinder/cone: f32x3 a + f32x3 b + f32 r_data + u8x4 rgba
    let mut bytes = Vec::with_capacity(items.len() * 32);
    for seg in items {
        let a = rebase.local(seg.a);
        let b = rebase.local(seg.b);
        for v in a {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        for v in b {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&(seg.radius as f32).to_le_bytes());
        bytes.extend_from_slice(&seg.color);
    }
    Some(format!("\"{}\"", BASE64.encode(&bytes)))
}

fn pack_cuboids_b64(items: &[CuboidInst], rebase: Rebase) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    // 28 bytes per cuboid: f32x3 min + f32x3 max + u8x4 rgba
    let mut bytes = Vec::with_capacity(items.len() * 28);
    for b in items {
        let lo = rebase.local(b.min);
        let hi = rebase.local(b.max);
        for v in lo {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        for v in hi {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&b.color);
    }
    Some(format!("\"{}\"", BASE64.encode(&bytes)))
}

fn pack_points_b64(items: &[PointInst], rebase: Rebase) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    // 20 bytes per point: f32x3 pos + f32 sizePx + u8x4 rgba
    let mut bytes = Vec::with_capacity(items.len() * 20);
    for d in items {
        let p = rebase.local(d.pos);
        for v in p {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&(d.size_px as f32).to_le_bytes());
        bytes.extend_from_slice(&d.color);
    }
    Some(format!("\"{}\"", BASE64.encode(&bytes)))
}

/// Packs all extracted geometry (meshes, indexed lines, instanced primitives) into JSON fields.
pub(super) struct PackedGeometryJson {
    pub origin: String,
    pub scale: String,
    pub mesh: String,
    pub lines: String,
    pub inst: Option<String>,
}

pub(super) fn pack_geometry(
    extract: &Extract,
    ranges: [(f64, f64); 3],
    box_ratios: [f64; 3],
) -> PackedGeometryJson {
    let rebase = Rebase::from_ranges(ranges);
    let (opaque, alpha) = build_packed_meshes(extract, rebase, ranges, box_ratios);
    let mesh = if opaque.is_empty() && alpha.is_empty() {
        "null".to_string()
    } else {
        json_object(&[
            ("opaque", (!opaque.is_empty()).then(|| opaque.to_json())),
            ("alpha", (!alpha.is_empty()).then(|| alpha.to_json())),
        ])
    };
    let lines = pack_lines_json(&extract.lines, rebase);

    let spheres = pack_spheres_b64(&extract.spheres, rebase);
    let cylinders = pack_segments_b64(&extract.cylinders, rebase);
    let cones = pack_segments_b64(&extract.cones, rebase);
    let cuboids = pack_cuboids_b64(&extract.cuboids, rebase);
    let points = pack_points_b64(&extract.dots, rebase);

    let inst = if spheres.is_some()
        || cylinders.is_some()
        || cones.is_some()
        || cuboids.is_some()
        || points.is_some()
    {
        Some(json_object(&[
            ("spheres", spheres),
            ("cylinders", cylinders),
            ("cones", cones),
            ("cuboids", cuboids),
            ("points", points),
        ]))
    } else {
        None
    };

    PackedGeometryJson {
        origin: json_array(rebase.origin.into_iter().map(json_number)),
        scale: json_array(rebase.scale.into_iter().map(json_number)),
        mesh,
        lines,
        inst,
    }
}
