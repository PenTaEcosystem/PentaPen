use super::construction::{
    circle_circle_intersection, line_circle_intersection, line_line_intersection,
    tangents_from_point_to_circle,
};
use super::derive::{Derivation, Derived};
use super::entity::{
    CircleId, ConstraintId, GeomCircle, GeomEllipse, GeomLine, GeomPoint, LineId, LineStyle,
    LineType, PointId, RightAngleMark,
};
use super::solver::{Constraint, ConstraintSolver};
use super::triangle::{Triangle, TriangleCenterType};
use crate::Transformable;
use crate::ext::DPose2Ext;
use crate::shapes::Shapeable;
use kurbo::Shape;
use p2d::bounding_volume::{Aabb, BoundingVolume};
use p2d::glamx::prelude::DPose2;
use p2d::math::Vector2;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A mathematical geometric figure with entities (points, lines, circles) and constraints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename = "mathfigure")]
pub struct MathFigure {
    /// Points in the figure
    pub points: HashMap<PointId, GeomPoint>,
    /// Lines, rays and segments
    pub lines: HashMap<LineId, GeomLine>,
    /// Circles
    pub circles: HashMap<CircleId, GeomCircle>,
    /// Right angle marks at perpendicular corners
    pub right_angles: Vec<RightAngleMark>,
    /// Active geometric constraints
    pub constraints: Vec<Constraint>,
    /// Counter for unique PointId
    pub next_point_id: usize,
    /// Counter for unique LineId
    pub next_line_id: usize,
    /// Counter for unique CircleId
    pub next_circle_id: usize,
    /// Counter for unique ConstraintId
    pub next_constraint_id: usize,
    /// Constructed points and the rule they follow when other points move
    pub derived: Vec<Derived>,
    /// Ellipses (projected circles: bases of cones and cylinders, the equator of a sphere)
    pub ellipses: Vec<GeomEllipse>,
    /// The drawing of a solid in space: its edges crossing on the page do not meet,
    /// so no intersection points or triangle centers are added automatically
    pub spatial: bool,
}

impl Default for MathFigure {
    fn default() -> Self {
        Self {
            points: HashMap::new(),
            lines: HashMap::new(),
            circles: HashMap::new(),
            right_angles: Vec::new(),
            constraints: Vec::new(),
            next_point_id: 1,
            next_line_id: 1,
            next_circle_id: 1,
            next_constraint_id: 1,
            derived: Vec::new(),
            ellipses: Vec::new(),
            spatial: false,
        }
    }
}

impl MathFigure {
    /// Create a new empty math figure.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a point at (pos.x, pos.y) with optional label.
    pub fn add_point(&mut self, pos: Vector2, label: Option<String>) -> PointId {
        let id = PointId(self.next_point_id);
        self.next_point_id += 1;
        self.points.insert(id, GeomPoint::new(id, pos, label));
        id
    }

    /// Add a line segment between p1 and p2.
    pub fn add_segment(&mut self, p1: PointId, p2: PointId) -> LineId {
        let id = LineId(self.next_line_id);
        self.next_line_id += 1;
        self.lines.insert(id, GeomLine::new_segment(id, p1, p2));
        id
    }

    /// Add an auxiliary (dashed) line between p1 and p2.
    pub fn add_auxiliary_line(&mut self, p1: PointId, p2: PointId, line_type: LineType) -> LineId {
        let id = LineId(self.next_line_id);
        self.next_line_id += 1;
        self.lines
            .insert(id, GeomLine::new_auxiliary(id, p1, p2, line_type));
        id
    }

    /// Add a circle with center and fixed radius.
    pub fn add_circle_radius(&mut self, center: PointId, radius: f64) -> CircleId {
        let id = CircleId(self.next_circle_id);
        self.next_circle_id += 1;
        self.circles
            .insert(id, GeomCircle::new_with_radius(id, center, radius));
        id
    }

    /// Add a circle defined by center and passing through point `through`.
    pub fn add_circle_through(&mut self, center: PointId, through: PointId) -> CircleId {
        let c_pos = self.points.get(&center).map(|p| p.pos).unwrap_or_default();
        let t_pos = self.points.get(&through).map(|p| p.pos).unwrap_or_default();
        let r = (t_pos - c_pos).length();

        let id = CircleId(self.next_circle_id);
        self.next_circle_id += 1;
        self.circles
            .insert(id, GeomCircle::new_through_point(id, center, through, r));
        id
    }

    /// Add a right angle visual glyph at vertex between arm1 and arm2.
    pub fn add_right_angle(&mut self, vertex: PointId, arm1: PointId, arm2: PointId, size: f64) {
        // Degenerate (a foot landing on a vertex) or already marked: nothing to draw
        if vertex == arm1 || vertex == arm2 || self.right_angles.iter().any(|m| m.vertex == vertex)
        {
            return;
        }
        self.right_angles.push(RightAngleMark {
            vertex,
            arm1,
            arm2,
            size,
        });
    }

    /// Add a geometric constraint.
    pub fn add_constraint(&mut self, constraint: Constraint) -> ConstraintId {
        let cid = constraint.id();
        self.constraints.push(constraint);
        cid
    }

    /// Allocate a new ConstraintId.
    pub fn next_constraint_id(&mut self) -> ConstraintId {
        let id = ConstraintId(self.next_constraint_id);
        self.next_constraint_id += 1;
        id
    }

    /// Helper to construct a triangle ABC with 3 sides.
    pub fn build_triangle(
        &mut self,
        a: Vector2,
        b: Vector2,
        c: Vector2,
        labels: Option<[&str; 3]>,
    ) -> (PointId, PointId, PointId, LineId, LineId, LineId) {
        let (la, lb, lc) = match labels {
            Some([x, y, z]) => (
                Some(x.to_string()),
                Some(y.to_string()),
                Some(z.to_string()),
            ),
            None => (
                Some("A".to_string()),
                Some("B".to_string()),
                Some("C".to_string()),
            ),
        };

        let pa = self.add_point(a, la);
        let pb = self.add_point(b, lb);
        let pc = self.add_point(c, lc);

        let lab = self.add_segment(pa, pb);
        let lbc = self.add_segment(pb, pc);
        let lca = self.add_segment(pc, pa);

        (pa, pb, pc, lab, lbc, lca)
    }

    /// A constructed point; reuses a visible point already at that spot (e.g. the orthocenter of a
    /// right triangle is its right-angle vertex), so points and lines are not stacked twice.
    fn derived_point(&mut self, pos: Vector2, label: Option<String>, how: Derivation) -> PointId {
        let existing = self
            .points
            .values()
            // Two different names (M and O asked for separately) both stay
            .find(|p| {
                p.visible
                    && (p.pos - pos).length() <= 0.5
                    && (p.label.is_none() || label.is_none() || p.label == label)
            })
            .map(|p| p.id);
        if let Some(id) = existing {
            let pt = self.points.get_mut(&id).unwrap();
            if pt.label.is_none() {
                pt.label = label;
            }
            return id;
        }
        let id = self.add_point(pos, label);
        self.derive(id, how);
        id
    }

    /// A dashed construction line, skipped when it would be a point or repeat an existing line.
    fn aux_line_once(&mut self, p1: PointId, p2: PointId, line_type: LineType) {
        let exists = self
            .lines
            .values()
            .any(|l| (l.p1 == p1 && l.p2 == p2) || (l.p1 == p2 && l.p2 == p1));
        if p1 != p2 && !exists {
            self.add_auxiliary_line(p1, p2, line_type);
        }
    }

    /// Helper: Construct one of the 4 special triangle centers (G, H, O, I) with auxiliary lines.
    pub fn add_triangle_center(
        &mut self,
        a_id: PointId,
        b_id: PointId,
        c_id: PointId,
        center_type: TriangleCenterType,
        add_auxiliary_lines: bool,
    ) -> Option<PointId> {
        let a = self.points.get(&a_id)?.pos;
        let b = self.points.get(&b_id)?.pos;
        let c = self.points.get(&c_id)?.pos;
        let tri = Triangle::new(a, b, c);

        match center_type {
            TriangleCenterType::Centroid => {
                let g_pos = tri.centroid();
                let g_id = self.derived_point(
                    g_pos,
                    Some("G".to_string()),
                    Derivation::Center {
                        kind: center_type,
                        a: a_id,
                        b: b_id,
                        c: c_id,
                    },
                );
                if add_auxiliary_lines {
                    let m_bc = self.derived_point(
                        tri.midpoint_bc(),
                        None,
                        Derivation::Midpoint { a: b_id, b: c_id },
                    );
                    let m_ca = self.derived_point(
                        tri.midpoint_ca(),
                        None,
                        Derivation::Midpoint { a: c_id, b: a_id },
                    );
                    let m_ab = self.derived_point(
                        tri.midpoint_ab(),
                        None,
                        Derivation::Midpoint { a: a_id, b: b_id },
                    );
                    self.aux_line_once(a_id, m_bc, LineType::Segment);
                    self.aux_line_once(b_id, m_ca, LineType::Segment);
                    self.aux_line_once(c_id, m_ab, LineType::Segment);
                }
                Some(g_id)
            }
            TriangleCenterType::Circumcenter => {
                let o_pos = tri.circumcenter()?;
                let o_id = self.derived_point(
                    o_pos,
                    Some("O".to_string()),
                    Derivation::Center {
                        kind: center_type,
                        a: a_id,
                        b: b_id,
                        c: c_id,
                    },
                );
                if tri.circumradius().is_some() {
                    // Through A, so the circle keeps passing through the vertices
                    let id = self.add_circle_through(o_id, a_id);
                    self.circles.get_mut(&id).unwrap().style = LineStyle::Dashed;
                }
                Some(o_id)
            }
            TriangleCenterType::Orthocenter => {
                let h_pos = tri.orthocenter()?;
                let h_id = self.derived_point(
                    h_pos,
                    Some("H".to_string()),
                    Derivation::Center {
                        kind: center_type,
                        a: a_id,
                        b: b_id,
                        c: c_id,
                    },
                );
                if add_auxiliary_lines {
                    if let Some(fa) = tri.altitude_foot_a() {
                        let fa_id = self.derived_point(
                            fa,
                            None,
                            Derivation::Foot {
                                p: a_id,
                                a: b_id,
                                b: c_id,
                            },
                        );
                        self.aux_line_once(a_id, fa_id, LineType::Segment);
                        self.add_right_angle(fa_id, a_id, c_id, 8.0);
                    }
                    if let Some(fb) = tri.altitude_foot_b() {
                        let fb_id = self.derived_point(
                            fb,
                            None,
                            Derivation::Foot {
                                p: b_id,
                                a: c_id,
                                b: a_id,
                            },
                        );
                        self.aux_line_once(b_id, fb_id, LineType::Segment);
                        self.add_right_angle(fb_id, b_id, a_id, 8.0);
                    }
                }
                Some(h_id)
            }
            TriangleCenterType::Incenter => {
                let i_pos = tri.incenter()?;
                let i_id = self.derived_point(
                    i_pos,
                    Some("I".to_string()),
                    Derivation::Center {
                        kind: center_type,
                        a: a_id,
                        b: b_id,
                        c: c_id,
                    },
                );
                if tri.inradius().is_some() {
                    // Through the (hidden) touching point on BC, so the radius follows the triangle
                    let t = Triangle::new(i_pos, b, c)
                        .altitude_foot_a()
                        .unwrap_or(i_pos);
                    let t_id = self.add_point(t, None);
                    self.points.get_mut(&t_id).unwrap().visible = false;
                    self.derive(
                        t_id,
                        Derivation::Foot {
                            p: i_id,
                            a: b_id,
                            b: c_id,
                        },
                    );
                    let id = self.add_circle_through(i_id, t_id);
                    self.circles.get_mut(&id).unwrap().style = LineStyle::Dashed;
                }
                if add_auxiliary_lines {
                    if let Some(da) = tri.bisector_foot_a() {
                        let da_id = self.derived_point(
                            da,
                            None,
                            Derivation::BisectorFoot {
                                a: a_id,
                                b: b_id,
                                c: c_id,
                            },
                        );
                        self.aux_line_once(a_id, da_id, LineType::Segment);
                    }
                    if let Some(db) = tri.bisector_foot_b() {
                        let db_id = self.derived_point(
                            db,
                            None,
                            Derivation::BisectorFoot {
                                a: b_id,
                                b: c_id,
                                c: a_id,
                            },
                        );
                        self.aux_line_once(b_id, db_id, LineType::Segment);
                    }
                }
                Some(i_id)
            }
        }
    }

    /// Construct tangents from a point P to a circle.
    pub fn add_tangents_from_point(&mut self, p_id: PointId, circle_id: CircleId) -> Vec<LineId> {
        let p_pos = match self.points.get(&p_id) {
            Some(p) => p.pos,
            None => return Vec::new(),
        };
        let (center_pos, radius) = match self.circles.get(&circle_id) {
            Some(c) => match self.points.get(&c.center) {
                Some(cp) => (cp.pos, c.radius),
                None => return Vec::new(),
            },
            None => return Vec::new(),
        };

        let t_points = tangents_from_point_to_circle(p_pos, center_pos, radius);
        let mut lines = Vec::new();
        for t_pos in t_points {
            let t_id = self.add_point(t_pos, None);
            self.derive(
                t_id,
                Derivation::Tangent {
                    p: p_id,
                    circle: circle_id,
                },
            );
            let l_id = self.add_segment(p_id, t_id);
            lines.push(l_id);
        }
        lines
    }

    /// Helper to construct a Circle with an explicit Center point (with custom label) and a boundary point.
    pub fn build_circle(
        &mut self,
        center_pos: Vector2,
        radius: f64,
        center_label: Option<&str>,
        boundary_label: Option<&str>,
    ) -> (PointId, PointId, CircleId, LineId) {
        let c_label = center_label.unwrap_or("O").to_string();
        let b_label = boundary_label.unwrap_or("M").to_string();

        let center_id = self.add_point(center_pos, Some(c_label));
        let boundary_pos = center_pos + Vector2::new(radius, 0.0);
        let boundary_id = self.add_point(boundary_pos, Some(b_label));

        let circle_id = self.add_circle_through(center_id, boundary_id);
        let radius_line_id = self.add_auxiliary_line(center_id, boundary_id, LineType::Segment);

        (center_id, boundary_id, circle_id, radius_line_id)
    }

    /// Helper to construct a Line segment between two points.
    pub fn build_line(
        &mut self,
        p1_pos: Vector2,
        p2_pos: Vector2,
        p1_label: Option<&str>,
        p2_label: Option<&str>,
    ) -> (PointId, PointId, LineId) {
        let p1_id = self.add_point(p1_pos, p1_label.map(|s| s.to_string()));
        let p2_id = self.add_point(p2_pos, p2_label.map(|s| s.to_string()));
        let line_id = self.add_segment(p1_id, p2_id);
        (p1_id, p2_id, line_id)
    }

    /// Helper to find if a point already exists near a coordinate (within tolerance).
    pub fn find_point_near(&self, pos: Vector2, tolerance: f64) -> Option<PointId> {
        let tol_sq = tolerance * tolerance;
        for (&id, pt) in &self.points {
            if (pt.pos - pos).length_squared() <= tol_sq {
                return Some(id);
            }
        }
        None
    }

    /// Find a point by its label (case-insensitive).
    pub fn find_point_by_label(&self, label: &str) -> Option<PointId> {
        let norm = label.trim().to_uppercase();
        for (&id, pt) in &self.points {
            if let Some(ref l) = pt.label {
                if l.trim().to_uppercase() == norm {
                    return Some(id);
                }
            }
        }
        None
    }

    /// Construct a Rectangle ABCD starting at top-left `p` with `width` and `height`.
    pub fn build_rectangle(
        &mut self,
        p: Vector2,
        width: f64,
        height: f64,
        labels: Option<[&str; 4]>,
    ) -> (PointId, PointId, PointId, PointId) {
        let (la, lb, lc, ld) = match labels {
            Some([a, b, c, d]) => (
                Some(a.to_string()),
                Some(b.to_string()),
                Some(c.to_string()),
                Some(d.to_string()),
            ),
            None => (
                Some("A".to_string()),
                Some("B".to_string()),
                Some("C".to_string()),
                Some("D".to_string()),
            ),
        };

        let pa = self.add_point(p, la);
        let pb = self.add_point(p + Vector2::new(width, 0.0), lb);
        let pc = self.add_point(p + Vector2::new(width, height), lc);
        let pd = self.add_point(p + Vector2::new(0.0, height), ld);

        self.add_segment(pa, pb);
        self.add_segment(pb, pc);
        self.add_segment(pc, pd);
        self.add_segment(pd, pa);

        // C and D keep the shape when A or B moves
        self.derive_affine(pc, pa, pb);
        self.derive_affine(pd, pa, pb);

        self.add_right_angle(pa, pb, pd, 8.0);
        self.add_right_angle(pb, pc, pa, 8.0);
        self.add_right_angle(pc, pd, pb, 8.0);
        self.add_right_angle(pd, pa, pc, 8.0);

        (pa, pb, pc, pd)
    }

    /// Construct a Square ABCD starting at top-left `p` with `side`.
    pub fn build_square(
        &mut self,
        p: Vector2,
        side: f64,
        labels: Option<[&str; 4]>,
    ) -> (PointId, PointId, PointId, PointId) {
        self.build_rectangle(p, side, side, labels)
    }

    /// Add an altitude from vertex A onto side BC of triangle ABC.
    pub fn add_altitude(
        &mut self,
        a_id: PointId,
        b_id: PointId,
        c_id: PointId,
        foot_label: Option<&str>,
    ) -> Option<(PointId, LineId)> {
        let a = self.points.get(&a_id)?.pos;
        let b = self.points.get(&b_id)?.pos;
        let c = self.points.get(&c_id)?.pos;
        let tri = Triangle::new(a, b, c);
        let foot_pos = tri.altitude_foot_a()?;

        let label = foot_label.unwrap_or("H").to_string();
        let foot_id = self.add_point(foot_pos, Some(label));
        self.derive(
            foot_id,
            Derivation::Foot {
                p: a_id,
                a: b_id,
                b: c_id,
            },
        );
        let line_id = self.add_auxiliary_line(a_id, foot_id, LineType::Segment);
        self.add_right_angle(foot_id, a_id, c_id, 8.0);

        Some((foot_id, line_id))
    }

    /// Add a median from vertex A to midpoint of BC.
    pub fn add_median(
        &mut self,
        a_id: PointId,
        b_id: PointId,
        c_id: PointId,
        midpoint_label: Option<&str>,
    ) -> Option<(PointId, LineId)> {
        let a = self.points.get(&a_id)?.pos;
        let b = self.points.get(&b_id)?.pos;
        let c = self.points.get(&c_id)?.pos;
        let tri = Triangle::new(a, b, c);
        let m_pos = tri.midpoint_bc();

        let label = midpoint_label.unwrap_or("M").to_string();
        let m_id = self.add_point(m_pos, Some(label));
        self.derive(m_id, Derivation::Midpoint { a: b_id, b: c_id });
        let line_id = self.add_auxiliary_line(a_id, m_id, LineType::Segment);

        Some((m_id, line_id))
    }

    /// Add an interior angle bisector from vertex A to side BC.
    pub fn add_angle_bisector(
        &mut self,
        a_id: PointId,
        b_id: PointId,
        c_id: PointId,
        foot_label: Option<&str>,
    ) -> Option<(PointId, LineId)> {
        let a = self.points.get(&a_id)?.pos;
        let b = self.points.get(&b_id)?.pos;
        let c = self.points.get(&c_id)?.pos;
        let tri = Triangle::new(a, b, c);
        let d_pos = tri.bisector_foot_a()?;

        let label = foot_label.unwrap_or("D").to_string();
        let d_id = self.add_point(d_pos, Some(label));
        self.derive(
            d_id,
            Derivation::BisectorFoot {
                a: a_id,
                b: b_id,
                c: c_id,
            },
        );
        let line_id = self.add_auxiliary_line(a_id, d_id, LineType::Segment);

        Some((d_id, line_id))
    }

    /// Add points where this figure's segments and circles cross foreign segments and circles
    /// (other shapes on the page), so a crossing is visible and can be selected and named.
    /// A segment passing within `TANGENT_TOL` of a circle counts as touching it.
    pub fn add_intersections_with(
        &mut self,
        segments: &[(Vector2, Vector2)],
        circles: &[(Vector2, f64)],
    ) -> Vec<PointId> {
        if self.spatial {
            return Vec::new();
        }
        const TANGENT_TOL: f64 = 1.5;
        let on_segment = |x: Vector2, a: Vector2, b: Vector2| {
            let d = b - a;
            let len_sq = d.length_squared();
            len_sq > 1e-12 && (-0.01..=1.01).contains(&((x - a).dot(d) / len_sq))
        };
        let segment_circle = |a: Vector2, b: Vector2, c: Vector2, r: f64| -> Vec<Vector2> {
            let mut pts = line_circle_intersection(a, b, c, r);
            if pts.is_empty() {
                let d = b - a;
                let t = (c - a).dot(d) / d.length_squared().max(1e-12);
                let foot = a + d * t;
                if ((foot - c).length() - r).abs() <= TANGENT_TOL {
                    pts.push(foot);
                }
            }
            pts.retain(|&x| on_segment(x, a, b));
            pts
        };

        let own_segments: Vec<(Vector2, Vector2)> = self
            .lines
            .values()
            .filter_map(|l| Some((self.points.get(&l.p1)?.pos, self.points.get(&l.p2)?.pos)))
            .collect();
        let own_circles: Vec<(Vector2, f64)> = self
            .circles
            .values()
            .filter_map(|c| Some((self.points.get(&c.center)?.pos, c.radius)))
            .collect();

        let mut hits = Vec::new();
        for &(p1, p2) in &own_segments {
            for &(q1, q2) in segments {
                if let Some(x) = line_line_intersection(p1, p2, q1, q2)
                    && on_segment(x, p1, p2)
                    && on_segment(x, q1, q2)
                {
                    hits.push(x);
                }
            }
            for &(c, r) in circles {
                hits.extend(segment_circle(p1, p2, c, r));
            }
        }
        for &(c, r) in &own_circles {
            for &(q1, q2) in segments {
                hits.extend(segment_circle(q1, q2, c, r));
            }
            for &(c2, r2) in circles {
                hits.extend(circle_circle_intersection(c, r, c2, r2));
            }
        }

        let mut new_points = Vec::new();
        for x in hits {
            let pt_id = match self.find_point_near(x, 0.5) {
                Some(id) => id,
                None => {
                    let id = self.add_point(x, None);
                    new_points.push(id);
                    id
                }
            };
            self.split_segments_at_point(pt_id, 1.5);
        }
        new_points
    }

    /// Split any line segment `p1 -> p2` that passes through `pt_id` (within `tolerance` pixels
    /// and strictly between `p1` and `p2`) into two segments `p1 -> pt_id` and `pt_id -> p2`.
    /// This allows sub-segments and intersection regions to be selected and adjusted independently,
    /// and ensures dragging an intersection point moves all connected segments together.
    pub fn split_segments_at_point(&mut self, pt_id: PointId, tolerance: f64) {
        let pt_pos = match self.points.get(&pt_id) {
            Some(pt) => pt.pos,
            None => return,
        };
        let tol_sq = tolerance * tolerance;

        let to_split: Vec<(LineId, PointId, PointId, LineStyle, LineType, bool)> = self
            .lines
            .iter()
            .filter_map(|(&line_id, line)| {
                if line.p1 == pt_id || line.p2 == pt_id {
                    return None;
                }
                let p1 = self.points.get(&line.p1)?.pos;
                let p2 = self.points.get(&line.p2)?.pos;
                let ab = p2 - p1;
                let len_sq = ab.length_squared();
                if len_sq < 4.0 {
                    return None;
                }
                let t = (pt_pos - p1).dot(ab) / len_sq;
                if !(0.02..=0.98).contains(&t) {
                    return None;
                }
                let proj = p1 + ab * t;
                if (pt_pos - proj).length_squared() <= tol_sq
                    && (pt_pos - p1).length_squared() > tol_sq
                    && (pt_pos - p2).length_squared() > tol_sq
                {
                    Some((
                        line_id,
                        line.p1,
                        line.p2,
                        line.style,
                        line.line_type,
                        line.visible,
                    ))
                } else {
                    None
                }
            })
            .collect();

        for (line_id, p1, p2, style, line_type, visible) in to_split {
            self.lines.remove(&line_id);
            let has_seg = |fig: &Self, a: PointId, b: PointId| {
                fig.lines
                    .values()
                    .any(|l| (l.p1 == a && l.p2 == b) || (l.p1 == b && l.p2 == a))
            };
            if !has_seg(self, p1, pt_id) {
                let id1 = LineId(self.next_line_id);
                self.next_line_id += 1;
                self.lines.insert(
                    id1,
                    GeomLine {
                        id: id1,
                        p1,
                        p2: pt_id,
                        line_type,
                        style,
                        tick_marks: 0,
                        visible,
                    },
                );
            }
            if !has_seg(self, pt_id, p2) {
                let id2 = LineId(self.next_line_id);
                self.next_line_id += 1;
                self.lines.insert(
                    id2,
                    GeomLine {
                        id: id2,
                        p1: pt_id,
                        p2,
                        line_type,
                        style,
                        tick_marks: 0,
                        visible,
                    },
                );
            }
        }
    }

    /// Split all segments in the figure at any interior point that lies on them.
    pub fn split_all_segments_at_points(&mut self, tolerance: f64) {
        let mut pt_ids: Vec<PointId> = self.points.keys().copied().collect();
        pt_ids.sort_unstable();
        for pt_id in pt_ids {
            self.split_segments_at_point(pt_id, tolerance);
        }
    }

    /// Automatically compute all intersections (line-line, line-circle, circle-circle)
    /// and add new labeled intersection points to the figure.
    pub fn auto_detect_intersections(&mut self) -> Vec<PointId> {
        if self.spatial {
            return Vec::new();
        }
        let mut new_points = Vec::new();
        let tolerance = 0.5;

        // 1. Line - Line intersections
        let line_pairs: Vec<(LineId, PointId, PointId, Vector2, Vector2)> = self
            .lines
            .iter()
            .filter_map(|(&id, line)| {
                let p1 = self.points.get(&line.p1)?.pos;
                let p2 = self.points.get(&line.p2)?.pos;
                Some((id, line.p1, line.p2, p1, p2))
            })
            .collect();

        let num_lines = line_pairs.len();
        for i in 0..num_lines {
            for j in (i + 1)..num_lines {
                let (_, p1_id, p2_id, p1, p2) = line_pairs[i];
                let (_, q1_id, q2_id, q1, q2) = line_pairs[j];

                // Skip if sharing an endpoint
                if p1_id == q1_id || p1_id == q2_id || p2_id == q1_id || p2_id == q2_id {
                    continue;
                }

                if let Some(inter) = line_line_intersection(p1, p2, q1, q2) {
                    let d1 = (p2 - p1).length();
                    let d2 = (q2 - q1).length();
                    let t1 = (inter - p1).dot(p2 - p1) / (d1 * d1);
                    let t2 = (inter - q1).dot(q2 - q1) / (d2 * d2);

                    if t1 >= -0.01 && t1 <= 1.01 && t2 >= -0.01 && t2 <= 1.01 {
                        if self.find_point_near(inter, tolerance).is_none() {
                            let pt_id = self.add_point(inter, None);
                            self.derive(
                                pt_id,
                                Derivation::LineLine {
                                    a: p1_id,
                                    b: p2_id,
                                    c: q1_id,
                                    d: q2_id,
                                },
                            );
                            new_points.push(pt_id);
                        }
                    }
                }
            }
        }

        // 2. Line - Circle intersections
        let circles_data: Vec<(CircleId, Vector2, f64)> = self
            .circles
            .iter()
            .filter_map(|(&id, circ)| {
                let c_pos = self.points.get(&circ.center)?.pos;
                Some((id, c_pos, circ.radius))
            })
            .collect();

        for &(_, a_id, b_id, p1, p2) in &line_pairs {
            for &(circle, c_pos, radius) in &circles_data {
                let inters = line_circle_intersection(p1, p2, c_pos, radius);
                for inter in inters {
                    let d1 = (p2 - p1).length();
                    let t = (inter - p1).dot(p2 - p1) / (d1 * d1);
                    if t >= -0.05 && t <= 1.05 {
                        if self.find_point_near(inter, tolerance).is_none() {
                            let pt_id = self.add_point(inter, None);
                            self.derive(
                                pt_id,
                                Derivation::LineCircle {
                                    a: a_id,
                                    b: b_id,
                                    circle,
                                },
                            );
                            new_points.push(pt_id);
                        }
                    }
                }
            }
        }

        // 3. Circle - Circle intersections
        let num_circ = circles_data.len();
        for i in 0..num_circ {
            for j in (i + 1)..num_circ {
                let (id1, c1, r1) = circles_data[i];
                let (id2, c2, r2) = circles_data[j];
                let inters = circle_circle_intersection(c1, r1, c2, r2);
                for inter in inters {
                    if self.find_point_near(inter, tolerance).is_none() {
                        let pt_id = self.add_point(inter, None);
                        self.derive(pt_id, Derivation::CircleCircle { c1: id1, c2: id2 });
                        new_points.push(pt_id);
                    }
                }
            }
        }

        for &pt_id in &new_points {
            self.split_segments_at_point(pt_id, 1.5);
        }
        new_points
    }

    /// Automatically find any triangle formed by lines and add 4 classical centers (Orthocenter H, etc.)
    pub fn auto_detect_triangles_and_centers(&mut self, add_auxiliary_lines: bool) {
        if self.spatial {
            return;
        }
        // Collect adjacency graph of segments
        let mut adj: HashMap<PointId, Vec<PointId>> = HashMap::new();
        for line in self.lines.values() {
            adj.entry(line.p1).or_default().push(line.p2);
            adj.entry(line.p2).or_default().push(line.p1);
        }

        let pts: Vec<PointId> = adj.keys().copied().collect();
        let n = pts.len();
        for i in 0..n {
            for j in (i + 1)..n {
                let p1 = pts[i];
                let p2 = pts[j];
                if !adj.get(&p1).map_or(false, |v| v.contains(&p2)) {
                    continue;
                }
                for k in (j + 1)..n {
                    let p3 = pts[k];
                    if adj.get(&p1).map_or(false, |v| v.contains(&p3))
                        && adj.get(&p2).map_or(false, |v| v.contains(&p3))
                    {
                        // Found a triangle p1-p2-p3
                        self.add_triangle_center(
                            p1,
                            p2,
                            p3,
                            TriangleCenterType::Centroid,
                            add_auxiliary_lines,
                        );
                        self.add_triangle_center(
                            p1,
                            p2,
                            p3,
                            TriangleCenterType::Circumcenter,
                            add_auxiliary_lines,
                        );
                        self.add_triangle_center(
                            p1,
                            p2,
                            p3,
                            TriangleCenterType::Orthocenter,
                            add_auxiliary_lines,
                        );
                        self.add_triangle_center(
                            p1,
                            p2,
                            p3,
                            TriangleCenterType::Incenter,
                            add_auxiliary_lines,
                        );
                        return; // Add for the first triangle found
                    }
                }
            }
        }
    }

    /// Update coordinates of a dragged point and solve all constraints in real-time.
    pub fn drag_point(&mut self, point_id: PointId, target: Vector2) -> bool {
        if !self.points.contains_key(&point_id) {
            return false;
        }

        // Build position map and update dragged point position to target
        let mut positions: HashMap<PointId, Vector2> =
            self.points.iter().map(|(&id, pt)| (id, pt.pos)).collect();
        if let Some(p) = positions.get_mut(&point_id) {
            *p = target;
        }

        let mut solver = ConstraintSolver::new();
        for c in &self.constraints {
            solver.add_constraint(c.clone());
        }

        // Fixed points: points that are marked fixed
        let fixed: Vec<PointId> = self
            .points
            .iter()
            .filter(|(id, pt)| pt.fixed && **id != point_id)
            .map(|(&id, _)| id)
            .collect();

        let converged = solver.solve(&mut positions, &fixed, 25, 1e-4);

        // Update positions
        for (&id, &new_pos) in &positions {
            if let Some(pt) = self.points.get_mut(&id) {
                pt.pos = new_pos;
            }
        }

        // Constructed points follow, then the circle radii
        self.update_derived();

        converged
    }
}

impl Transformable for MathFigure {
    fn translate(&mut self, offset: Vector2) {
        for pt in self.points.values_mut() {
            pt.pos += offset;
        }
    }

    fn rotate(&mut self, angle: f64, center: Vector2) {
        let pose = DPose2::from_rotation_wrt_center(angle, center);
        for pt in self.points.values_mut() {
            pt.pos = pose.transform_point(pt.pos);
        }
    }

    fn scale(&mut self, scale: Vector2) {
        for pt in self.points.values_mut() {
            pt.pos *= scale;
        }
        for circ in self.circles.values_mut() {
            circ.radius *= (scale.x.abs() + scale.y.abs()) * 0.5;
        }
    }
}

impl MathFigure {
    /// Points along each visible ellipse, with whether they lie on its hidden arc.
    pub fn ellipse_samples(&self, e: &GeomEllipse, n: usize) -> Option<Vec<(Vector2, bool)>> {
        let c = self.points.get(&e.center)?.pos;
        let a = self.points.get(&e.end_a)?.pos;
        let b = self.points.get(&e.end_b)?.pos;
        Some(
            (0..=n)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / n as f64;
                    (GeomEllipse::at(c, a, b, t), e.is_hidden(t))
                })
                .collect(),
        )
    }

    /// Bounding box of an ellipse.
    fn ellipse_bounds(&self, e: &GeomEllipse) -> Option<Aabb> {
        let pts = self.ellipse_samples(e, 48)?;
        let mut aabb = Aabb::new(pts[0].0, pts[0].0);
        for (p, _) in pts {
            aabb.take_point(p);
        }
        Some(aabb)
    }
}

impl Shapeable for MathFigure {
    fn bounds(&self) -> Aabb {
        if self.points.is_empty() {
            return Aabb::new(Vector2::new(0.0, 0.0), Vector2::new(0.0, 0.0));
        }

        let first = self.points.values().next().unwrap().pos;
        let mut aabb = Aabb::new(first, first);

        for pt in self.points.values() {
            aabb.take_point(pt.pos);
        }

        for circ in self.circles.values() {
            if let Some(c) = self.points.get(&circ.center) {
                let r = circ.radius;
                aabb.take_point(c.pos + Vector2::new(r, r));
                aabb.take_point(c.pos - Vector2::new(r, r));
            }
        }

        for e in &self.ellipses {
            if let Some(b) = self.ellipse_bounds(e) {
                aabb.merge(&b);
            }
        }

        aabb
    }

    fn hitboxes(&self) -> Vec<Aabb> {
        let mut hitboxes = Vec::new();
        // Points hitboxes (small radius around each point for selecting/dragging vertices)
        const PT_RADIUS: f64 = 6.0;
        for pt in self.points.values() {
            let offset = Vector2::new(PT_RADIUS, PT_RADIUS);
            hitboxes.push(Aabb::new(pt.pos - offset, pt.pos + offset));
        }

        // Lines hitboxes
        for line in self.lines.values() {
            if let (Some(p1), Some(p2)) = (self.points.get(&line.p1), self.points.get(&line.p2)) {
                let mut box_line = Aabb::new(p1.pos, p1.pos);
                box_line.take_point(p2.pos);
                hitboxes.push(box_line);
            }
        }

        // Circles hitboxes
        for circ in self.circles.values() {
            if let Some(c) = self.points.get(&circ.center) {
                let r = circ.radius;
                hitboxes.push(Aabb::new(
                    c.pos - Vector2::new(r, r),
                    c.pos + Vector2::new(r, r),
                ));
            }
        }

        hitboxes.extend(self.ellipses.iter().filter_map(|e| self.ellipse_bounds(e)));

        if hitboxes.is_empty() {
            hitboxes.push(self.bounds());
        }

        hitboxes
    }

    fn outline_path(&self) -> kurbo::BezPath {
        let mut path = kurbo::BezPath::new();

        // Add line segments
        for line in self.lines.values() {
            if let (Some(p1), Some(p2)) = (self.points.get(&line.p1), self.points.get(&line.p2)) {
                path.move_to(kurbo::Point::new(p1.pos.x, p1.pos.y));
                path.line_to(kurbo::Point::new(p2.pos.x, p2.pos.y));
            }
        }

        // Add circles
        for circ in self.circles.values() {
            if let Some(c) = self.points.get(&circ.center) {
                let circle = kurbo::Circle::new(kurbo::Point::new(c.pos.x, c.pos.y), circ.radius);
                path.extend(circle.to_path(0.1));
            }
        }

        // Add ellipses
        for e in &self.ellipses {
            if let Some(pts) = self.ellipse_samples(e, 48) {
                path.move_to(kurbo::Point::new(pts[0].0.x, pts[0].0.y));
                for (p, _) in &pts[1..] {
                    path.line_to(kurbo::Point::new(p.x, p.y));
                }
            }
        }

        // Add right angle marks
        for ra in &self.right_angles {
            if let (Some(v), Some(a1), Some(a2)) = (
                self.points.get(&ra.vertex),
                self.points.get(&ra.arm1),
                self.points.get(&ra.arm2),
            ) {
                let d1 = (a1.pos - v.pos).normalize();
                let d2 = (a2.pos - v.pos).normalize();
                let corner1 = v.pos + d1 * ra.size;
                let corner_mid = v.pos + (d1 + d2) * ra.size;
                let corner2 = v.pos + d2 * ra.size;

                path.move_to(kurbo::Point::new(corner1.x, corner1.y));
                path.line_to(kurbo::Point::new(corner_mid.x, corner_mid.y));
                path.line_to(kurbo::Point::new(corner2.x, corner2.y));
            }
        }

        path
    }
}
