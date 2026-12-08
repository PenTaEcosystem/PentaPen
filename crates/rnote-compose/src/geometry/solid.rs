//! Solids in space (hình không gian), drawn the way school books draw them: a parallel
//! (oblique) projection where width stays as it is, height goes up and depth goes up and to the
//! right at 45°, shortened by half. Edges and arcs hidden behind the solid are dashed.
//!
//! A polyhedron keeps four of its vertices free: the others follow them (see
//! [`Derivation::Frame`]), so dragging a free vertex still shows a prism, a pyramid, a box...

use super::MathFigure;
use super::derive::Derivation;
use super::entity::{GeomEllipse, LineStyle, PointId};
use p2d::math::Vector2;
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_4, PI, TAU};

/// How much depth is shortened.
const DEPTH_SCALE: f64 = 0.5;
/// Angle the depth axis makes with the horizontal on the page.
const DEPTH_ANGLE: f64 = FRAC_PI_4;

/// The kinds of solids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolidKind {
    /// Hình lập phương ABCD.A'B'C'D'
    Cube,
    /// Hình hộp chữ nhật ABCD.A'B'C'D'
    Cuboid,
    /// Hình lăng trụ tam giác ABC.A'B'C'
    TriangularPrism,
    /// Tứ diện ABCD (A on top)
    Tetrahedron,
    /// Hình chóp tam giác S.ABC
    TriangularPyramid,
    /// Hình chóp tứ giác S.ABCD
    SquarePyramid,
    /// Hình nón, apex S, base center O
    Cone,
    /// Hình trụ, base centers O and O'
    Cylinder,
    /// Mặt cầu, center O
    Sphere,
}

impl SolidKind {
    /// All kinds.
    pub const ALL: [SolidKind; 9] = [
        Self::Cube,
        Self::Cuboid,
        Self::TriangularPrism,
        Self::Tetrahedron,
        Self::TriangularPyramid,
        Self::SquarePyramid,
        Self::Cone,
        Self::Cylinder,
        Self::Sphere,
    ];

    /// The names its points get, in order.
    pub fn default_names(self) -> Vec<&'static str> {
        match self {
            Self::Cube | Self::Cuboid => vec!["A", "B", "C", "D", "A'", "B'", "C'", "D'"],
            Self::TriangularPrism => vec!["A", "B", "C", "A'", "B'", "C'"],
            Self::Tetrahedron => vec!["A", "B", "C", "D"],
            Self::TriangularPyramid => vec!["S", "A", "B", "C"],
            Self::SquarePyramid => vec!["S", "A", "B", "C", "D"],
            Self::Cone => vec!["S", "O"],
            Self::Cylinder => vec!["O", "O'"],
            Self::Sphere => vec!["O"],
        }
    }

    /// Whether its sides are flat (a polyhedron), not round.
    pub fn is_polyhedron(self) -> bool {
        !matches!(self, Self::Cone | Self::Cylinder | Self::Sphere)
    }
}

/// Where the apex of a pyramid stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApexFoot {
    /// Above the center of the base (regular pyramid)
    #[default]
    Center,
    /// Above the first base vertex: SA ⊥ (base)
    FirstVertex,
}

/// What to build.
#[derive(Debug, Clone, PartialEq)]
pub struct SolidSpec {
    /// The kind of solid
    pub kind: SolidKind,
    /// Point names, in the order of [`SolidKind::default_names`]; missing ones get the defaults
    pub names: Vec<String>,
    /// Where a pyramid's apex stands
    pub apex: ApexFoot,
    /// Name of the foot of the height (the base center), drawn with the dashed height; None: not drawn
    pub foot: Option<String>,
    /// Draw the base diagonals (dashed where hidden)
    pub diagonals: bool,
}

impl SolidSpec {
    /// A solid with the default names, apex over the base center, no height or diagonals.
    pub fn new(kind: SolidKind) -> Self {
        Self {
            kind,
            names: Vec::new(),
            apex: ApexFoot::Center,
            foot: None,
            diagonals: false,
        }
    }

    fn name(&self, i: usize) -> String {
        self.names
            .get(i)
            .filter(|n| !n.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| self.kind.default_names()[i].to_string())
    }
}

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn det(a: V3, b: V3, c: V3) -> f64 {
    dot(a, cross(b, c))
}

/// x to the right, y into the page (depth), z up -> page coordinates (y down).
fn project(p: V3) -> Vector2 {
    Vector2::new(
        p[0] + DEPTH_SCALE * DEPTH_ANGLE.cos() * p[1],
        -(p[2] + DEPTH_SCALE * DEPTH_ANGLE.sin() * p[1]),
    )
}

/// The direction the projection looks in: it projects to a single point.
fn view_dir() -> V3 {
    [
        -DEPTH_SCALE * DEPTH_ANGLE.cos(),
        1.0,
        -DEPTH_SCALE * DEPTH_ANGLE.sin(),
    ]
}

/// A convex polyhedron: vertices, faces (vertex indices around each face) and extra
/// segments inside or on it (heights, diagonals) given by vertex indices.
struct Polyhedron {
    verts: Vec<V3>,
    faces: Vec<Vec<usize>>,
}

impl Polyhedron {
    fn centroid(&self) -> V3 {
        let n = self.verts.len() as f64;
        mul(self.verts.iter().fold([0.0; 3], |s, &v| add(s, v)), 1.0 / n)
    }

    /// Whether each face is turned towards the viewer.
    fn front_faces(&self) -> Vec<bool> {
        let c = self.centroid();
        self.faces
            .iter()
            .map(|f| {
                let (p0, p1, p2) = (self.verts[f[0]], self.verts[f[1]], self.verts[f[2]]);
                let mut n = cross(sub(p1, p0), sub(p2, p0));
                let fc = mul(
                    f.iter().fold([0.0; 3], |s, &i| add(s, self.verts[i])),
                    1.0 / f.len() as f64,
                );
                if dot(n, sub(fc, c)) < 0.0 {
                    n = mul(n, -1.0);
                }
                dot(n, view_dir()) < 0.0
            })
            .collect()
    }

    /// The edges, each with whether it is hidden (all faces along it turn away from the viewer).
    fn edges(&self) -> Vec<(usize, usize, bool)> {
        let front = self.front_faces();
        let mut edges: Vec<(usize, usize, bool)> = Vec::new();
        for (fi, f) in self.faces.iter().enumerate() {
            for k in 0..f.len() {
                let (a, b) = (f[k], f[(k + 1) % f.len()]);
                let (a, b) = (a.min(b), a.max(b));
                match edges.iter_mut().find(|e| (e.0, e.1) == (a, b)) {
                    Some(e) => e.2 &= !front[fi],
                    None => edges.push((a, b, !front[fi])),
                }
            }
        }
        edges
    }

    /// Whether the segment between two points inside or on the solid is hidden: it is unless it
    /// lies on a front face.
    fn segment_hidden(&self, p: V3, q: V3) -> bool {
        let front = self.front_faces();
        !self.faces.iter().zip(front).any(|(f, is_front)| {
            is_front && {
                let (p0, p1, p2) = (self.verts[f[0]], self.verts[f[1]], self.verts[f[2]]);
                let n = cross(sub(p1, p0), sub(p2, p0));
                let len = dot(n, n).sqrt();
                (dot(n, sub(p, p0)) / len).abs() < 1e-9 && (dot(n, sub(q, p0)) / len).abs() < 1e-9
            }
        })
    }
}

/// The vertices of each polyhedron, in the order of its names, and its faces.
fn polyhedron(spec: &SolidSpec) -> Polyhedron {
    // Triangle base: A at the back left, B in front, C at the back right, so AC is the hidden side
    let tri = [[0.0, 0.7, 0.0], [0.45, 0.0, 0.0], [1.3, 0.7, 0.0]];
    let apex_over = |base: &[V3], h: f64| -> V3 {
        let p = match spec.apex {
            ApexFoot::FirstVertex => base[0],
            ApexFoot::Center => mul(
                base.iter().fold([0.0; 3], |s, &v| add(s, v)),
                1.0 / base.len() as f64,
            ),
        };
        [p[0], p[1], h]
    };
    match spec.kind {
        SolidKind::Cube | SolidKind::Cuboid => {
            let (w, d, h) = if spec.kind == SolidKind::Cube {
                (1.0, 1.0, 1.0)
            } else {
                (1.6, 1.0, 1.0)
            };
            let bottom = [[0.0, 0.0, 0.0], [w, 0.0, 0.0], [w, d, 0.0], [0.0, d, 0.0]];
            let mut verts = bottom.to_vec();
            verts.extend(bottom.iter().map(|v| [v[0], v[1], h]));
            Polyhedron {
                verts,
                faces: vec![
                    vec![0, 1, 2, 3],
                    vec![4, 5, 6, 7],
                    vec![0, 1, 5, 4],
                    vec![1, 2, 6, 5],
                    vec![2, 3, 7, 6],
                    vec![3, 0, 4, 7],
                ],
            }
        }
        SolidKind::TriangularPrism => {
            let mut verts = tri.to_vec();
            verts.extend(tri.iter().map(|v| [v[0], v[1], 1.3]));
            Polyhedron {
                verts,
                faces: vec![
                    vec![0, 1, 2],
                    vec![3, 4, 5],
                    vec![0, 1, 4, 3],
                    vec![1, 2, 5, 4],
                    vec![2, 0, 3, 5],
                ],
            }
        }
        SolidKind::Tetrahedron | SolidKind::TriangularPyramid => {
            // The apex comes first in both: A of ABCD, S of S.ABC
            let mut verts = vec![apex_over(&tri, 1.4)];
            verts.extend(tri);
            Polyhedron {
                verts,
                faces: vec![vec![1, 2, 3], vec![0, 1, 2], vec![0, 2, 3], vec![0, 3, 1]],
            }
        }
        SolidKind::SquarePyramid => {
            let base = [
                [0.0, 0.0, 0.0],
                [1.2, 0.0, 0.0],
                [1.2, 1.2, 0.0],
                [0.0, 1.2, 0.0],
            ];
            let mut verts = vec![apex_over(&base, 1.5)];
            verts.extend(base);
            Polyhedron {
                verts,
                faces: vec![
                    vec![1, 2, 3, 4],
                    vec![0, 1, 2],
                    vec![0, 2, 3],
                    vec![0, 3, 4],
                    vec![0, 4, 1],
                ],
            }
        }
        SolidKind::Cone | SolidKind::Cylinder | SolidKind::Sphere => unreachable!(),
    }
}

/// Indices of the base vertices of a polyhedron (for its center and diagonals).
fn base_indices(kind: SolidKind) -> Vec<usize> {
    match kind {
        SolidKind::Cube | SolidKind::Cuboid => vec![0, 1, 2, 3],
        SolidKind::TriangularPrism => vec![0, 1, 2],
        SolidKind::Tetrahedron | SolidKind::TriangularPyramid => vec![1, 2, 3],
        SolidKind::SquarePyramid => vec![1, 2, 3, 4],
        _ => vec![],
    }
}

/// Maps the projected drawing into the box `lo`..`hi`: stretched to fill it, or with its own
/// proportions (centered) when `keep_proportions`. Any such map of a parallel projection is
/// again the parallel projection of a solid of the same kind.
struct Fit {
    offset: Vector2,
    scale: Vector2,
}

impl Fit {
    fn new(pts: &[Vector2], lo: Vector2, hi: Vector2, keep_proportions: bool) -> Self {
        let mut min = pts[0];
        let mut max = pts[0];
        for p in pts {
            min = min.min(*p);
            max = max.max(*p);
        }
        let size = (max - min).max(Vector2::splat(1e-9));
        let target = (hi - lo).max(Vector2::splat(1.0));
        let mut scale = target / size;
        if keep_proportions {
            let s = scale.x.min(scale.y);
            scale = Vector2::splat(s);
        }
        let center = (lo + hi) * 0.5;
        Self {
            offset: center - (min + max) * 0.5 * scale,
            scale,
        }
    }

    fn map(&self, p: Vector2) -> Vector2 {
        self.offset + p * self.scale
    }
}

/// Four vertices (indices) no three of them on a line and not all in a plane, searched in order.
fn free_basis(verts: &[V3]) -> [usize; 4] {
    let o = 0;
    let a = (1..verts.len())
        .find(|&i| dot(sub(verts[i], verts[o]), sub(verts[i], verts[o])) > 1e-12)
        .unwrap();
    let b = (1..verts.len())
        .find(|&i| {
            let c = cross(sub(verts[a], verts[o]), sub(verts[i], verts[o]));
            dot(c, c) > 1e-12
        })
        .unwrap();
    let c = (1..verts.len())
        .find(|&i| {
            det(
                sub(verts[a], verts[o]),
                sub(verts[b], verts[o]),
                sub(verts[i], verts[o]),
            )
            .abs()
                > 1e-12
        })
        .unwrap();
    [o, a, b, c]
}

/// Coordinates (u, v, w) of p in the frame o + u·(a−o) + v·(b−o) + w·(c−o).
fn frame_coords(p: V3, o: V3, a: V3, b: V3, c: V3) -> (f64, f64, f64) {
    let (ea, eb, ec, ep) = (sub(a, o), sub(b, o), sub(c, o), sub(p, o));
    let d = det(ea, eb, ec);
    (
        det(ep, eb, ec) / d,
        det(ea, ep, ec) / d,
        det(ea, eb, ep) / d,
    )
}

impl MathFigure {
    /// Draw a solid into the box `lo`..`hi` (a click-sized box gets a default size).
    /// Returns the ids of its named points, in the order of its names.
    pub fn build_solid(
        &mut self,
        spec: &SolidSpec,
        lo: Vector2,
        hi: Vector2,
        keep_proportions: bool,
    ) -> Vec<PointId> {
        self.spatial = true;
        if spec.kind.is_polyhedron() {
            self.build_polyhedron(spec, lo, hi, keep_proportions)
        } else {
            self.build_round_solid(spec, lo, hi, keep_proportions)
        }
    }

    fn build_polyhedron(
        &mut self,
        spec: &SolidSpec,
        lo: Vector2,
        hi: Vector2,
        keep_proportions: bool,
    ) -> Vec<PointId> {
        let poly = polyhedron(spec);
        let page: Vec<Vector2> = poly.verts.iter().map(|&v| project(v)).collect();
        let fit = Fit::new(&page, lo, hi, keep_proportions);
        let ids: Vec<PointId> = page
            .iter()
            .enumerate()
            .map(|(i, &p)| self.add_point(fit.map(p), Some(spec.name(i))))
            .collect();
        for (a, b, hidden) in poly.edges() {
            let l = self.add_segment(ids[a], ids[b]);
            if hidden {
                self.lines.get_mut(&l).unwrap().style = LineStyle::Dashed;
            }
        }

        // Four vertices stay free, the others follow them
        let [o, a, b, c] = free_basis(&poly.verts);
        let frame = |p: V3| {
            let (u, v, w) = frame_coords(
                p,
                poly.verts[o],
                poly.verts[a],
                poly.verts[b],
                poly.verts[c],
            );
            Derivation::Frame {
                o: ids[o],
                a: ids[a],
                b: ids[b],
                c: ids[c],
                u,
                v,
                w,
            }
        };
        for (i, &v) in poly.verts.iter().enumerate() {
            if ![o, a, b, c].contains(&i) {
                self.derive(ids[i], frame(v));
            }
        }

        let base = base_indices(spec.kind);
        let inner = |fig: &mut MathFigure, p: usize, q: usize| {
            let hidden = poly.segment_hidden(poly.verts[p], poly.verts[q]);
            let l = fig.add_segment(ids[p], ids[q]);
            if hidden {
                fig.lines.get_mut(&l).unwrap().style = LineStyle::Dashed;
            }
        };
        if spec.diagonals && base.len() == 4 {
            inner(&mut *self, base[0], base[2]);
            inner(&mut *self, base[1], base[3]);
        }
        if let Some(foot) = spec.foot.as_ref().filter(|f| !f.trim().is_empty()) {
            // The center of the base; for a pyramid the height from the apex ends there
            let center = mul(
                base.iter().fold([0.0; 3], |s, &i| add(s, poly.verts[i])),
                1.0 / base.len() as f64,
            );
            let pyramid = matches!(
                spec.kind,
                SolidKind::SquarePyramid | SolidKind::TriangularPyramid | SolidKind::Tetrahedron
            );
            let foot_3d = if pyramid && spec.apex == ApexFoot::FirstVertex {
                None // the height is the edge SA itself
            } else {
                Some(center)
            };
            if let Some(f) = foot_3d {
                let id = self.add_point(fit.map(project(f)), Some(foot.clone()));
                self.derive(id, frame(f));
                if pyramid {
                    let l = self.add_segment(ids[0], id);
                    self.lines.get_mut(&l).unwrap().style = LineStyle::Dashed;
                }
            }
        }
        ids
    }

    fn build_round_solid(
        &mut self,
        spec: &SolidSpec,
        lo: Vector2,
        hi: Vector2,
        keep_proportions: bool,
    ) -> Vec<PointId> {
        let (c, s) = (
            DEPTH_SCALE * DEPTH_ANGLE.cos(),
            DEPTH_SCALE * DEPTH_ANGLE.sin(),
        );
        let r = 1.0;
        let o3 = [0.0, 0.0, 0.0];
        let a3 = [r, 0.0, 0.0];
        let b3 = [0.0, r, 0.0];
        let height = match spec.kind {
            SolidKind::Cone => 2.0,
            SolidKind::Cylinder => 1.8,
            _ => 0.0,
        };
        let top3 = [0.0, 0.0, height];

        if spec.kind == SolidKind::Sphere {
            // Outline circle with the equator, its back half dashed. The unnamed point on the
            // circle sets the radius, as with a circle drawn by its center and a point.
            let center = (lo + hi) * 0.5;
            let radius = ((hi - lo).x.min((hi - lo).y) * 0.5).max(10.0);
            let o = self.add_point(center, Some(spec.name(0)));
            let ea = self.add_point(center + Vector2::new(radius, 0.0), None);
            let eb = self.add_point(center + Vector2::new(0.0, radius * 0.35), None);
            self.points.get_mut(&eb).unwrap().visible = false;
            self.derive_affine(eb, o, ea);
            self.add_circle_through(o, ea);
            self.ellipses.push(GeomEllipse {
                center: o,
                end_a: ea,
                end_b: eb,
                hidden: Some([PI, TAU]),
                style: LineStyle::Solid,
                hidden_style: LineStyle::Dashed,
                visible: true,
            });
            return vec![o];
        }

        // Base ellipse params seen from the side: where the outline touches the base
        let (hidden, touch): (Option<[f64; 2]>, Vec<f64>) = match spec.kind {
            SolidKind::Cylinder => {
                // Side normal (cos t, sin t, 0) faces away where sin t − c·cos t > 0
                let t1 = c.atan();
                (Some([t1, t1 + PI]), vec![t1, t1 + PI])
            }
            _ => {
                // Cone side normal ∝ (h cos t, h sin t, r): away where h(sin t − c cos t) > r·s
                let big_r = (1.0 + c * c).sqrt();
                let q = r * s / (height * big_r);
                if q.abs() < 1.0 {
                    let phi = c.atan();
                    let t1 = phi + q.asin();
                    let t2 = phi + PI - q.asin();
                    (Some([t1, t2]), vec![t1, t2])
                } else {
                    (None, vec![])
                }
            }
        };

        let ellipse_pts = |center: V3| -> Vec<Vector2> {
            (0..64)
                .map(|i| {
                    let t = TAU * i as f64 / 64.0;
                    project(add(
                        center,
                        add(mul(sub(a3, o3), t.cos()), mul(sub(b3, o3), t.sin())),
                    ))
                })
                .collect()
        };
        let mut all = ellipse_pts(o3);
        all.extend(ellipse_pts(top3));
        all.push(project(top3));
        let fit = Fit::new(&all, lo, hi, keep_proportions);
        let at = |p: V3| fit.map(project(p));

        let cone = spec.kind == SolidKind::Cone;
        let o = self.add_point(at(o3), Some(spec.name(usize::from(cone))));
        let ea = self.add_point(at(a3), None);
        let eb = self.add_point(at(b3), None);
        for id in [ea, eb] {
            self.points.get_mut(&id).unwrap().visible = false;
        }
        let top = self.add_point(at(top3), Some(spec.name(usize::from(!cone))));
        // O and the top stay free; the base follows them, turning and growing with the axis
        self.derive_affine(ea, o, top);
        self.derive_affine(eb, o, ea);
        // The depth semi-diameter follows the width one when the figure is turned or resized
        let frame2 = |p: PointId, q: PointId, r: PointId, u: f64, v: f64| Derivation::Frame {
            o: p,
            a: q,
            b: r,
            c: p,
            u,
            v,
            w: 0.0,
        };
        self.ellipses.push(GeomEllipse {
            center: o,
            end_a: ea,
            end_b: eb,
            hidden,
            style: LineStyle::Solid,
            hidden_style: LineStyle::Dashed,
            visible: true,
        });
        // The axis (height), inside the solid
        let axis = self.add_segment(top, o);
        self.lines.get_mut(&axis).unwrap().style = LineStyle::Dashed;

        let touch_pts: Vec<PointId> = touch
            .iter()
            .map(|&t| {
                let p3 = add(mul(a3, t.cos()), mul(b3, t.sin()));
                let id = self.add_point(at(p3), None);
                self.points.get_mut(&id).unwrap().visible = false;
                self.derive(id, frame2(o, ea, eb, t.cos(), t.sin()));
                id
            })
            .collect();

        match spec.kind {
            SolidKind::Cylinder => {
                // Top base: the bottom one moved up to O'
                let ta = self.add_point(at(add(a3, top3)), None);
                let tb = self.add_point(at(add(b3, top3)), None);
                for (id, end) in [(ta, ea), (tb, eb)] {
                    self.points.get_mut(&id).unwrap().visible = false;
                    self.derive(id, frame2(o, end, top, 1.0, 1.0));
                }
                self.ellipses.push(GeomEllipse {
                    center: top,
                    end_a: ta,
                    end_b: tb,
                    hidden: None,
                    style: LineStyle::Solid,
                    hidden_style: LineStyle::Dashed,
                    visible: true,
                });
                for &p in &touch_pts {
                    let pos = self.points[&p].pos + (self.points[&top].pos - self.points[&o].pos);
                    let q = self.add_point(pos, None);
                    self.points.get_mut(&q).unwrap().visible = false;
                    self.derive(q, frame2(o, p, top, 1.0, 1.0));
                    self.add_segment(p, q);
                }
            }
            _ => {
                for &p in &touch_pts {
                    self.add_segment(top, p);
                }
            }
        }
        vec![top, o]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::Shapeable;

    fn hidden_edges(fig: &MathFigure) -> Vec<String> {
        let name = |id: &PointId| fig.points[id].label.clone().unwrap_or_default();
        let mut v: Vec<String> = fig
            .lines
            .values()
            .filter(|l| l.style == LineStyle::Dashed)
            .map(|l| {
                let mut e = [name(&l.p1), name(&l.p2)];
                e.sort();
                e.concat()
            })
            .collect();
        v.sort();
        v
    }

    fn build(kind: SolidKind) -> MathFigure {
        let mut fig = MathFigure::new();
        fig.build_solid(
            &SolidSpec::new(kind),
            Vector2::new(0.0, 0.0),
            Vector2::new(300.0, 240.0),
            false,
        );
        fig
    }

    #[test]
    fn textbook_hidden_edges() {
        // The back left vertex D and its three edges are hidden
        assert_eq!(
            hidden_edges(&build(SolidKind::Cube)),
            ["AD", "CD", "DD'"].map(String::from)
        );
        assert_eq!(
            hidden_edges(&build(SolidKind::SquarePyramid)),
            ["AD", "CD", "DS"].map(String::from)
        );
        // Prism and pyramid on a triangle: the back side AC
        assert_eq!(
            hidden_edges(&build(SolidKind::TriangularPrism)),
            ["AC"].map(String::from)
        );
        assert_eq!(
            hidden_edges(&build(SolidKind::TriangularPyramid)),
            ["AC"].map(String::from)
        );
        assert_eq!(
            hidden_edges(&build(SolidKind::Tetrahedron)),
            ["BD"].map(String::from)
        );
    }

    #[test]
    fn solids_fill_the_box_and_are_spatial() {
        for kind in SolidKind::ALL {
            let fig = build(kind);
            assert!(fig.spatial, "{kind:?}");
            let b = fig.bounds();
            assert!(b.mins.x >= -1.0 && b.mins.y >= -1.0, "{kind:?} {b:?}");
            assert!(b.maxs.x <= 301.0 && b.maxs.y <= 241.0, "{kind:?} {b:?}");
            for name in kind.default_names() {
                assert!(fig.find_point_by_label(name).is_some(), "{kind:?} {name}");
            }
        }
    }

    #[test]
    fn a_dragged_cube_stays_a_parallelepiped() {
        let mut fig = build(SolidKind::Cube);
        let p = |fig: &MathFigure, n: &str| fig.points[&fig.find_point_by_label(n).unwrap()].pos;
        let free = fig
            .points
            .keys()
            .copied()
            .find(|&id| !fig.is_derived(id))
            .unwrap();
        fig.drag_point(free, Vector2::new(-40.0, 380.0));
        // Opposite edges stay parallel and equal: AB = DC = A'B' = D'C'
        let ab = p(&fig, "B") - p(&fig, "A");
        for (x, y) in [("D", "C"), ("A'", "B'"), ("D'", "C'")] {
            assert!((p(&fig, y) - p(&fig, x) - ab).length() < 1e-6, "{x}{y}");
        }
        let aa = p(&fig, "A'") - p(&fig, "A");
        for (x, y) in [("B", "B'"), ("C", "C'"), ("D", "D'")] {
            assert!((p(&fig, y) - p(&fig, x) - aa).length() < 1e-6, "{x}{y}");
        }
    }

    #[test]
    fn pyramid_height_and_diagonals() {
        let mut fig = MathFigure::new();
        let spec = SolidSpec {
            foot: Some("O".into()),
            diagonals: true,
            ..SolidSpec::new(SolidKind::SquarePyramid)
        };
        fig.build_solid(&spec, Vector2::ZERO, Vector2::new(300.0, 300.0), false);
        let p = |n: &str| fig.points[&fig.find_point_by_label(n).unwrap()].pos;
        // O is the middle of both diagonals
        assert!((p("O") - (p("A") + p("C")) * 0.5).length() < 1e-6);
        assert!((p("O") - (p("B") + p("D")) * 0.5).length() < 1e-6);
        // The height SO and the base diagonals are hidden inside
        let hidden = hidden_edges(&fig);
        for e in ["AC", "BD", "OS"] {
            assert!(hidden.contains(&e.to_string()), "{e} in {hidden:?}");
        }

        // SA ⊥ (ABCD): S right above A
        let mut fig = MathFigure::new();
        let spec = SolidSpec {
            apex: ApexFoot::FirstVertex,
            ..SolidSpec::new(SolidKind::SquarePyramid)
        };
        fig.build_solid(&spec, Vector2::ZERO, Vector2::new(300.0, 300.0), false);
        let p = |n: &str| fig.points[&fig.find_point_by_label(n).unwrap()].pos;
        assert!((p("S").x - p("A").x).abs() < 1e-6);
    }

    #[test]
    fn round_solids_have_half_hidden_bases() {
        for kind in [SolidKind::Cone, SolidKind::Cylinder, SolidKind::Sphere] {
            let fig = build(kind);
            let base = &fig.ellipses[0];
            let [from, to] = base.hidden.unwrap();
            assert!(to > from && to - from < TAU, "{kind:?}");
            // The front of the base (towards the viewer) is drawn solid
            assert!(
                !base.is_hidden(3.0 * PI / 2.0) || kind == SolidKind::Sphere,
                "{kind:?}"
            );
        }
        let cyl = build(SolidKind::Cylinder);
        assert_eq!(cyl.ellipses.len(), 2);
        // Two outline lines plus the dashed axis
        assert_eq!(cyl.lines.len(), 3);
        let cone = build(SolidKind::Cone);
        assert_eq!(cone.lines.len(), 3);
    }

    #[test]
    fn round_solids_follow_their_axis() {
        let mut fig = build(SolidKind::Cylinder);
        let o = fig.find_point_by_label("O").unwrap();
        let top = fig.find_point_by_label("O'").unwrap();
        let p = |fig: &MathFigure, id: PointId| fig.points[&id].pos;
        let radius = |fig: &MathFigure| (p(fig, fig.ellipses[0].end_a) - p(fig, o)).length();
        let ratio = radius(&fig) / (p(&fig, top) - p(&fig, o)).length();
        fig.drag_point(o, p(&fig, o) + Vector2::new(30.0, 60.0));
        // Same proportions, the top base is the bottom one moved along the axis
        let ratio2 = radius(&fig) / (p(&fig, top) - p(&fig, o)).length();
        assert!((ratio - ratio2).abs() < 1e-9);
        let shift = p(&fig, top) - p(&fig, o);
        let (b, t) = (&fig.ellipses[0], &fig.ellipses[1]);
        assert!((p(&fig, t.end_a) - p(&fig, b.end_a) - shift).length() < 1e-6);
        assert!((p(&fig, t.end_b) - p(&fig, b.end_b) - shift).length() < 1e-6);
        // The outline lines still touch the base where they did
        for l in fig.lines.values().filter(|l| l.style == LineStyle::Solid) {
            assert!((p(&fig, l.p2) - p(&fig, l.p1) - shift).length() < 1e-6);
        }
    }
}
