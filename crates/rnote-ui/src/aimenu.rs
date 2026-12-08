// Imports
use crate::appwindow::RnAppWindow;
use gtk4::{
    Button, CompositeTemplate, Entry, Label, PasswordEntry, ScrolledWindow, TextView, Widget, gdk,
    glib, pango, prelude::*, subclass::prelude::*,
};
use p2d::math::Vector2;
use rnote_compose::geometry::triangle::TriangleCenterType;
use rnote_compose::geometry::{LineStyle, MathFigure, PointId};
use rnote_compose::shapes::Shapeable;
use rnote_compose::{Shape, Transformable};
use rnote_engine::graph::{Function, GraphFrame};
use rnote_engine::store::StrokeKey;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Connection to an OpenAI-compatible chat completions API (Gemini, OpenAI, a proxy, a custom server).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct AiConfig {
    /// One of the [PROVIDERS] ids; empty in configs saved before providers existed
    pub provider: String,
    /// e.g. `https://api.openai.com/v1`; `/chat/completions` is appended.
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    /// Off by default: the AI's drawings appear stroke by stroke unless this is set
    pub instant_draw: bool,
}

/// A service with an OpenAI-compatible API: id, base URL, suggested models, where to get a key (markup).
struct Provider {
    id: &'static str,
    base_url: &'static str,
    models: &'static [&'static str],
    key_hint: &'static str,
}

/// In the order of the dropdown in aimenu.ui.
const PROVIDERS: [Provider; 4] = [
    Provider {
        id: "gemini",
        // Gemini's OpenAI-compatible endpoint: same requests, Bearer key
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        models: &[
            "gemini-2.5-flash",
            "gemini-2.5-pro",
            "gemini-2.5-flash-lite",
            "gemini-2.0-flash",
        ],
        key_hint: "Lấy API key miễn phí tại <a href=\"https://aistudio.google.com/apikey\">aistudio.google.com/apikey</a> (đăng nhập Google, bấm Create API key).",
    },
    Provider {
        id: "openai",
        base_url: "https://api.openai.com/v1",
        models: &["gpt-4o-mini", "gpt-4o", "gpt-4.1", "gpt-4.1-mini"],
        key_hint: "API key tại <a href=\"https://platform.openai.com/api-keys\">platform.openai.com/api-keys</a>.",
    },
    Provider {
        id: "openrouter",
        base_url: "https://openrouter.ai/api/v1",
        models: &[
            "google/gemini-2.5-flash",
            "google/gemini-2.5-pro",
            "openai/gpt-4o-mini",
        ],
        key_hint: "Một key dùng được nhiều hãng: <a href=\"https://openrouter.ai/keys\">openrouter.ai/keys</a>.",
    },
    Provider {
        id: "custom",
        base_url: "",
        models: &[],
        key_hint: "Máy chủ bất kỳ có API /chat/completions kiểu OpenAI, vd. Ollama: http://localhost:11434/v1 (không cần key).",
    },
];

/// The provider of a config; old configs are recognized by their URL.
fn provider_index(cfg: &AiConfig) -> usize {
    if let Some(i) = PROVIDERS.iter().position(|p| p.id == cfg.provider) {
        return i;
    }
    let url = cfg.base_url.trim();
    if url.is_empty() {
        return 0;
    }
    PROVIDERS
        .iter()
        .position(|p| !p.base_url.is_empty() && url.starts_with(p.base_url))
        .unwrap_or(PROVIDERS.len() - 1)
}

impl AiConfig {
    pub fn config_path() -> std::path::PathBuf {
        glib::user_config_dir().join("pentapen_ai_config.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::config_path())
            .ok()
            .and_then(|data| serde_json::from_str(&data).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), std::io::Error> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(&path, data)
    }

    fn is_complete(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty()
    }
}

const SYSTEM_PROMPT: &str = r#"You draw and edit plane-geometry figures on the canvas of the drawing app PentaPen.
Reply with ONLY one JSON object (no markdown, no prose outside it):
{"explanation": "<short answer in Vietnamese>",
 "replace": false,
 "shapes": [{"kind": "triangle", "names": ["A", "B", "C"], "sides": {"AB": 4}, "angles": {"A": 60}}],
 "points": [{"name": "E", "x": 0.0, "y": 0.0}],
 "lines": [{"p1": "A", "p2": "B", "style": "solid"}],
 "circles": [{"center": "O", "radius": 80.0}, {"center": "O", "through": "A"}],
 "right_angles": [{"vertex": "H", "arm1": "A", "arm2": "B"}],
 "constructions": [{"op": "altitude", "of": ["A", "B", "C"], "name": "H"}],
 "rename": [{"from": "A", "to": "M"}],
 "remove_points": ["D"],
 "remove_lines": [{"p1": "A", "p2": "B"}],
 "remove_circles": ["O"],
 "remove_all": false,
 "transforms": [{"figure": "A", "dx": 0, "dy": 0, "scale": 1.0, "rotate": 0}]}
Rules:
- Coordinates are pixels measured from the anchor (0, 0), x to the right, y DOWNWARDS; existing points are given the same way.
  Center a new figure on (0, 0) and keep it inside the visible area given in the prompt (typical size 150-300 px).
  Never shift a new figure to keep clear of other drawings: the app itself puts it at the spot the user chose, or in free room on the screen.
- Triangles, quadrilaterals, regular polygons and circles go in "shapes" (see below), NEVER as hand-computed "points":
  the app computes their exact coordinates from the lengths and angles. "points" are only for points the problem places freely.
- Every derived point must come from a construction so it is exact:
  midpoint of [A,B]; altitude, median, bisector of [A,B,C] (from A to side BC, the foot is named `name`);
  perpendicular of [P,A,B] (foot of the perpendicular from P to line AB);
  centroid, orthocenter, circumcenter, incenter of [A,B,C]; circumcircle, incircle of [A,B,C] (center named `name`);
  tangents of [P,O] with "names": ["B","C"] (tangents from P to the circle centered at O, put that circle in "circles");
  intersection of [A,B,C,D] (where lines AB and CD cross); point_on of [A,B] with "ratio" t (the point A + t·AB, e.g. AM = 1/3 AB is 0.3333);
  reflect of [P,O] (symmetric of P through point O) or of [P,A,B] (symmetric of P through line AB);
  parallel of [P,A,B] (the point `name` with P`name` parallel to AB and as long; the segment is drawn).
- Constructions run in order and may use points created by earlier ones. Draw sides yourself with "lines".
- When "Selected shape" is provided in the user prompt, your edits apply DIRECTLY to that selected shape in-place:
  - Keep `"replace": false` when adding constructions (altitude, median, bisector, circumcircle, incircle, tangents, etc.), adding lines/circles/points, restyling lines/circles, moving specific points (by listing them in `"points"` with new coordinates), resizing an existing circle (by listing its `"center"` and new `"radius"` in `"circles"`), renaming points (`"rename"`), or removing elements (`"remove_points"`, `"remove_lines"`, `"remove_circles"`).
  - Set `"replace": true` ONLY when the user asks to replace or redraw the entire selected shape into a completely different shape (e.g. "đổi thành hình vuông", "vẽ lại thành tam giác đều").
- Respect requested lengths and angles. Lengths in cm use the "Scale" given in the user prompt.
- Deleting (xoá, bỏ, gỡ): list what to delete in "remove_points" (a point with its lines and circles), "remove_lines" (by end point names) and "remove_circles" (by center name); draw nothing else. Without a selected shape this works on every figure on the canvas. "remove_all": true deletes ALL shapes on the canvas (xoá hết, xoá tất cả); use it only when the user asks to delete everything.
- "style" (lines and circles) is "solid", "dashed", "dotted", "dashdot" or "bold" (nét đậm, a thick solid line); use dashed for auxiliary lines, bold only when asked.
- "ticks": 1, 2 or 3 on a line marks equal segments (kí hiệu các cạnh bằng nhau): equal sides get the same number, e.g. AB = AC both "ticks": 1; 0 removes the marks.
- To change an existing line (e.g. "make AB dashed"), list it in "lines" with the new style: lines between existing points are restyled, not redrawn.
- Intersections are added automatically.
- "transforms" moves, scales or turns a WHOLE figure, named by any one of its points ("figure": "" is the selected shape):
  "dx", "dy" in pixels (y down), "scale" about its middle (2 = twice as big), "rotate" in degrees counterclockwise about its middle.
  Use it for "dời hình", "di chuyển hình", "phóng to", "thu nhỏ", "xoay hình" instead of moving points one by one.
Exact shapes: "shapes": [{"kind": "right_triangle", "names": ["A", "B", "C"], "sides": {"AB": 3, "AC": 4}}]
- kinds: "triangle", "right_triangle" (right angle at the first name unless "angles" says otherwise), "isosceles_triangle" (apex = first name, AB = AC),
  "equilateral_triangle", "square", "rectangle", "rhombus", "parallelogram", "trapezoid", "isosceles_trapezoid", "right_trapezoid"
  (bases AB and CD, right angles at A and D), "regular_polygon" (one name per vertex), "circle" ("names": ["O"], "radius" in cm).
- "sides": lengths in cm by side name; "angles": degrees by vertex ("A") ; "height": cm, for trapezoids. Give only what the problem states: the app fills in the rest so the drawing looks usual.
- Quadrilaterals are drawn counterclockwise from the bottom left (A, B at the bottom, C, D on top); a triangle ABC has BC at the bottom and A on top.
- "x", "y": where the middle of the shape goes, from the anchor (leave 0, 0; put a second separate shape beside the first, e.g. "x": 350).
- The sides are drawn, right angles and equal sides of isosceles/equilateral triangles are marked. Build on the shape's points with "constructions" and "lines".
- Example: "Cho tam giác ABC vuông tại A, AB = 3cm, AC = 4cm, đường cao AH, trung tuyến AM" ->
  {"explanation": "...", "shapes": [{"kind": "right_triangle", "names": ["A", "B", "C"], "sides": {"AB": 3, "AC": 4}}],
   "constructions": [{"op": "altitude", "of": ["A", "B", "C"], "name": "H"}, {"op": "median", "of": ["A", "B", "C"], "name": "M"}]}
Coordinate plane (hệ trục Oxy), function graphs (đồ thị hàm số), variation tables (bảng biến thiên):
- "axes": {"x_min": -5, "x_max": 5, "y_min": -5, "y_max": 5, "unit": 40} draws Oxy with O at the anchor.
  With "axes" (or "graphs"), ALL "points" coordinates are in axis units with y UPWARDS: A(1; 2) is {"name": "A", "x": 1, "y": 2}.
- "graphs": [{"f": "x^3-3*x+1", "table": true}] draws y = f(x) on the axes; "table": true also draws its variation table.
  Write f with + - * / ^ ( ), sqrt(), abs(), sin cos tan ln log exp, pi; the variable is x.
  Choose the window so extrema, intercepts and asymptotes are visible.
- "tables": [{"f": "(2*x+1)/(x-1)"}] draws only the variation table of f.
- "domain": ["-pi", "pi"] in a graph or table limits the curve and the table to [a, b] (miền khảo sát); use it when the user names an interval, and for trig functions (one or two periods).
- Points, lines and constructions still work on the axes (e.g. A, B on the plane, segment AB, midpoint).
Solid geometry (hình không gian): draw solids with "solids", never with hand-placed points:
- "solids": [{"kind": "square_pyramid", "names": ["S", "A", "B", "C", "D"], "apex": "center", "foot": "O", "diagonals": true, "x": 0, "y": 0, "width": 260, "height": 260}]
- kinds and the order of "names": "cube" and "cuboid" [A,B,C,D,A',B',C',D'] (ABCD.A'B'C'D', ABCD the bottom), "triangular_prism" [A,B,C,A',B',C'], "tetrahedron" [A,B,C,D] (A on top), "triangular_pyramid" [S,A,B,C], "square_pyramid" [S,A,B,C,D], "cone" [S,O] (apex, base center), "cylinder" [O,O'] (bottom and top centers), "sphere" [O].
- "apex": "center" puts the apex above the center of the base (hình chóp đều); "apex": "A" (the first base vertex) puts it right above A, for "SA vuông góc với đáy".
- "foot": a name for the center of the base; a pyramid also gets its dashed height to it. "diagonals": true draws AC and BD of a quadrilateral base.
- x, y: the center of the drawing, measured from the anchor (usually 0, 0); width, height: its size (180-320 px).
- The drawing is the textbook parallel projection: edges hidden behind the solid come out dashed by themselves.
- Then use constructions (midpoint of [S,C], intersection points...) and "lines" as usual on the solid's points; a line inside the solid or behind a face is "dashed".
- Never use "axes" with solids."#;

#[derive(serde::Deserialize, Debug, Default)]
#[serde(default)]
struct GeometryJson {
    explanation: Option<String>,
    replace: bool,
    points: Vec<JsonPoint>,
    lines: Vec<JsonLine>,
    circles: Vec<JsonCircle>,
    right_angles: Vec<JsonRightAngle>,
    constructions: Vec<JsonConstruction>,
    rename: Vec<JsonRename>,
    remove_points: Vec<String>,
    remove_lines: Vec<JsonLineRef>,
    remove_circles: Vec<String>,
    /// Delete every shape on the page
    remove_all: bool,
    axes: Option<JsonAxes>,
    graphs: Vec<JsonGraph>,
    tables: Vec<JsonGraph>,
    /// Solids in space
    solids: Vec<JsonSolid>,
    /// Whole figures moved, scaled or turned
    transforms: Vec<JsonTransform>,
    /// Polygons and circles built by the app from their lengths and angles
    shapes: Vec<JsonShape>,
}

impl GeometryJson {
    /// Whether "points" are in axis units on a drawn Oxy plane, not in pixels from the anchor.
    fn on_axes(&self) -> bool {
        self.axes.is_some() || !self.graphs.is_empty()
    }

    /// Turn the reply's pixel coordinates, measured from the anchor, into page coordinates.
    fn offset_by(&mut self, anchor: Vector2) {
        for p in &mut self.points {
            (p.x, p.y) = (p.x + anchor.x, p.y + anchor.y);
        }
        for s in &mut self.solids {
            (s.x, s.y) = (s.x + anchor.x, s.y + anchor.y);
        }
    }

    /// Whether the reply draws a figure of its own, tied to no point already on the page,
    /// so it can go wherever the user wants it or there is room. A reply that repeats a point
    /// of the page where it is (to build on it) is tied to it. Points in page coordinates.
    fn stands_alone(&self, existing: &[(String, Vector2)]) -> bool {
        let repeats = |p: &JsonPoint| {
            existing.iter().any(|(n, q)| {
                n.trim().eq_ignore_ascii_case(p.name.trim())
                    && (Vector2::new(p.x, p.y) - *q).length() < 2.0
            })
        };
        !self.on_axes() && referenced_names(self).is_empty() && !self.points.iter().any(repeats)
    }
}

/// Moving, scaling or turning a whole figure.
#[derive(serde::Deserialize, Debug, Default)]
#[serde(default)]
struct JsonTransform {
    /// The name of any point of the figure; empty for the selected figure
    figure: String,
    dx: f64,
    dy: f64,
    /// About the middle of the figure, 1 (or nothing) keeps its size
    scale: Option<f64>,
    /// Degrees counterclockwise on screen, about the middle of the figure
    rotate: f64,
}

/// The middle of a figure's bounds.
fn figure_middle(fig: &MathFigure) -> Vector2 {
    let b = fig.bounds();
    (b.mins + b.maxs) * 0.5
}

/// Move a whole figure so that the middle of its bounds is at `center`.
fn move_figure_to(fig: &mut MathFigure, center: Vector2) {
    if !fig.points.is_empty() {
        let d = center - figure_middle(fig);
        fig.translate(d);
    }
}

/// Scale, turn, then move a whole figure as the reply asks.
fn transform_figure(fig: &mut MathFigure, t: &JsonTransform) {
    if fig.points.is_empty() {
        return;
    }
    let pivot = figure_middle(fig);
    if let Some(s) = t.scale.filter(|s| s.is_finite() && *s > 0.0) {
        let s = s.clamp(0.1, 10.0);
        fig.translate(-pivot);
        fig.scale(Vector2::splat(s));
        fig.translate(pivot);
    }
    if t.rotate.is_finite() && t.rotate != 0.0 {
        // The page's y axis points down, so counterclockwise on screen is a negative angle
        fig.rotate(-t.rotate.to_radians(), pivot);
    }
    if t.dx.is_finite() && t.dy.is_finite() {
        fig.translate(Vector2::new(t.dx, t.dy));
    }
    fig.update_derived();
}

/// A polygon or circle the app builds from its measurements, so lengths and angles are exact.
#[derive(serde::Deserialize, Debug, Default)]
#[serde(default)]
struct JsonShape {
    kind: String,
    names: Vec<String>,
    /// Lengths in cm by side, e.g. {"AB": 4, "BC": 5}
    sides: HashMap<String, f64>,
    /// Angles in degrees by vertex, e.g. {"A": 90} (or "BAC")
    angles: HashMap<String, f64>,
    /// Height of a trapezoid, in cm
    height: Option<f64>,
    /// Radius of a circle, in cm
    radius: Option<f64>,
    /// Number of vertices of a regular polygon given without names
    n: Option<usize>,
    /// Where the middle of the shape goes, in pixels from the anchor
    x: f64,
    y: f64,
}

impl JsonShape {
    /// The length of side `pq` (either way round), if given.
    fn side(&self, p: &str, q: &str) -> Option<f64> {
        let (pq, qp) = (
            format!("{p}{q}").to_uppercase(),
            format!("{q}{p}").to_uppercase(),
        );
        self.sides
            .iter()
            .find(|(k, _)| {
                let k = k
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<String>()
                    .to_uppercase();
                k == pq || k == qp
            })
            .map(|(_, &v)| v)
            .filter(|v| v.is_finite() && *v > 0.0)
    }

    /// Any side length that is given.
    fn any_side(&self) -> Option<f64> {
        self.sides
            .values()
            .copied()
            .find(|v| v.is_finite() && *v > 0.0)
    }

    /// The angle at vertex `p` in radians, given as "A" or as "BAC".
    fn angle(&self, p: &str) -> Option<f64> {
        let p = p.trim().to_uppercase();
        self.angles
            .iter()
            .find(|(k, _)| {
                let k = k.trim().to_uppercase();
                let chars: Vec<char> = k.chars().collect();
                k == p || (chars.len() == 3 && chars[1].to_string() == p)
            })
            .map(|(_, &v)| v)
            .filter(|v| v.is_finite() && *v > 0.0 && *v < 180.0)
            .map(f64::to_radians)
    }
}

/// Sides (a = BC, b = CA, c = AB) and angles (radians, at A, B, C) of a triangle from what is
/// known. What is missing is filled in so it looks like a usual drawing: a 5 cm side, a 60°
/// angle between two given sides, or angles in the proportion 70 : 60 : 50.
fn solve_triangle(
    s: [Option<f64>; 3],
    mut g: [Option<f64>; 3],
) -> Result<([f64; 3], [f64; 3]), String> {
    use std::f64::consts::PI;
    let no_triangle = || "không có tam giác nào với các số đo này".to_string();
    let from_sides = |s: [f64; 3]| -> Result<([f64; 3], [f64; 3]), String> {
        let [a, b, c] = s;
        if a + b <= c || b + c <= a || c + a <= b {
            return Err(no_triangle());
        }
        let angle = |x: f64, y: f64, z: f64| {
            ((y * y + z * z - x * x) / (2.0 * y * z))
                .clamp(-1.0, 1.0)
                .acos()
        };
        Ok((s, [angle(a, b, c), angle(b, c, a), angle(c, a, b)]))
    };
    let from_angles = |g: [f64; 3]| -> Result<([f64; 3], [f64; 3]), String> {
        if g.iter().any(|x| *x <= 1e-9) {
            return Err(no_triangle());
        }
        let (k, len) = (0..3)
            .find_map(|i| s[i].map(|v| (i, v)))
            .unwrap_or((2, 5.0));
        let r = len / g[k].sin();
        Ok(([r * g[0].sin(), r * g[1].sin(), r * g[2].sin()], g))
    };
    let known_g = g.iter().flatten().count();
    let sum: f64 = g.iter().flatten().sum();
    if known_g == 3 && (sum - PI).abs() > 1e-3 {
        return Err("tổng ba góc phải bằng 180°".to_string());
    }
    if known_g == 2 {
        if sum >= PI - 1e-9 {
            return Err("tổng hai góc phải nhỏ hơn 180°".to_string());
        }
        let i = (0..3).find(|&i| g[i].is_none()).unwrap_or(0);
        g[i] = Some(PI - sum);
    }
    if let [Some(a), Some(b), Some(c)] = s {
        return from_sides([a, b, c]);
    }
    if let [Some(x), Some(y), Some(z)] = g {
        return from_angles([x, y, z]);
    }
    if s.iter().flatten().count() == 2 {
        let i = (0..3).find(|&i| s[i].is_none()).unwrap_or(0);
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        if g[j].is_none() && g[k].is_none() {
            // The angle between the two given sides
            let (sj, sk) = (s[j].unwrap_or(5.0), s[k].unwrap_or(5.0));
            let gi = g[i].unwrap_or(PI / 3.0);
            let mut full = [0.0; 3];
            full[i] = (sj * sj + sk * sk - 2.0 * sj * sk * gi.cos()).sqrt();
            full[j] = sj;
            full[k] = sk;
            return from_sides(full);
        }
        // Two sides and the angle opposite one of them
        let (j, k) = if g[j].is_some() { (j, k) } else { (k, j) };
        let (sj, sk, gj) = (
            s[j].unwrap_or(5.0),
            s[k].unwrap_or(5.0),
            g[j].unwrap_or(PI / 3.0),
        );
        let sin_k = sk * gj.sin() / sj;
        if sin_k > 1.0 {
            return Err(no_triangle());
        }
        let gk = sin_k.asin();
        let mut full = [0.0; 3];
        full[j] = gj;
        full[k] = gk;
        full[i] = PI - gj - gk;
        return from_angles(full);
    }
    // Too little to fix the shape: the missing angles share what is left, in the usual proportion
    let usual = [70f64, 60.0, 50.0].map(f64::to_radians);
    let left = PI - sum;
    if left <= 1e-9 {
        return Err(no_triangle());
    }
    let share: f64 = (0..3).filter(|&i| g[i].is_none()).map(|i| usual[i]).sum();
    from_angles([0, 1, 2].map(|i| g[i].unwrap_or(usual[i] * left / share)))
}

/// A shape worked out in cm (y down): its named vertices, whether they are joined as a closed
/// polygon, the vertices marked as right angles, the sides marked equal, a circle's radius.
#[derive(Debug)]
struct Outline {
    points: Vec<(String, Vector2)>,
    closed: bool,
    right_angles: Vec<usize>,
    ticks: Vec<(usize, usize)>,
    radius: Option<f64>,
}

/// The vertices of a shape the reply asks for, with exact lengths and angles.
fn shape_outline(s: &JsonShape) -> Result<Outline, String> {
    use std::f64::consts::PI;
    const LETTERS: &str = "ABCDEFGHIJKL";
    let kind = s.kind.trim().to_lowercase().replace([' ', '-'], "_");
    let names = |n: usize| -> Result<Vec<String>, String> {
        if s.names.is_empty() {
            Ok(LETTERS.chars().take(n).map(String::from).collect())
        } else if s.names.len() == n {
            Ok(s.names.iter().map(|n| n.trim().to_string()).collect())
        } else {
            Err(format!("cần đúng {n} tên đỉnh"))
        }
    };
    let polygon = |names: Vec<String>, pts: Vec<Vector2>| Outline {
        points: names.into_iter().zip(pts).collect(),
        closed: true,
        right_angles: Vec::new(),
        ticks: Vec::new(),
        radius: None,
    };
    let v = Vector2::new;
    let k = kind.as_str();
    if k.contains("triangle") || k == "tam_giac" {
        let n = names(3)?;
        let mut sides = [
            s.side(&n[1], &n[2]),
            s.side(&n[2], &n[0]),
            s.side(&n[0], &n[1]),
        ];
        let mut angles = [s.angle(&n[0]), s.angle(&n[1]), s.angle(&n[2])];
        let (right, iso, equi) = (
            k.contains("right"),
            k.contains("isosceles"),
            k.contains("equilateral"),
        );
        if right && !angles.iter().flatten().any(|a| (a - PI / 2.0).abs() < 1e-9) {
            angles[0] = Some(PI / 2.0);
        }
        if iso {
            // AB = AC, the apex is the first name
            sides[1] = sides[1].or(sides[2]);
            sides[2] = sides[2].or(sides[1]);
            angles[1] = angles[1].or(angles[2]);
            angles[2] = angles[2].or(angles[1]);
            if angles[1].is_none() && !(sides.iter().all(Option::is_some)) {
                let apex = angles[0].unwrap_or(50f64.to_radians());
                angles[1] = Some((PI - apex) / 2.0);
                angles[2] = angles[1];
            }
        }
        if equi {
            let side = sides.iter().flatten().next().copied();
            sides = [None, None, side];
            angles = [Some(PI / 3.0); 3];
        }
        let (len, ang) = solve_triangle(sides, angles)?;
        // The base BC lies flat with B on the left, A above it
        let apex = v(len[2] * ang[1].cos(), -len[2] * ang[1].sin());
        let mut o = polygon(n, vec![apex, v(0.0, 0.0), v(len[0], 0.0)]);
        o.right_angles = (0..3)
            .filter(|&i| (ang[i] - PI / 2.0).abs() < 1e-6)
            .collect();
        if equi {
            o.ticks = vec![(0, 1), (1, 2), (2, 0)];
        } else if iso {
            o.ticks = vec![(0, 1), (2, 0)];
        }
        return Ok(o);
    }
    // Quadrilaterals go counterclockwise from the bottom left: A, B at the bottom, C, D on top
    let quad =
        |pts: [Vector2; 4]| -> Result<Outline, String> { Ok(polygon(names(4)?, pts.to_vec())) };
    match k {
        "square" | "hinh_vuong" => {
            let a = s.any_side().unwrap_or(4.0);
            quad([v(0.0, 0.0), v(a, 0.0), v(a, -a), v(0.0, -a)])
        }
        "rectangle" | "hinh_chu_nhat" => {
            let n = names(4)?;
            let w = s.side(&n[0], &n[1]).or(s.side(&n[2], &n[3])).unwrap_or(5.0);
            let h = s.side(&n[1], &n[2]).or(s.side(&n[0], &n[3])).unwrap_or(3.0);
            quad([v(0.0, 0.0), v(w, 0.0), v(w, -h), v(0.0, -h)])
        }
        "rhombus" | "parallelogram" | "hinh_thoi" | "hinh_binh_hanh" => {
            let n = names(4)?;
            let rhombus = k == "rhombus" || k == "hinh_thoi";
            let w = if rhombus {
                s.any_side().unwrap_or(4.0)
            } else {
                s.side(&n[0], &n[1]).or(s.side(&n[2], &n[3])).unwrap_or(5.0)
            };
            let d = if rhombus {
                w
            } else {
                s.side(&n[0], &n[3]).or(s.side(&n[1], &n[2])).unwrap_or(3.0)
            };
            let alpha = s
                .angle(&n[0])
                .or(s.angle(&n[2]))
                .or(s.angle(&n[1]).or(s.angle(&n[3])).map(|b| PI - b))
                .unwrap_or(PI / 3.0);
            let top = v(d * alpha.cos(), -d * alpha.sin());
            quad([v(0.0, 0.0), v(w, 0.0), v(w, 0.0) + top, top])
        }
        "trapezoid" | "isosceles_trapezoid" | "right_trapezoid" | "hinh_thang" => {
            let n = names(4)?;
            let (right, iso) = (k.contains("right"), k.contains("isosceles"));
            let w = s.side(&n[0], &n[1]).unwrap_or(6.0);
            let t = s.side(&n[2], &n[3]).unwrap_or(w / 2.0);
            let leg = s.side(&n[0], &n[3]);
            let h = s
                .height
                .filter(|h| h.is_finite() && *h > 0.0)
                .or(if right { leg } else { None })
                .or_else(|| {
                    let off = (w - t) / 2.0;
                    leg.filter(|_| iso)
                        .map(|l| (l * l - off * off).sqrt())
                        .filter(|h| h.is_finite() && *h > 0.0)
                })
                .unwrap_or(3.0);
            let dx = if right {
                0.0
            } else if iso {
                (w - t) / 2.0
            } else if let Some(a) = s.angle(&n[0]) {
                h / a.tan()
            } else {
                (w - t) * 0.3
            };
            let mut o = quad([v(0.0, 0.0), v(w, 0.0), v(dx + t, -h), v(dx, -h)])?;
            if right {
                o.right_angles = vec![0, 3];
            }
            Ok(o)
        }
        "regular_polygon" | "polygon" | "da_giac_deu" => {
            let count = if s.names.is_empty() {
                s.n.unwrap_or(6)
            } else {
                s.names.len()
            };
            if !(3..=12).contains(&count) {
                return Err("đa giác đều cần 3 đến 12 đỉnh".to_string());
            }
            let n = names(count)?;
            let a = s.any_side().unwrap_or(3.0);
            // Bottom side first, then turning counterclockwise on screen
            let turn = 2.0 * PI / count as f64;
            let mut p = v(0.0, 0.0);
            let pts = (0..count)
                .map(|i| {
                    let here = p;
                    let dir = i as f64 * turn;
                    p += v(dir.cos(), -dir.sin()) * a;
                    here
                })
                .collect();
            Ok(polygon(n, pts))
        }
        "circle" | "duong_tron" => {
            let name = s
                .names
                .first()
                .map(|n| n.trim().to_string())
                .unwrap_or_else(|| "O".to_string());
            Ok(Outline {
                points: vec![(name, v(0.0, 0.0))],
                closed: false,
                right_angles: Vec::new(),
                ticks: Vec::new(),
                radius: Some(
                    s.radius
                        .or(s.any_side())
                        .filter(|r| r.is_finite() && *r > 0.0)
                        .unwrap_or(3.0),
                ),
            })
        }
        _ => Err("không biết hình này".to_string()),
    }
}

/// Turn the reply's "shapes" into points (pixels from the anchor), sides, equal marks and
/// right-angle marks, computed here instead of by the model. Returns what could not be built.
fn expand_shapes(geom: &mut GeometryJson, cm: f64) -> Vec<String> {
    let shapes = std::mem::take(&mut geom.shapes);
    if shapes.is_empty() {
        return Vec::new();
    }
    if geom.on_axes() {
        return vec!["hình dựng sẵn không vẽ chung với hệ trục".to_string()];
    }
    let key = |n: &str| n.trim().to_uppercase();
    let mut warnings = Vec::new();
    for shape in &shapes {
        let o = match shape_outline(shape) {
            Ok(o) => o,
            Err(e) => {
                warnings.push(format!("{}: {e}", shape.kind));
                continue;
            }
        };
        let (mut lo, mut hi) = (o.points[0].1, o.points[0].1);
        for (_, p) in &o.points {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let middle = (lo + hi) * 0.5;
        let at = |p: Vector2| (p - middle) * cm + Vector2::new(shape.x, shape.y);
        let names: Vec<String> = o.points.iter().map(|(n, _)| n.clone()).collect();
        // The shape decides where its vertices are
        geom.points
            .retain(|p| !names.iter().any(|n| key(n) == key(&p.name)));
        for (name, p) in &o.points {
            let p = at(*p);
            geom.points.push(JsonPoint {
                name: name.clone(),
                x: p.x,
                y: p.y,
            });
        }
        if o.closed {
            for i in 0..names.len() {
                let j = (i + 1) % names.len();
                let ticks = o
                    .ticks
                    .iter()
                    .any(|&(a, b)| (a, b) == (i, j) || (a, b) == (j, i))
                    .then_some(1u8);
                let same = |l: &JsonLine| {
                    let (a, b) = (key(&l.p1), key(&l.p2));
                    (a == key(&names[i]) && b == key(&names[j]))
                        || (a == key(&names[j]) && b == key(&names[i]))
                };
                // A side the reply lists itself keeps its style
                if let Some(l) = geom.lines.iter_mut().find(|l| same(l)) {
                    l.ticks = l.ticks.or(ticks);
                } else {
                    geom.lines.push(JsonLine {
                        p1: names[i].clone(),
                        p2: names[j].clone(),
                        style: None,
                        ticks,
                    });
                }
            }
        }
        for &i in &o.right_angles {
            let n = names.len();
            geom.right_angles.push(JsonRightAngle {
                vertex: names[i].clone(),
                arm1: names[(i + n - 1) % n].clone(),
                arm2: names[(i + 1) % n].clone(),
            });
        }
        if let Some(r) = o.radius {
            geom.circles.push(JsonCircle {
                center: names[0].clone(),
                radius: Some(r * cm),
                through: None,
                style: None,
            });
        }
    }
    warnings
}

#[derive(serde::Deserialize, Debug, Clone)]
struct JsonSolid {
    kind: String,
    #[serde(default)]
    names: Vec<String>,
    /// "center", or the name of the base vertex the apex stands above
    #[serde(default)]
    apex: Option<String>,
    #[serde(default)]
    foot: Option<String>,
    #[serde(default)]
    diagonals: bool,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    width: Option<f64>,
    #[serde(default)]
    height: Option<f64>,
}

impl JsonSolid {
    /// The solid this asks for, or why not.
    fn spec(&self) -> Result<rnote_compose::geometry::SolidSpec, String> {
        use rnote_compose::geometry::{ApexFoot, SolidKind, SolidSpec};
        let k = self.kind.trim().to_lowercase().replace([' ', '-'], "_");
        let kind = match k.as_str() {
            "cube" | "lap_phuong" => SolidKind::Cube,
            "cuboid" | "box" | "rectangular_box" | "hinh_hop" => SolidKind::Cuboid,
            "triangular_prism" | "prism" | "lang_tru" => SolidKind::TriangularPrism,
            "tetrahedron" | "tu_dien" => SolidKind::Tetrahedron,
            "triangular_pyramid" => SolidKind::TriangularPyramid,
            "square_pyramid" | "pyramid" | "quadrilateral_pyramid" => SolidKind::SquarePyramid,
            "cone" | "non" => SolidKind::Cone,
            "cylinder" | "tru" => SolidKind::Cylinder,
            "sphere" | "ball" | "cau" => SolidKind::Sphere,
            _ => return Err(format!("không biết khối '{}'", self.kind)),
        };
        let first_base = match kind {
            SolidKind::TriangularPyramid | SolidKind::SquarePyramid => self.names.get(1),
            SolidKind::Tetrahedron => self.names.get(1),
            _ => None,
        };
        let apex = match self.apex.as_deref().map(str::trim) {
            Some(a)
                if !a.eq_ignore_ascii_case("center")
                    && (first_base.is_none_or(|b| b.trim().eq_ignore_ascii_case(a))) =>
            {
                ApexFoot::FirstVertex
            }
            _ => ApexFoot::Center,
        };
        Ok(SolidSpec {
            kind,
            names: self.names.iter().map(|n| n.trim().to_string()).collect(),
            apex,
            foot: self.foot.clone(),
            diagonals: self.diagonals,
        })
    }
}

#[derive(serde::Deserialize, Debug, Default, Clone)]
#[serde(default)]
struct JsonAxes {
    x_min: Option<f64>,
    x_max: Option<f64>,
    y_min: Option<f64>,
    y_max: Option<f64>,
    unit: Option<f64>,
}

#[derive(serde::Deserialize, Debug)]
struct JsonGraph {
    f: String,
    #[serde(default)]
    table: bool,
    /// [a, b] as numbers or formulas ("-pi", "2*pi"), or "[a; b]"
    #[serde(default)]
    domain: Option<serde_json::Value>,
}

impl JsonGraph {
    /// The function with its domain, or why it cannot be read.
    fn function(&self) -> Result<Function, String> {
        let f = Function::parse(&self.f)?;
        let num = |v: &serde_json::Value| match v {
            serde_json::Value::Number(n) => n.as_f64().ok_or_else(|| "số không hợp lệ".to_string()),
            serde_json::Value::String(s) => rnote_engine::graph::parse_number(s),
            _ => Err("miền khảo sát không hợp lệ".to_string()),
        };
        let (a, b) = match &self.domain {
            None | Some(serde_json::Value::Null) => return Ok(f),
            Some(serde_json::Value::String(s)) => rnote_engine::graph::parse_domain(s)?,
            Some(serde_json::Value::Array(v)) if v.len() == 2 => (num(&v[0])?, num(&v[1])?),
            Some(_) => return Err("miền khảo sát dạng [a, b]".to_string()),
        };
        Ok(f.with_domain(a, b))
    }
}

/// The Oxy frame the reply asks for, with O at `anchor`; None for a plain geometry reply.
fn graph_frame(geom: &GeometryJson, anchor: Vector2) -> Option<GraphFrame> {
    if geom.axes.is_none() && geom.graphs.is_empty() {
        return None;
    }
    let a = geom.axes.clone().unwrap_or_default();
    let range = |lo: Option<f64>, hi: Option<f64>| {
        let lo = lo.unwrap_or(-5.0).clamp(-50.0, 49.0);
        (lo, hi.unwrap_or(5.0).clamp(lo + 1.0, 50.0))
    };
    Some(GraphFrame {
        origin: anchor,
        unit: a.unit.unwrap_or(40.0).clamp(10.0, 200.0),
        x_range: range(a.x_min, a.x_max),
        y_range: range(a.y_min, a.y_max),
    })
}

#[derive(serde::Deserialize, Debug)]
struct JsonRename {
    from: String,
    to: String,
}

#[derive(serde::Deserialize, Debug)]
struct JsonLineRef {
    p1: String,
    p2: String,
}

#[derive(serde::Deserialize, Debug)]
struct JsonPoint {
    name: String,
    x: f64,
    y: f64,
}

#[derive(serde::Deserialize, Debug)]
struct JsonLine {
    p1: String,
    p2: String,
    #[serde(default)]
    style: Option<String>,
    /// Equal-side marks: 1, 2 or 3 strokes across the segment (0 removes them)
    #[serde(default)]
    ticks: Option<u8>,
}

#[derive(serde::Deserialize, Debug)]
struct JsonCircle {
    center: String,
    #[serde(default)]
    radius: Option<f64>,
    #[serde(default)]
    through: Option<String>,
    #[serde(default)]
    style: Option<String>,
}

/// "dashed" / "dash" / "nét đứt" ... -> a line style; None when not given or not understood.
fn line_style(style: Option<&str>) -> Option<LineStyle> {
    let s = style?.to_lowercase();
    if s.contains("bold") || s.contains("thick") || s.contains("đậm") {
        Some(LineStyle::Bold)
    } else if s.contains("dashdot") || s.contains("dash-dot") || s.contains("chấm gạch") {
        Some(LineStyle::DashDot)
    } else if s.contains("dash") || s.contains("đứt") {
        Some(LineStyle::Dashed)
    } else if s.contains("dot") || s.contains("chấm") {
        Some(LineStyle::Dotted)
    } else if s.contains("solid") || s.contains("liền") {
        Some(LineStyle::Solid)
    } else {
        None
    }
}

#[derive(serde::Deserialize, Debug)]
struct JsonRightAngle {
    vertex: String,
    arm1: String,
    arm2: String,
}

#[derive(serde::Deserialize, Debug)]
struct JsonConstruction {
    op: String,
    #[serde(default)]
    of: Vec<String>,
    #[serde(default)]
    name: Option<String>,
    /// Names of several created points, e.g. the two tangent points
    #[serde(default)]
    names: Vec<String>,
    /// Where a "point_on" point sits on its segment: 0 at the first point, 1 at the second
    #[serde(default)]
    ratio: Option<f64>,
}

/// The JSON object in a model reply, tolerating markdown fences or text around it.
fn parse_geometry(reply: &str) -> Result<GeometryJson, String> {
    let (Some(start), Some(end)) = (reply.find('{'), reply.rfind('}')) else {
        return Err("AI không trả về JSON hình học.".to_string());
    };
    serde_json::from_str(&reply[start..=end])
        .map_err(|e| format!("JSON hình học không hợp lệ: {e}"))
}

/// Build the figure the model described. Names not defined in the reply are looked up among
/// `existing` canvas points. Returns the figure and warnings for steps that could not be built.
fn build_figure(geom: &GeometryJson, existing: &[(String, Vector2)]) -> (MathFigure, Vec<String>) {
    let mut fig = MathFigure::new();
    let warnings = apply_geometry_to_figure(&mut fig, geom, existing);
    (fig, warnings)
}

/// Point names the reply uses without defining them (in "points" or as a construction result),
/// i.e. points it expects on the canvas already.
fn referenced_names(geom: &GeometryJson) -> Vec<String> {
    let key = |n: &str| n.trim().to_uppercase();
    let defined: std::collections::HashSet<String> = geom
        .points
        .iter()
        .map(|p| key(&p.name))
        .chain(geom.solids.iter().flat_map(|s| {
            s.names
                .iter()
                .chain(s.foot.iter())
                .map(|n| key(n))
                .collect::<Vec<_>>()
        }))
        .chain(geom.constructions.iter().flat_map(|c| {
            c.name
                .iter()
                .flat_map(|n| n.split(','))
                .map(key)
                .chain(c.names.iter().map(|n| key(n)))
                .collect::<Vec<_>>()
        }))
        .collect();
    let mut used: Vec<String> = geom
        .lines
        .iter()
        .flat_map(|l| [l.p1.clone(), l.p2.clone()])
        .chain(
            geom.circles
                .iter()
                .flat_map(|c| std::iter::once(c.center.clone()).chain(c.through.clone())),
        )
        .chain(geom.constructions.iter().flat_map(|c| c.of.clone()))
        .chain(
            geom.right_angles
                .iter()
                .flat_map(|r| [r.vertex.clone(), r.arm1.clone(), r.arm2.clone()]),
        )
        .filter(|n| !n.trim().is_empty() && !defined.contains(&key(n)))
        .collect();
    used.sort();
    used.dedup();
    used
}

/// Whether the reply asks to delete anything.
fn wants_removal(geom: &GeometryJson) -> bool {
    geom.remove_all
        || !geom.remove_points.is_empty()
        || !geom.remove_lines.is_empty()
        || !geom.remove_circles.is_empty()
}

/// Delete the points (with their lines and circles), lines (by end point names) and circles
/// (by center name) the reply lists. Returns whether anything was deleted.
fn remove_elements(fig: &mut MathFigure, geom: &GeometryJson) -> bool {
    fn key(name: &str) -> String {
        name.trim().to_uppercase()
    }
    let id_of = |fig: &MathFigure, name: &str| {
        fig.points
            .values()
            .find(|p| p.label.as_deref().map(key) == Some(key(name)))
            .map(|p| p.id)
    };
    let before = (fig.points.len(), fig.lines.len(), fig.circles.len());
    for rm in &geom.remove_lines {
        if let (Some(p1), Some(p2)) = (id_of(fig, &rm.p1), id_of(fig, &rm.p2)) {
            fig.lines
                .retain(|_, l| !((l.p1 == p1 && l.p2 == p2) || (l.p1 == p2 && l.p2 == p1)));
        }
    }
    for rm in &geom.remove_circles {
        if let Some(c) = id_of(fig, rm) {
            fig.circles.retain(|_, x| x.center != c);
        }
    }
    for rm in &geom.remove_points {
        if let Some(pid) = id_of(fig, rm) {
            fig.points.remove(&pid);
            fig.lines.retain(|_, l| l.p1 != pid && l.p2 != pid);
            fig.circles
                .retain(|_, c| c.center != pid && c.through_point != Some(pid));
            fig.right_angles
                .retain(|m| m.vertex != pid && m.arm1 != pid && m.arm2 != pid);
            fig.ellipses
                .retain(|e| ![e.center, e.end_a, e.end_b].contains(&pid));
        }
    }
    // Unnamed helper points (intersections, line ends) left without any line or circle go too
    let used: std::collections::HashSet<PointId> = fig
        .lines
        .values()
        .flat_map(|l| [l.p1, l.p2])
        .chain(
            fig.circles
                .values()
                .flat_map(|c| [Some(c.center), c.through_point])
                .flatten(),
        )
        .chain(
            fig.ellipses
                .iter()
                .flat_map(|e| [e.center, e.end_a, e.end_b]),
        )
        .chain(fig.derived.iter().flat_map(|d| d.how.inputs()))
        .collect();
    if (fig.lines.len(), fig.circles.len()) != (before.1, before.2) || fig.points.len() != before.0
    {
        fig.points
            .retain(|id, p| p.label.is_some() || used.contains(id));
        fig.right_angles.retain(|m| {
            [m.vertex, m.arm1, m.arm2]
                .iter()
                .all(|id| fig.points.contains_key(id))
        });
    }
    (fig.points.len(), fig.lines.len(), fig.circles.len()) != before
}

/// Where lines AB and CD cross; None when they are parallel.
fn line_line(a: Vector2, b: Vector2, c: Vector2, d: Vector2) -> Option<Vector2> {
    let (r, q) = (b - a, d - c);
    let den = r.x * q.y - r.y * q.x;
    if den.abs() < 1e-9 * r.length() * q.length().max(1e-12) {
        return None;
    }
    let t = ((c - a).x * q.y - (c - a).y * q.x) / den;
    Some(a + r * t)
}

/// Apply `GeometryJson` operations directly onto an existing (or new) `MathFigure`.
/// This allows AI to edit a user's clicked/selected figure in-place (moving points, resizing circles,
/// adding constructions/lines/circles, changing styles, renaming, or removing elements).
fn apply_geometry_to_figure(
    fig: &mut MathFigure,
    geom: &GeometryJson,
    existing: &[(String, Vector2)],
) -> Vec<String> {
    fn key(name: &str) -> String {
        name.trim().to_uppercase()
    }
    fn resolve(
        fig: &mut MathFigure,
        ids: &mut HashMap<String, PointId>,
        existing: &[(String, Vector2)],
        name: &str,
    ) -> Option<PointId> {
        if let Some(&id) = ids.get(&key(name)) {
            return Some(id);
        }
        if let Some(id) = fig.find_point_by_label(name) {
            ids.insert(key(name), id);
            return Some(id);
        }
        let (label, pos) = existing.iter().find(|(l, _)| key(l) == key(name))?;
        let id = fig.add_point(*pos, Some(label.clone()));
        ids.insert(key(name), id);
        Some(id)
    }

    /// Add or update one circle; false when its points do not exist (yet).
    fn add_circle(
        fig: &mut MathFigure,
        ids: &mut HashMap<String, PointId>,
        existing: &[(String, Vector2)],
        c: &JsonCircle,
    ) -> bool {
        let Some(o) = resolve(fig, ids, existing, &c.center) else {
            return false;
        };
        let through = match c.through.as_deref() {
            Some(t) => match resolve(fig, ids, existing, t) {
                Some(t) => Some(t),
                None => return false,
            },
            None => None,
        };
        let Some(r) = through
            .map(|t| (fig.points[&t].pos - fig.points[&o].pos).length())
            .or(c.radius)
            .filter(|r| *r > 0.0)
        else {
            return false;
        };
        // If there is already a circle with center `o` in the figure and an explicit radius/style was given,
        // update it in-place when `c.radius` is specified and only 1 circle is centered at `o`.
        let existing_at_o: Vec<_> = fig
            .circles
            .values()
            .filter(|x| x.center == o)
            .map(|x| x.id)
            .collect();
        if existing_at_o.len() == 1 && through.is_none() && c.radius.is_some() {
            let cid = existing_at_o[0];
            let through_pt = fig.circles.get(&cid).and_then(|circ| circ.through_point);
            let center_pos = fig.points[&o].pos;
            if let Some(circ) = fig.circles.get_mut(&cid) {
                circ.radius = r;
                if let Some(style) = line_style(c.style.as_deref()) {
                    circ.style = style;
                }
            }
            if let Some(tp_id) = through_pt
                && let Some(tp) = fig.points.get_mut(&tp_id)
            {
                let dir = (tp.pos - center_pos)
                    .try_normalize()
                    .unwrap_or_else(|| Vector2::new(1.0, 0.0));
                tp.pos = center_pos + dir * r;
            }
            return true;
        }

        // Already drawn, e.g. by a circumcircle construction
        if let Some(cid) = fig
            .circles
            .values()
            .find(|x| x.center == o && (x.radius - r).abs() < 0.5)
            .map(|x| x.id)
        {
            if let Some(style) = line_style(c.style.as_deref())
                && let Some(circ) = fig.circles.get_mut(&cid)
            {
                circ.style = style;
            }
        } else {
            let id = match through {
                Some(t) => fig.add_circle_through(o, t),
                None => fig.add_circle_radius(o, r),
            };
            if let Some(style) = line_style(c.style.as_deref()) {
                fig.circles.get_mut(&id).unwrap().style = style;
            }
        }
        true
    }

    if geom.replace {
        *fig = MathFigure::new();
    }

    // 1. Removals
    remove_elements(fig, geom);

    let mut ids = HashMap::new();
    for (&id, pt) in &fig.points {
        if let Some(ref lbl) = pt.label {
            ids.insert(key(lbl), id);
        }
    }
    let mut warnings = Vec::new();

    // 2. Renames
    for rn in &geom.rename {
        let kf = key(&rn.from);
        if let Some(pid) = ids.remove(&kf) {
            if let Some(pt) = fig.points.get_mut(&pid) {
                pt.label = Some(rn.to.trim().to_string());
            }
            ids.insert(key(&rn.to), pid);
        }
    }

    // 3. Solids, so points, lines and constructions can use their vertices
    for solid in &geom.solids {
        match solid.spec() {
            Ok(spec) => {
                let size = Vector2::new(
                    solid.width.unwrap_or(260.0).clamp(60.0, 800.0),
                    solid.height.unwrap_or(240.0).clamp(60.0, 800.0),
                );
                let center = Vector2::new(solid.x, solid.y);
                let before: std::collections::HashSet<PointId> =
                    fig.points.keys().copied().collect();
                fig.build_solid(&spec, center - size * 0.5, center + size * 0.5, false);
                for (&id, pt) in &fig.points {
                    if !before.contains(&id)
                        && let Some(ref lbl) = pt.label
                    {
                        ids.insert(key(lbl), id);
                    }
                }
            }
            Err(e) => warnings.push(e),
        }
    }

    // 4. Points (update existing point position in-place or add new point)
    for p in &geom.points {
        let kp = key(&p.name);
        let new_pos = Vector2::new(p.x, p.y);
        if let Some(&existing_id) = ids.get(&kp) {
            if let Some(pt) = fig.points.get_mut(&existing_id) {
                pt.pos = new_pos;
            }
            // Update radii of any circles centered at or passing through this point
            let updates: Vec<_> = fig
                .circles
                .values()
                .filter_map(|c| {
                    let tp = c.through_point?;
                    if c.center == existing_id || tp == existing_id {
                        let c_pos = fig.points.get(&c.center)?.pos;
                        let t_pos = fig.points.get(&tp)?.pos;
                        Some((c.id, (t_pos - c_pos).length()))
                    } else {
                        None
                    }
                })
                .collect();
            for (cid, new_r) in updates {
                if let Some(c) = fig.circles.get_mut(&cid) {
                    c.radius = new_r;
                }
            }
        } else {
            let id = fig.add_point(new_pos, Some(p.name.trim().to_string()));
            ids.insert(kp, id);
        }
    }
    // Circles on known points come before constructions (tangents need their circle);
    // circles on construction points (e.g. a circumcenter) are retried after them.
    let pending_circles: Vec<&JsonCircle> = geom
        .circles
        .iter()
        .filter(|c| !add_circle(fig, &mut ids, existing, c))
        .collect();
    for c in &geom.constructions {
        let Some(pts) =
            c.of.iter()
                .map(|n| resolve(fig, &mut ids, existing, n))
                .collect::<Option<Vec<PointId>>>()
        else {
            warnings.push(format!("{}: thiếu điểm {}", c.op, c.of.join(",")));
            continue;
        };
        let name = c.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let created = match (c.op.to_lowercase().as_str(), pts.as_slice()) {
            ("midpoint", &[a, b]) => {
                let m = (fig.points[&a].pos + fig.points[&b].pos) * 0.5;
                let id = fig.add_point(m, Some(name.unwrap_or("M").to_string()));
                fig.derive(id, rnote_compose::geometry::Derivation::Midpoint { a, b });
                Some(id)
            }
            ("altitude" | "perpendicular", &[a, b, c]) => {
                fig.add_altitude(a, b, c, name).map(|(p, _)| p)
            }
            ("median", &[a, b, c]) => fig.add_median(a, b, c, name).map(|(p, _)| p),
            ("bisector", &[a, b, c]) => fig.add_angle_bisector(a, b, c, name).map(|(p, _)| p),
            ("centroid", &[a, b, c]) => {
                fig.add_triangle_center(a, b, c, TriangleCenterType::Centroid, false)
            }
            ("orthocenter", &[a, b, c]) => {
                fig.add_triangle_center(a, b, c, TriangleCenterType::Orthocenter, false)
            }
            ("circumcenter" | "circumcircle", &[a, b, c]) => {
                fig.add_triangle_center(a, b, c, TriangleCenterType::Circumcenter, false)
            }
            ("incenter" | "incircle", &[a, b, c]) => {
                fig.add_triangle_center(a, b, c, TriangleCenterType::Incenter, false)
            }
            ("tangents", &[p, o]) => {
                match fig
                    .circles
                    .values()
                    .find(|circ| circ.center == o)
                    .map(|circ| circ.id)
                {
                    Some(circle) => {
                        let names = if c.names.is_empty() {
                            name.map(|n| n.split(',').map(str::to_string).collect())
                                .unwrap_or_default()
                        } else {
                            c.names.clone()
                        };
                        let lines = fig.add_tangents_from_point(p, circle);
                        for (line, n) in lines.iter().zip(&names) {
                            let t = fig.lines[line].p2;
                            fig.points.get_mut(&t).unwrap().label = Some(n.trim().to_string());
                            ids.insert(key(n), t);
                        }
                    }
                    None => warnings.push(format!("tangents: không có đường tròn tâm {}", c.of[1])),
                }
                None
            }
            ("intersection", &[a, b, c2, d]) => {
                let at = |id: PointId| fig.points[&id].pos;
                match line_line(at(a), at(b), at(c2), at(d)) {
                    Some(p) => {
                        let id = fig.add_point(p, Some(name.unwrap_or("I").to_string()));
                        fig.derive(
                            id,
                            rnote_compose::geometry::Derivation::LineLine { a, b, c: c2, d },
                        );
                        Some(id)
                    }
                    None => {
                        warnings.push(format!(
                            "{}{} và {}{} song song, không cắt nhau",
                            c.of[0], c.of[1], c.of[2], c.of[3]
                        ));
                        None
                    }
                }
            }
            ("point_on", &[a, b]) => {
                let t = c.ratio.filter(|t| t.is_finite()).unwrap_or(0.5);
                let p = fig.points[&a].pos + (fig.points[&b].pos - fig.points[&a].pos) * t;
                let id = fig.add_point(p, Some(name.unwrap_or("M").to_string()));
                fig.derive(
                    id,
                    rnote_compose::geometry::Derivation::Affine { a, b, u: t, v: 0.0 },
                );
                Some(id)
            }
            ("reflect" | "symmetric", &[p, o]) => {
                let q = fig.points[&o].pos * 2.0 - fig.points[&p].pos;
                let id = fig.add_point(q, Some(name.unwrap_or("P'").to_string()));
                fig.derive(
                    id,
                    rnote_compose::geometry::Derivation::Affine {
                        a: p,
                        b: o,
                        u: 2.0,
                        v: 0.0,
                    },
                );
                Some(id)
            }
            ("reflect" | "symmetric", &[p, a, b]) => {
                // Through the hidden foot H of the perpendicular: the image is P + 2·PH
                let (pp, pa, pb) = (fig.points[&p].pos, fig.points[&a].pos, fig.points[&b].pos);
                let d = pb - pa;
                let foot = pa + d * ((pp - pa).dot(d) / d.length_squared().max(1e-12));
                let h = fig.add_point(foot, None);
                if let Some(hp) = fig.points.get_mut(&h) {
                    hp.visible = false;
                }
                fig.derive(h, rnote_compose::geometry::Derivation::Foot { p, a, b });
                let id = fig.add_point(foot * 2.0 - pp, Some(name.unwrap_or("P'").to_string()));
                fig.derive(
                    id,
                    rnote_compose::geometry::Derivation::Affine {
                        a: p,
                        b: h,
                        u: 2.0,
                        v: 0.0,
                    },
                );
                Some(id)
            }
            ("parallel", &[p, a, b]) => {
                // P + AB: the segment from P is parallel to AB and as long
                let q = fig.points[&p].pos + fig.points[&b].pos - fig.points[&a].pos;
                let id = fig.add_point(q, Some(name.unwrap_or("Q").to_string()));
                fig.derive(
                    id,
                    rnote_compose::geometry::Derivation::Frame {
                        o: a,
                        a: p,
                        b,
                        c: a,
                        u: 1.0,
                        v: 1.0,
                        w: 0.0,
                    },
                );
                fig.add_segment(p, id);
                Some(id)
            }
            _ => {
                warnings.push(format!(
                    "Không dựng được bước '{}' ({})",
                    c.op,
                    c.of.join(",")
                ));
                None
            }
        };
        if let (Some(id), Some(n)) = (created, name) {
            if let Some(p) = fig.points.get_mut(&id) {
                p.label = Some(n.to_string());
            }
            ids.insert(key(n), id);
        }
    }
    for c in pending_circles {
        if !add_circle(fig, &mut ids, existing, c) {
            warnings.push(format!("Đường tròn tâm {}: thiếu dữ liệu", c.center));
        }
    }
    for l in &geom.lines {
        match (
            resolve(fig, &mut ids, existing, &l.p1),
            resolve(fig, &mut ids, existing, &l.p2),
        ) {
            // Already drawn: update style if requested
            (Some(a), Some(b)) => {
                if let Some(existing_line_id) = fig
                    .lines
                    .values()
                    .find(|x| (x.p1, x.p2) == (a, b) || (x.p1, x.p2) == (b, a))
                    .map(|x| x.id)
                {
                    if let Some(style) = line_style(l.style.as_deref())
                        && let Some(line) = fig.lines.get_mut(&existing_line_id)
                    {
                        line.style = style;
                    }
                    if let Some(t) = l.ticks
                        && let Some(line) = fig.lines.get_mut(&existing_line_id)
                    {
                        line.tick_marks = t.min(3);
                    }
                } else {
                    let id = fig.add_segment(a, b);
                    if let Some(style) = line_style(l.style.as_deref()) {
                        fig.lines.get_mut(&id).unwrap().style = style;
                    }
                    if let Some(t) = l.ticks {
                        fig.lines.get_mut(&id).unwrap().tick_marks = t.min(3);
                    }
                }
            }
            _ => warnings.push(format!("Đoạn {}{}: thiếu điểm", l.p1, l.p2)),
        }
    }
    for ra in &geom.right_angles {
        let pts = [&ra.vertex, &ra.arm1, &ra.arm2].map(|n| resolve(fig, &mut ids, existing, n));
        if let [Some(v), Some(a1), Some(a2)] = pts {
            fig.add_right_angle(v, a1, a2, 8.0);
        }
    }
    // Points the reply moved carry their constructions along
    fig.update_derived();
    fig.auto_detect_intersections();
    warnings
}

/// One request to the API with curl (bundled with Windows 10+ and Linux): POST `body` or GET.
/// The API key goes through stdin so it never shows up in the process list.
fn call_api(
    cfg: &AiConfig,
    path: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let url = format!("{}/{path}", cfg.base_url.trim().trim_end_matches('/'));
    // One file per request: two requests in flight must not share (and delete) one body file
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let body_path =
        std::env::temp_dir().join(format!("pentapen-ai-{}-{n}.json", std::process::id()));
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--max-time", "180", &url])
        .args(["-H", "Content-Type: application/json", "-H", "@-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(body) = body {
        std::fs::write(&body_path, body.to_string()).map_err(|e| e.to_string())?;
        cmd.args(["-X", "POST", "--data-binary"])
            .arg(format!("@{}", body_path.display()));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashing up
    }
    let result = (|| {
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Không chạy được curl: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let auth = if cfg.api_key.trim().is_empty() {
                String::new()
            } else {
                format!("Authorization: Bearer {}\n", cfg.api_key.trim())
            };
            stdin
                .write_all(auth.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        child.wait_with_output().map_err(|e| e.to_string())
    })();
    if body.is_some() {
        let _ = std::fs::remove_file(&body_path);
    }
    let out = result?;
    if !out.status.success() {
        return Err(format!(
            "Không kết nối được {url}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| {
        let text = String::from_utf8_lossy(&out.stdout);
        format!(
            "API trả về dữ liệu lạ: {}",
            text.chars().take(300).collect::<String>()
        )
    })?;
    // Gemini sometimes wraps the error in a list
    if let Some(msg) = ["/error/message", "/0/error/message"]
        .iter()
        .find_map(|p| v.pointer(p).and_then(|m| m.as_str()))
    {
        return Err(format!("API báo lỗi: {msg}"));
    }
    Ok(v)
}

/// One chat completion: the model's reply text.
/// `history`: the last exchanges (user and assistant messages), so "now add the altitude from A"
/// knows what was drawn before.
fn chat_completion(
    cfg: &AiConfig,
    history: &[serde_json::Value],
    user: &str,
) -> Result<String, String> {
    let mut messages = vec![serde_json::json!({"role": "system", "content": SYSTEM_PROMPT})];
    messages.extend(history.iter().cloned());
    messages.push(serde_json::json!({"role": "user", "content": user}));
    let mut body = serde_json::json!({
        "model": cfg.model.trim(),
        "messages": messages,
    });
    // JSON mode where the service is known to support it (custom servers may reject the field)
    if matches!(PROVIDERS[provider_index(cfg)].id, "gemini" | "openai") {
        body["response_format"] = serde_json::json!({"type": "json_object"});
    }
    call_api(cfg, "chat/completions", Some(&body))?
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .map(str::to_string)
        .ok_or_else(|| "API không trả về nội dung (choices[0].message.content).".to_string())
}

/// The models the key can use (checks the key and the URL at the same time).
fn list_models(cfg: &AiConfig) -> Result<Vec<String>, String> {
    let v = call_api(cfg, "models", None)?;
    let mut models: Vec<String> = v
        .pointer("/data")
        .and_then(|d| d.as_array())
        .ok_or_else(|| "API không trả về danh sách model.".to_string())?
        .iter()
        .filter_map(|m| m.get("id")?.as_str())
        // Gemini lists "models/gemini-2.5-flash" but expects "gemini-2.5-flash"
        .map(|id| id.trim_start_matches("models/").to_string())
        .collect();
    models.sort();
    Ok(models)
}

mod imp {
    use super::*;

    #[derive(Default, Debug, CompositeTemplate)]
    #[template(resource = "/com/github/flxzt/rnote/ui/aimenu.ui")]
    pub(crate) struct RnAiMenu {
        #[template_child]
        pub(crate) panel: TemplateChild<gtk4::Box>,
        #[template_child]
        pub(crate) header: TemplateChild<gtk4::Box>,
        #[template_child]
        pub(crate) close_button: TemplateChild<Button>,
        #[template_child]
        pub(crate) bubble: TemplateChild<Button>,
        #[template_child]
        pub(crate) provider_dropdown: TemplateChild<gtk4::DropDown>,
        #[template_child]
        pub(crate) key_hint_label: TemplateChild<Label>,
        #[template_child]
        pub(crate) model_menubutton: TemplateChild<gtk4::MenuButton>,
        #[template_child]
        pub(crate) animate_check: TemplateChild<gtk4::CheckButton>,
        #[template_child]
        pub(crate) test_button: TemplateChild<Button>,
        #[template_child]
        pub(crate) base_url_entry: TemplateChild<Entry>,
        #[template_child]
        pub(crate) model_entry: TemplateChild<Entry>,
        #[template_child]
        pub(crate) api_key_entry: TemplateChild<PasswordEntry>,
        #[template_child]
        pub(crate) save_key_button: TemplateChild<Button>,
        #[template_child]
        pub(crate) center_status_label: TemplateChild<Label>,
        #[template_child]
        pub(crate) clear_center_button: TemplateChild<Button>,
        #[template_child]
        pub(crate) pick_center_button: TemplateChild<Button>,
        #[template_child]
        pub(crate) center_current_view_button: TemplateChild<Button>,
        #[template_child]
        pub(crate) chat_scroller: TemplateChild<ScrolledWindow>,
        #[template_child]
        pub(crate) chat_box: TemplateChild<gtk4::Box>,
        #[template_child]
        pub(crate) prompt_view: TemplateChild<TextView>,
        #[template_child]
        pub(crate) pick_point_button: TemplateChild<Button>,
        #[template_child]
        pub(crate) send_button: TemplateChild<Button>,
        pub(crate) appwindow: RefCell<Option<glib::WeakRef<RnAppWindow>>>,
        /// Bumped by every point pick, so a stale timeout does not cancel a newer pick
        pub(crate) pick_generation: Cell<u32>,
        /// A request is on its way: sending again waits for it
        pub(crate) busy: Cell<bool>,
        /// Recent user/assistant messages sent along with the next request
        pub(crate) history: RefCell<Vec<serde_json::Value>>,
        /// The ring that follows the finger while a point is being picked
        pub(crate) pick_marker: RefCell<Option<gtk4::Box>>,
        /// The drawing being played (see `play_drawing`), finished at once when the user acts
        pub(crate) drawing:
            Rc<RefCell<Option<(crate::RnCanvas, rnote_engine::engine::DrawAnimation)>>>,
        /// Margins (end, bottom) and pointer position in the parent when a drag started
        pub(crate) drag_origin: Cell<(i32, i32, f64, f64)>,
        /// Where the user tapped an empty part of the board to say where to draw, until the
        /// next request is sent
        pub(crate) picked_spot: Cell<Option<Vector2>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RnAiMenu {
        const NAME: &'static str = "RnAiMenu";
        type Type = super::RnAiMenu;
        type ParentType = Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for RnAiMenu {
        fn constructed(&self) {
            self.parent_constructed();
            self.setup_drag(&self.bubble.get().upcast());
            self.setup_drag(&self.header.get().upcast());
            let obj = self.obj();
            let w = obj.downgrade();
            self.bubble.get().connect_clicked(move |_| {
                if let Some(o) = w.upgrade() {
                    if o.imp().panel.is_visible() {
                        o.close_menu();
                    } else {
                        o.open_menu();
                    }
                }
            });
            let w = obj.downgrade();
            self.close_button.get().connect_clicked(move |_| {
                if let Some(o) = w.upgrade() {
                    o.close_menu();
                }
            });
        }

        fn dispose(&self) {
            self.dispose_template();
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for RnAiMenu {}

    impl RnAiMenu {
        /// Drag the assistant around the board (assistive-touch style) by its bubble or panel header.
        /// A short press still clicks: the drag only claims the gesture after the pointer moved a few pixels.
        /// Positions are measured in the parent: the widget moves under the pointer, so its own
        /// coordinates would feed the movement back and make it jitter in place.
        fn setup_drag(&self, handle: &Widget) {
            let drag = gtk4::GestureDrag::new();
            drag.set_propagation_phase(gtk4::PropagationPhase::Capture);
            let claimed = std::rc::Rc::new(Cell::new(false));
            let pointer_in_parent =
                |o: &super::RnAiMenu, g: &gtk4::GestureDrag, dx: f64, dy: f64| {
                    let (x, y) = g.start_point()?;
                    let handle = g.widget()?;
                    let parent = o.parent()?;
                    let p = gtk4::graphene::Point::new((x + dx) as f32, (y + dy) as f32);
                    handle
                        .compute_point(&parent, &p)
                        .map(|p| (p.x() as f64, p.y() as f64))
                };
            let w = self.obj().downgrade();
            let c = claimed.clone();
            drag.connect_drag_begin(move |g, _, _| {
                c.set(false);
                if let Some(o) = w.upgrade()
                    && let Some((px, py)) = pointer_in_parent(&o, g, 0.0, 0.0)
                {
                    o.imp()
                        .drag_origin
                        .set((o.margin_end(), o.margin_bottom(), px, py));
                }
            });
            let w = self.obj().downgrade();
            drag.connect_drag_update(move |g, dx, dy| {
                let Some(o) = w.upgrade() else { return };
                if !claimed.get() {
                    if dx.hypot(dy) < 6.0 {
                        return;
                    }
                    claimed.set(true);
                    g.set_state(gtk4::EventSequenceState::Claimed);
                }
                let Some((px, py)) = pointer_in_parent(&o, g, dx, dy) else {
                    return;
                };
                let (end, bottom, x0, y0) = o.imp().drag_origin.get();
                o.set_margins_clamped(end - (px - x0) as i32, bottom - (py - y0) as i32);
            });
            handle.add_controller(drag);
        }
    }
}

glib::wrapper! {
    pub(crate) struct RnAiMenu(ObjectSubclass<imp::RnAiMenu>)
        @extends Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Default for RnAiMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl RnAiMenu {
    pub(crate) fn new() -> Self {
        glib::Object::new()
    }

    pub(crate) fn open_menu(&self) {
        let imp = self.imp();
        imp.panel.set_visible(true);
        self.update_center_status();
        imp.prompt_view.grab_focus();
        // The panel makes the widget bigger: keep all of it inside the window once it is laid out
        let w = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(o) = w.upgrade() {
                o.set_margins_clamped(o.margin_end(), o.margin_bottom());
            }
        });
    }

    /// Move the assistant, keeping it fully inside its parent.
    fn set_margins_clamped(&self, end: i32, bottom: i32) {
        let (pw, ph) = self
            .parent()
            .map(|p| (p.width(), p.height()))
            .unwrap_or((i32::MAX, i32::MAX));
        let (_, w, _, _) = self.measure(gtk4::Orientation::Horizontal, -1);
        let (_, h, _, _) = self.measure(gtk4::Orientation::Vertical, w);
        self.set_margin_end(end.clamp(0, (pw - w).max(0)));
        self.set_margin_bottom(bottom.clamp(0, (ph - h).max(0)));
    }

    /// The board was tapped while the pick button waited: put the nearest point's name
    /// (or the coordinates) into the prompt and reopen the chat.
    pub(crate) fn point_picked(&self, pos: Vector2) {
        let imp = self.imp();
        imp.pick_generation
            .set(imp.pick_generation.get().wrapping_add(1));
        self.hide_pick_marker();
        let Some(canvas) = self.appwindow().and_then(|w| w.active_tab_canvas()) else {
            return;
        };
        let reach = 30.0 / canvas.engine_ref().camera.total_zoom().max(0.01);
        let nearest = canvas
            .engine_ref()
            .named_figure_points()
            .into_iter()
            .map(|(name, p)| ((p - pos).length(), name))
            .filter(|(d, _)| *d <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        // Nothing is added to the board: the prompt gets the point's name, or the spot is
        // where the next new drawing goes
        let text = match nearest {
            Some((_, name)) => format!("điểm {name} "),
            None => {
                imp.picked_spot.set(Some(pos));
                "ở vị trí đã chọn ".to_string()
            }
        };
        self.flash_marker(&canvas, pos);
        imp.prompt_view.buffer().insert_at_cursor(&text);
        self.open_menu();
    }

    /// A marker ring at the board position `pos`, placed in the toolbar overlay.
    fn marker_at(&self, canvas: &crate::RnCanvas, pos: Vector2) -> Option<gtk4::Box> {
        const SIZE: i32 = 30;
        let appwindow = self.appwindow()?;
        let overlay = appwindow.overlays().imp().toolbar_overlay.get();
        let p = canvas.engine_ref().camera.transform().transform_point2(pos);
        let p = canvas.compute_point(
            &overlay,
            &gtk4::graphene::Point::new(p.x as f32, p.y as f32),
        )?;
        let marker = self.imp().pick_marker.borrow().clone().unwrap_or_else(|| {
            gtk4::Box::builder()
                .width_request(SIZE)
                .height_request(SIZE)
                .halign(gtk4::Align::Start)
                .valign(gtk4::Align::Start)
                .can_target(false)
                .css_classes(["pick_marker"])
                .build()
        });
        marker.set_margin_start(p.x() as i32 - SIZE / 2);
        marker.set_margin_top(p.y() as i32 - SIZE / 2);
        if marker.parent().is_none() {
            overlay.add_overlay(&marker);
        }
        Some(marker)
    }

    /// While picking: the ring follows the finger or pen, the point is taken where it is let go.
    pub(crate) fn move_pick_marker(&self, pos: Vector2) {
        let Some(canvas) = self.appwindow().and_then(|w| w.active_tab_canvas()) else {
            return;
        };
        // Pressing keeps the pick alive, however long the finger takes to get there
        self.imp()
            .pick_generation
            .set(self.imp().pick_generation.get().wrapping_add(1));
        let marker = self.marker_at(&canvas, pos);
        self.imp().pick_marker.replace(marker);
    }

    pub(crate) fn hide_pick_marker(&self) {
        if let Some(marker) = self.imp().pick_marker.take()
            && let Some(appwindow) = self.appwindow()
        {
            appwindow
                .overlays()
                .imp()
                .toolbar_overlay
                .get()
                .remove_overlay(&marker);
        }
    }

    /// A ring that stays for a moment where the point was picked.
    fn flash_marker(&self, canvas: &crate::RnCanvas, pos: Vector2) {
        let Some(marker) = self.marker_at(canvas, pos) else {
            return;
        };
        let Some(appwindow) = self.appwindow() else {
            return;
        };
        let overlay = appwindow.overlays().imp().toolbar_overlay.get();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            overlay.remove_overlay(&marker);
        });
    }

    /// Wait for one press on the board (see `point_picked`), with a red cursor: the ring follows
    /// the finger until it is let go. Gives up after 5 s without a press, picking nothing.
    fn start_point_pick(&self) {
        const WAIT: std::time::Duration = std::time::Duration::from_secs(5);
        let Some(appwindow) = self.appwindow() else {
            return;
        };
        let Some(canvas) = appwindow.active_tab_canvas() else {
            return;
        };
        let imp = self.imp();
        let generation = imp.pick_generation.get().wrapping_add(1);
        imp.pick_generation.set(generation);
        canvas.set_picking_ai_point(true);
        self.close_menu();
        appwindow.overlays().dispatch_toast_text(
            "Bấm vào vị trí bất kỳ trên bảng trong 5 giây (giữ và kéo để chỉnh, Esc để huỷ).",
            Some(WAIT),
        );
        let this = self.clone();
        glib::timeout_add_local_once(WAIT, move || {
            if this.imp().pick_generation.get() != generation || !canvas.is_picking_ai_point() {
                return;
            }
            canvas.set_picking_ai_point(false);
            this.hide_pick_marker();
            this.append_ai_message("Hết 5 giây, chưa chọn điểm nào.");
            this.open_menu();
        });
    }

    pub(crate) fn close_menu(&self) {
        self.imp().panel.set_visible(false);
    }

    fn appwindow(&self) -> Option<RnAppWindow> {
        self.imp()
            .appwindow
            .borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
    }

    /// Where the next new drawing goes, if the user said: the spot they tapped with the pick
    /// button, or else the center they chose while it is on screen.
    fn chosen_spot(&self, engine: &rnote_engine::Engine) -> Option<Vector2> {
        let view = engine.camera.viewport();
        let on_screen = |p: &Vector2| {
            p.x >= view.mins.x && p.x <= view.maxs.x && p.y >= view.mins.y && p.y <= view.maxs.y
        };
        self.imp()
            .picked_spot
            .get()
            .or_else(|| engine.last_center_point().map(|(p, _)| p).filter(on_screen))
    }

    pub(crate) fn update_center_status(&self) {
        let imp = self.imp();
        if let Some(canvas) = self.appwindow().and_then(|w| w.active_tab_canvas()) {
            let engine = canvas.engine_ref();
            if let Some((_, summary)) = engine.selected_shape_summary() {
                imp.center_status_label.set_markup(&format!(
                    "Đang chọn: <b>{}</b> — AI sẽ sửa, dời, xoay, phóng to trực tiếp trên hình này",
                    glib::markup_escape_text(&summary),
                ));
                return;
            }
            if imp.picked_spot.get().is_some() {
                imp.center_status_label
                    .set_markup("Hình mới sẽ vẽ <b>đúng chỗ anh/chị vừa chạm</b> trên bảng");
                return;
            }
            if self.chosen_spot(&engine).is_some()
                && let Some((_, lbl)) = engine.last_center_point()
            {
                let name = lbl.unwrap_or_else(|| "O".to_string());
                imp.center_status_label.set_markup(&format!(
                    "Hình mới sẽ vẽ quanh tâm <b>{}</b>",
                    glib::markup_escape_text(&name),
                ));
                return;
            }
        }
        imp.center_status_label.set_markup(
            "Hình mới sẽ vẽ vào <b>chỗ trống trên màn hình</b>. Bấm vào một hình để sửa nó,             hoặc nút chấm cạnh ô lệnh rồi chạm chỗ muốn vẽ.",
        );
    }

    fn config_from_ui(&self) -> AiConfig {
        let imp = self.imp();
        AiConfig {
            provider: PROVIDERS
                [(imp.provider_dropdown.selected() as usize).min(PROVIDERS.len() - 1)]
            .id
            .to_string(),
            base_url: imp.base_url_entry.text().trim().to_string(),
            model: imp.model_entry.text().trim().to_string(),
            api_key: imp.api_key_entry.text().trim().to_string(),
            instant_draw: !imp.animate_check.is_active(),
        }
    }

    /// Models offered under the model field's arrow.
    fn set_model_choices(&self, models: &[String]) {
        let imp = self.imp();
        let list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let scroller = ScrolledWindow::builder()
            .child(&list)
            .propagate_natural_height(true)
            .max_content_height(320)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .build();
        let popover = gtk4::Popover::builder().child(&scroller).build();
        for m in models {
            let b = Button::with_label(m);
            b.add_css_class("flat");
            let (entry, popover, m) = (imp.model_entry.get(), popover.clone(), m.clone());
            b.connect_clicked(move |_| {
                entry.set_text(&m);
                popover.popdown();
            });
            list.append(&b);
        }
        imp.model_menubutton.set_popover(Some(&popover));
        imp.model_menubutton.set_sensitive(!models.is_empty());
    }

    /// Provider presets fill the URL and a model; "Thử kết nối" checks the key and lists the models.
    fn setup_providers(&self, initial: usize) {
        let imp = self.imp();
        let show = |this: &Self, i: usize, fill: bool| {
            let imp = this.imp();
            let p = &PROVIDERS[i];
            imp.key_hint_label.set_markup(p.key_hint);
            imp.base_url_entry.set_editable(p.id == "custom");
            if fill && !p.base_url.is_empty() {
                imp.base_url_entry.set_text(p.base_url);
                let model = imp.model_entry.text();
                if !p.models.iter().any(|m| *m == model.as_str()) {
                    imp.model_entry.set_text(p.models[0]);
                }
            }
            let models: Vec<String> = p.models.iter().map(|m| m.to_string()).collect();
            this.set_model_choices(&models);
        };
        imp.provider_dropdown.set_selected(initial as u32);
        // An empty config gets the first preset (Gemini) filled in
        show(self, initial, imp.base_url_entry.text().is_empty());
        let this = self.clone();
        imp.provider_dropdown.connect_selected_notify(move |d| {
            show(
                &this,
                (d.selected() as usize).min(PROVIDERS.len() - 1),
                true,
            );
        });

        let this = self.clone();
        imp.test_button.connect_clicked(move |b| {
            let cfg = this.config_from_ui();
            if cfg.base_url.is_empty() {
                this.append_ai_message("Chưa có Base URL.");
                return;
            }
            b.set_sensitive(false);
            let (this, b) = (this.clone(), b.clone());
            glib::spawn_future_local(async move {
                let model = cfg.model.clone();
                let result = blocking::unblock(move || list_models(&cfg)).await;
                b.set_sensitive(true);
                match result {
                    Ok(models) => {
                        let found = models.iter().any(|m| *m == model);
                        this.append_ai_message(&format!(
                            "Kết nối được. Key dùng được <b>{}</b> model{}.",
                            models.len(),
                            if model.is_empty() || found {
                                String::new()
                            } else {
                                format!(
                                    " <i>Không thấy model \"{}\" trong danh sách, chọn lại ở mũi tên cạnh ô Model.</i>",
                                    glib::markup_escape_text(&model)
                                )
                            }
                        ));
                        if !models.is_empty() {
                            this.set_model_choices(&models);
                        }
                    }
                    Err(e) => this.append_ai_message(&glib::markup_escape_text(&e)),
                }
            });
        });
    }

    pub(crate) fn init(&self, appwindow: &RnAppWindow) {
        let imp = self.imp();
        imp.appwindow.borrow_mut().replace(appwindow.downgrade());

        let config = AiConfig::load();
        imp.base_url_entry.set_text(&config.base_url);
        imp.model_entry.set_text(&config.model);
        imp.api_key_entry.set_text(&config.api_key);
        imp.animate_check.set_active(!config.instant_draw);
        self.setup_providers(provider_index(&config));

        self.append_ai_message(
            "<b>Trợ lý Hình học AI</b>\n\
            • Nhấn chọn một hình bất kỳ trên bảng rồi nhập lệnh (vd: <i>kẻ đường cao AH</i>, <i>vẽ đường tròn nội tiếp</i>, <i>đổi cạnh BC thành nét đứt</i>, <i>tăng bán kính lên 120</i>) để AI chỉnh sửa trực tiếp trên hình đó.\n\
            • Hoặc nhập lệnh vẽ hình mới (vd: <i>vẽ tam giác ABC vuông tại A, AB = 4cm, AC = 3cm</i>). Hình mới tự vào chỗ trống trên màn hình; muốn vẽ đúng chỗ nào thì bấm nút chấm cạnh ô lệnh rồi chạm vào chỗ đó.\n\
            • Dời, xoay, phóng to cả hình (vd: <i>dời tam giác ABC sang phải 3cm</i>, <i>xoay hình 45 độ</i>, <i>phóng to gấp đôi</i>).\n\
            Mở mục <b>Cấu hình API</b> phía trên để thiết lập kết nối.",
        );

        let this = self.clone();
        imp.save_key_button.connect_clicked(move |_| {
            let cfg = this.config_from_ui();
            match cfg.save() {
                Ok(()) => this.append_ai_message(&format!(
                    "Đã lưu cấu hình: <b>{}</b> · mô hình <b>{}</b>",
                    glib::markup_escape_text(&cfg.base_url),
                    glib::markup_escape_text(&cfg.model)
                )),
                Err(e) => this.append_ai_message(&format!(
                    "Không lưu được cấu hình: {}",
                    glib::markup_escape_text(&e.to_string())
                )),
            }
        });

        // Takes effect right away, without "Lưu"
        imp.animate_check.connect_toggled(|c| {
            let mut cfg = AiConfig::load();
            cfg.instant_draw = !c.is_active();
            let _ = cfg.save();
        });

        self.update_center_status();

        let this = self.clone();
        imp.pick_center_button.connect_clicked(move |_| {
            if let Some(appwindow) = this.appwindow()
                && let Some(canvas) = appwindow.active_tab_canvas()
            {
                canvas.set_picking_center(true);
                this.close_menu();
                appwindow.overlays().dispatch_toast_text(
                    "Hãy nhấp chuột hoặc chạm bút lên bảng vẽ để đặt điểm tâm (Esc để huỷ)",
                    None,
                );
            }
        });

        let this = self.clone();
        imp.center_current_view_button.connect_clicked(move |_| {
            if let Some(appwindow) = this.appwindow()
                && let Some(canvas) = appwindow.active_tab_canvas()
            {
                let pos = canvas.engine_ref().camera.viewport_center();
                let mut fig = MathFigure::new();
                fig.add_point(pos, Some("O".to_string()));
                canvas
                    .engine_mut()
                    .set_last_center_point(pos, Some("O".to_string()));
                let flags = canvas.engine_mut().insert_shape(Shape::MathFigure(fig));
                appwindow.handle_widget_flags(flags, &canvas);
                this.update_center_status();
            }
        });

        let this = self.clone();
        imp.clear_center_button.connect_clicked(move |_| {
            if let Some(appwindow) = this.appwindow()
                && let Some(canvas) = appwindow.active_tab_canvas()
            {
                let flags = canvas.engine_mut().clear_shape_selection();
                canvas.engine_mut().last_center_point = None;
                this.imp().picked_spot.set(None);
                appwindow.handle_widget_flags(flags, &canvas);
                this.update_center_status();
            }
        });

        let this = self.clone();
        imp.send_button
            .connect_clicked(move |_| this.send_prompt_entry());
        let this = self.clone();
        imp.pick_point_button
            .connect_clicked(move |_| this.start_point_pick());

        // Enter sends, Shift+Enter inserts a line break
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let this = self.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                && !modifiers.contains(gdk::ModifierType::SHIFT_MASK)
            {
                this.send_prompt_entry();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        imp.prompt_view.add_controller(keys);
    }

    fn send_prompt_entry(&self) {
        let buffer = self.imp().prompt_view.buffer();
        let text = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string();
        if !text.trim().is_empty() {
            buffer.set_text("");
            self.handle_user_prompt(text.trim());
        }
    }

    fn append_user_message(&self, text: &str) {
        let label = Label::builder()
            .label(text)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .selectable(true)
            .halign(gtk4::Align::End)
            .margin_start(40)
            .margin_end(4)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        label.add_css_class("card");
        self.imp().chat_box.append(&label);
        self.scroll_to_bottom();
    }

    pub(crate) fn append_ai_message(&self, markup: &str) {
        let label = Label::builder()
            .use_markup(true)
            .label(markup)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .selectable(true)
            .halign(gtk4::Align::Start)
            .margin_start(4)
            .margin_end(30)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        label.add_css_class("card");
        self.imp().chat_box.append(&label);
        self.scroll_to_bottom();
    }

    fn scroll_to_bottom(&self) {
        let adj = self.imp().chat_scroller.vadjustment();
        glib::idle_add_local_once(move || {
            adj.set_value(adj.upper() - adj.page_size());
        });
    }

    /// Axes, graphs and variation tables of a reply. Point coordinates are turned from axis
    /// units into canvas pixels so the figure lands on the drawn plane. Returns whether
    /// anything was drawn, and the formulas that could not be read.
    fn draw_graphs(
        &self,
        geom: &mut GeometryJson,
        anchor: Vector2,
        drawn: &mut Vec<StrokeKey>,
    ) -> (bool, Vec<String>) {
        let mut warnings = Vec::new();
        let Some(appwindow) = self.appwindow() else {
            return (false, warnings);
        };
        let Some(canvas) = appwindow.active_tab_canvas() else {
            return (false, warnings);
        };
        let mut parse = |g: &JsonGraph| match g.function() {
            Ok(f) => Some(f),
            Err(e) => {
                warnings.push(format!("{}: {e}", g.f));
                None
            }
        };
        let graphs: Vec<(Function, bool)> = geom
            .graphs
            .iter()
            .filter_map(|g| parse(g).map(|f| (f, g.table)))
            .collect();
        let only_tables: Vec<Function> = geom.tables.iter().filter_map(parse).collect();
        let frame = graph_frame(geom, anchor);
        let mut drew = false;
        // Tables go right of the plane (or at the anchor without one), one under the other
        let mut table_at = anchor;
        if let Some(frame) = frame {
            let fns: Vec<Function> = graphs.iter().map(|(f, _)| f.clone()).collect();
            let (flags, keys) = canvas.engine_mut().insert_graph_frame(frame, &fns);
            appwindow.handle_widget_flags(flags, &canvas);
            drawn.extend(keys);
            for p in &mut geom.points {
                let c = frame.to_canvas(p.x, p.y);
                (p.x, p.y) = (c.x, c.y);
            }
            table_at = frame.to_canvas(frame.x_range.1, frame.y_range.1) + Vector2::new(60.0, 0.0);
            drew = true;
        }
        let tables = graphs
            .iter()
            .filter(|(_, t)| *t)
            .map(|(f, _)| f)
            .chain(only_tables.iter());
        for f in tables {
            match canvas.engine_mut().insert_variation_table(f, table_at) {
                Ok((flags, keys)) => {
                    appwindow.handle_widget_flags(flags, &canvas);
                    drawn.extend(keys);
                    table_at.y += 240.0;
                    drew = true;
                }
                Err(e) => warnings.push(format!("{}: {e}", f.text)),
            }
        }
        (drew, warnings)
    }

    /// Replay what the AI just drew (already recorded for undo) stroke by stroke, unless
    /// "Vẽ từng nét" is off.
    fn play_drawing(&self, keys: Vec<StrokeKey>, base: Option<MathFigure>) {
        let Some(appwindow) = self.appwindow() else {
            return;
        };
        let Some(canvas) = appwindow.active_tab_canvas() else {
            return;
        };
        if keys.is_empty() || AiConfig::load().instant_draw {
            return;
        }
        self.finish_drawing();
        let (anim, flags) = canvas.engine_mut().draw_animation(&keys, base.as_ref());
        appwindow.handle_widget_flags(flags, &canvas);
        let slot = self.imp().drawing.clone();
        slot.replace(Some((canvas.clone(), anim)));
        glib::spawn_future_local(async move {
            loop {
                glib::timeout_future(std::time::Duration::from_millis(40)).await;
                let mut slot = slot.borrow_mut();
                // Finished early (the user started doing something), or a newer drawing took over
                let Some((c, anim)) = slot.as_mut() else {
                    break;
                };
                if *c != canvas {
                    break;
                }
                let (more, flags) = canvas.engine_mut().draw_animation_step(anim);
                if !more {
                    *slot = None;
                }
                drop(slot);
                appwindow.handle_widget_flags(flags, &canvas);
                if !more {
                    break;
                }
            }
        });
    }

    /// Show the rest of a drawing being played at once, so nothing the user does (drawing,
    /// moving a point, copying, saving) sees a half drawn figure.
    pub(crate) fn finish_drawing(&self) {
        let Some((canvas, mut anim)) = self.imp().drawing.take() else {
            return;
        };
        let flags = canvas.engine_mut().draw_animation_finish(&mut anim);
        if let Some(appwindow) = self.appwindow() {
            appwindow.handle_widget_flags(flags, &canvas);
        }
    }

    /// Where to put the origin O of a coordinate plane so the whole plane lands in free room on
    /// screen, near `near`.
    fn free_spot_for_plane(&self, f: &GraphFrame, near: Vector2) -> Vector2 {
        let Some(canvas) = self.appwindow().and_then(|w| w.active_tab_canvas()) else {
            return near;
        };
        let (x0, x1) = f.x_range;
        let (y0, y1) = f.y_range;
        let size = Vector2::new(x1 - x0, y1 - y0) * f.unit;
        // From O to the middle of the plane (the page's y axis points down)
        let middle = Vector2::new((x0 + x1) * 0.5, -(y0 + y1) * 0.5) * f.unit;
        canvas.engine_ref().free_spot_in_view(size, near + middle) - middle
    }

    /// Move, scale or turn whole figures on the page, each found by one of its point names.
    /// Returns how many changed, and what could not be done.
    fn transform_figures(&self, transforms: &[&JsonTransform]) -> (usize, Vec<String>) {
        let mut warnings = Vec::new();
        let mut done = 0;
        let Some(appwindow) = self.appwindow() else {
            return (done, warnings);
        };
        let Some(canvas) = appwindow.active_tab_canvas() else {
            return (done, warnings);
        };
        for t in transforms {
            let name = t.figure.trim();
            if name.is_empty() {
                warnings.push("chưa chọn hình để dời/xoay".to_string());
                continue;
            }
            let found = {
                let engine = canvas.engine_ref();
                engine
                    .figure_with_points(&[name.to_string()])
                    .and_then(|key| Some((key, engine.stroke_as_math_figure(key)?)))
            };
            let Some((key, mut fig)) = found else {
                warnings.push(format!("không thấy hình có điểm {name}"));
                continue;
            };
            self.finish_drawing();
            transform_figure(&mut fig, t);
            let flags = canvas.engine_mut().update_shape_with_figure(key, fig);
            appwindow.handle_widget_flags(flags, &canvas);
            done += 1;
        }
        (done, warnings)
    }

    fn handle_user_prompt(&self, prompt: &str) {
        self.append_user_message(prompt);

        let Some(canvas) = self.appwindow().and_then(|w| w.active_tab_canvas()) else {
            self.append_ai_message("Không tìm thấy trang vẽ đang mở.");
            return;
        };
        let cfg = AiConfig::load();
        if !cfg.is_complete() {
            self.append_ai_message(
                "Chưa cấu hình API. Mở mục <b>Cấu hình API</b>, nhập Base URL, Model, API key rồi bấm <b>Lưu</b>.",
            );
            return;
        }
        if self.imp().busy.get() {
            self.append_ai_message("Đang chờ AI trả lời lệnh trước, vui lòng đợi.");
            return;
        }

        // Check if the user has clicked/selected a shape on the canvas to edit in-place
        // The spot the user tapped is used by this request only
        let (selected_target, anchor, spot, view_size, existing, (lines, circles), cm) = {
            let engine = canvas.engine_ref();
            let sel = engine.selected_shape_key().and_then(|key| {
                let (origin, ctx) = engine.selected_shape_ai_context(key)?;
                let fig = engine.stroke_as_math_figure(key)?;
                Some((key, origin, ctx, fig))
            });
            let spot = self.chosen_spot(&engine);
            self.imp().picked_spot.set(None);
            // Every coordinate the AI sees and gives is measured from here
            let anchor = sel
                .as_ref()
                .map(|(_, origin, _, _)| *origin)
                .or(spot)
                .unwrap_or_else(|| engine.camera.viewport_center());
            let view = engine.camera.viewport();
            (
                sel,
                anchor,
                spot,
                view.maxs - view.mins,
                engine.named_figure_points(),
                engine.named_figure_lines_and_circles(),
                // The same scale as the circle radius dialog
                engine.document.config.format.dpi() / 2.54,
            )
        };
        let existing_desc = if existing.is_empty() {
            "none".to_string()
        } else {
            existing
                .iter()
                .map(|(n, p)| format!("{n}({:.0}, {:.0})", p.x - anchor.x, p.y - anchor.y))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let existing_desc = if lines.is_empty() && circles.is_empty() {
            existing_desc
        } else {
            format!(
                "{existing_desc}. Existing lines: {}. Existing circles: {}",
                if lines.is_empty() {
                    "none".to_string()
                } else {
                    lines.join(", ")
                },
                if circles.is_empty() {
                    "none".to_string()
                } else {
                    circles.join(", ")
                },
            )
        };
        let anchor_is = if selected_target.is_some() {
            "the middle of the selected shape"
        } else if spot.is_some() {
            "the spot the user chose for the drawing"
        } else {
            "the middle of the screen"
        };
        let frame = format!(
            "Anchor (0, 0): {anchor_is}. Visible area: {:.0} x {:.0} px. Scale: 1 cm = {cm:.1} px.",
            view_size.x, view_size.y
        );
        let user = if let Some((_, _, ref shape_ctx, _)) = selected_target {
            format!(
                "{frame}\nSelected shape (modify this shape in-place): {shape_ctx}.\nExisting canvas points: {existing_desc}.\n\nRequest: {prompt}"
            )
        } else {
            format!("{frame}\nExisting points: {existing_desc}.\n\nRequest: {prompt}")
        };

        self.append_ai_message(&format!(
            "<b>{}</b> đang xử lý...",
            glib::markup_escape_text(&cfg.model)
        ));
        let this = self.clone();
        let history = self.imp().history.borrow().clone();
        let _ = self.imp().busy.replace(true);
        self.imp().send_button.set_sensitive(false);
        glib::spawn_future_local(async move {
            /// Sending is possible again however this request ends
            struct Busy(RnAiMenu);
            impl Drop for Busy {
                fn drop(&mut self) {
                    self.0.imp().busy.set(false);
                    self.0.imp().send_button.set_sensitive(true);
                }
            }
            let _busy = Busy(this.clone());
            let asked = user.clone();
            let reply = blocking::unblock(move || chat_completion(&cfg, &history, &user)).await;
            if let Ok(r) = &reply {
                let mut h = this.imp().history.borrow_mut();
                h.push(serde_json::json!({"role": "user", "content": asked}));
                h.push(serde_json::json!({"role": "assistant", "content": r}));
                // The last 3 exchanges are enough context and keep requests small
                let excess = h.len().saturating_sub(6);
                h.drain(..excess);
            }
            let mut geom = match reply.and_then(|r| parse_geometry(&r)) {
                Ok(geom) => geom,
                Err(e) => {
                    this.append_ai_message(&glib::markup_escape_text(&e));
                    return;
                }
            };

            let explanation = geom.explanation.clone().unwrap_or_default();
            // Polygons and circles from their measurements, before anything uses their points
            let shape_warnings = expand_shapes(&mut geom, cm);
            if !shape_warnings.is_empty() {
                this.append_ai_message(&format!(
                    "<i>Không dựng được: {}</i>",
                    glib::markup_escape_text(&shape_warnings.join("; "))
                ));
            }
            // Pixels from the anchor become page coordinates (axis units are turned when the
            // plane is drawn)
            if !geom.on_axes() {
                geom.offset_by(anchor);
            }
            // "Delete everything": the page is cleared first, a selection no longer matters
            let mut removed = 0;
            let selected_target = if geom.remove_all {
                if let Some(appwindow) = this.appwindow()
                    && let Some(canvas) = appwindow.active_tab_canvas()
                {
                    this.finish_drawing();
                    let (n, flags) = canvas.engine_mut().remove_all_shapes();
                    appwindow.handle_widget_flags(flags, &canvas);
                    removed += n;
                }
                None
            } else {
                selected_target
            };
            // Nothing selected, but the reply builds on named points that are all in one figure
            // ("now draw the altitude from A"): add to that figure instead of a copy next to it
            let selected_target = selected_target.or_else(|| {
                let names = referenced_names(&geom);
                if names.is_empty() || geom.axes.is_some() || !geom.graphs.is_empty() {
                    return None;
                }
                let canvas = this.appwindow()?.active_tab_canvas()?;
                let engine = canvas.engine_ref();
                let key = engine.figure_with_points(&names)?;
                Some((
                    key,
                    anchor,
                    String::new(),
                    engine.stroke_as_math_figure(key)?,
                ))
            });
            // Everything the reply adds, replayed stroke by stroke at the end
            let mut drawn = Vec::new();
            let graph_at = match (&selected_target, spot, graph_frame(&geom, Vector2::ZERO)) {
                (None, None, Some(f)) => this.free_spot_for_plane(&f, anchor),
                _ => anchor,
            };
            let (drew_graph, graph_warnings) = this.draw_graphs(&mut geom, graph_at, &mut drawn);

            // Case 1: Editing a clicked/selected shape in-place!
            if let Some((sel_key, _, _, mut target_fig)) = selected_target {
                let before = target_fig.clone();
                let mut warnings = apply_geometry_to_figure(&mut target_fig, &geom, &existing);
                // Transforms of the selected figure; other figures are found by their points
                let (own, others): (Vec<&JsonTransform>, Vec<&JsonTransform>) =
                    geom.transforms.iter().partition(|t| {
                        t.figure.trim().is_empty()
                            || target_fig.find_point_by_label(t.figure.trim()).is_some()
                    });
                for t in own {
                    transform_figure(&mut target_fig, t);
                }
                warnings.extend(this.transform_figures(&others).1);
                if let Some(appwindow) = this.appwindow()
                    && let Some(canvas) = appwindow.active_tab_canvas()
                {
                    this.finish_drawing();
                    if target_fig.points.is_empty() {
                        // Everything of it was deleted
                        let flags = canvas.engine_mut().remove_stroke(sel_key);
                        appwindow.handle_widget_flags(flags, &canvas);
                        this.update_center_status();
                        this.play_drawing(drawn, None);
                    } else {
                        let flags = canvas
                            .engine_mut()
                            .update_shape_with_figure(sel_key, target_fig);
                        appwindow.handle_widget_flags(flags, &canvas);
                        this.update_center_status();
                        drawn.push(sel_key);
                        this.play_drawing(drawn, Some(before));
                    }
                }
                let mut msg = if explanation.is_empty() {
                    "Đã cập nhật hình đang chọn.".to_string()
                } else {
                    glib::markup_escape_text(&explanation).to_string()
                };
                if !warnings.is_empty() {
                    msg.push_str(&format!(
                        "\n<i>Bỏ qua: {}</i>",
                        glib::markup_escape_text(&warnings.join("; "))
                    ));
                }
                this.append_ai_message(&msg);
                return;
            }

            // Case 2: No shape selected -> restyle existing lines or insert a new figure
            let defined: std::collections::HashSet<String> = geom
                .points
                .iter()
                .map(|p| p.name.clone())
                .chain(geom.constructions.iter().flat_map(|c| {
                    c.name
                        .iter()
                        .flat_map(|n| n.split(','))
                        .map(str::to_string)
                        .chain(c.names.clone())
                }))
                .map(|n| n.trim().to_uppercase())
                .collect();
            let mut restyled = 0;
            // Deleting with nothing selected: on every figure on the page
            if !geom.remove_all
                && wants_removal(&geom)
                && let Some(appwindow) = this.appwindow()
                && let Some(canvas) = appwindow.active_tab_canvas()
            {
                this.finish_drawing();
                let (n, flags) = canvas
                    .engine_mut()
                    .edit_all_figures(|fig| remove_elements(fig, &geom));
                appwindow.handle_widget_flags(flags, &canvas);
                removed += n;
            }
            if let Some(appwindow) = this.appwindow()
                && let Some(canvas) = appwindow.active_tab_canvas()
            {
                geom.lines.retain(|l| {
                    if [&l.p1, &l.p2]
                        .iter()
                        .any(|n| defined.contains(&n.trim().to_uppercase()))
                    {
                        return true;
                    }
                    let (exists, flags) = canvas.engine_mut().restyle_figure_lines(
                        &l.p1,
                        &l.p2,
                        line_style(l.style.as_deref()),
                    );
                    appwindow.handle_widget_flags(flags, &canvas);
                    restyled += usize::from(exists && l.style.is_some());
                    !exists
                });
            }
            let transforms: Vec<&JsonTransform> = geom.transforms.iter().collect();
            let (transformed, transform_warnings) = this.transform_figures(&transforms);
            let (mut fig, mut warnings) = build_figure(&geom, &existing);
            warnings.extend(transform_warnings);
            if fig.points.is_empty() && transformed > 0 {
                let mut msg = glib::markup_escape_text(&explanation).to_string();
                if !warnings.is_empty() {
                    msg.push_str(&format!(
                        "\n<i>Bỏ qua: {}</i>",
                        glib::markup_escape_text(&warnings.join("; "))
                    ));
                }
                this.append_ai_message(&msg);
                return;
            }
            // A figure of its own goes where the user tapped, or else into free room on screen,
            // whatever coordinates the AI chose
            if !fig.points.is_empty()
                && geom.stands_alone(&existing)
                && let Some(canvas) = this.appwindow().and_then(|w| w.active_tab_canvas())
            {
                let to = spot.unwrap_or_else(|| {
                    let b = fig.bounds();
                    canvas
                        .engine_ref()
                        .free_spot_in_view(b.maxs - b.mins, anchor)
                });
                move_figure_to(&mut fig, to);
            }
            if fig.points.is_empty() && !drew_graph && wants_removal(&geom) {
                let msg = if removed == 0 {
                    "Không tìm thấy phần cần xoá trên bảng (kiểm tra lại tên điểm)."
                } else if explanation.is_empty() {
                    "Đã xoá. Bấm Hoàn tác (Ctrl+Z) nếu muốn lấy lại."
                } else {
                    &explanation
                };
                this.append_ai_message(&glib::markup_escape_text(msg));
                return;
            }
            if fig.points.is_empty() && restyled > 0 {
                this.append_ai_message(&glib::markup_escape_text(&explanation));
                return;
            }
            if fig.points.is_empty() && drew_graph {
                this.play_drawing(drawn, None);
                let mut msg = glib::markup_escape_text(&explanation).to_string();
                if !graph_warnings.is_empty() {
                    msg.push_str(&format!(
                        "
<i>Bỏ qua: {}</i>",
                        glib::markup_escape_text(&graph_warnings.join("; "))
                    ));
                }
                this.append_ai_message(&msg);
                return;
            }
            if fig.points.is_empty() {
                this.append_ai_message(&glib::markup_escape_text(if explanation.is_empty() {
                    "AI không trả về hình nào để vẽ."
                } else {
                    &explanation
                }));
                return;
            }
            if let Some(appwindow) = this.appwindow()
                && let Some(canvas) = appwindow.active_tab_canvas()
            {
                let (flags, key) = canvas.engine_mut().insert_shape_key(Shape::MathFigure(fig));
                appwindow.handle_widget_flags(flags, &canvas);
                drawn.push(key);
                this.play_drawing(drawn, None);
            }
            let mut msg = glib::markup_escape_text(&explanation).to_string();
            if !warnings.is_empty() {
                msg.push_str(&format!(
                    "\n<i>Bỏ qua: {}</i>",
                    glib::markup_escape_text(&warnings.join("; "))
                ));
            }
            this.append_ai_message(&msg);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follow_up_names_the_points_it_builds_on() {
        let geom = parse_geometry(
            r#"{"constructions": [{"op": "altitude", "of": ["A", "B", "C"], "name": "H"}],
                "lines": [{"p1": "a", "p2": "H"}], "points": [{"name": "D", "x": 1, "y": 2}],
                "circles": [{"center": "D", "through": "B"}]}"#,
        )
        .unwrap();
        assert_eq!(referenced_names(&geom), ["A", "B", "C", "a"]);
        let fresh = parse_geometry(
            r#"{"points": [{"name": "A", "x": 0, "y": 0}, {"name": "B", "x": 9, "y": 0}],
                "lines": [{"p1": "A", "p2": "B"}]}"#,
        )
        .unwrap();
        assert!(referenced_names(&fresh).is_empty());
    }

    #[test]
    fn builds_a_pyramid_with_sa_perpendicular_and_a_midpoint() {
        let geom = parse_geometry(
            r#"{"explanation": "Hình chóp S.ABCD, SA ⊥ (ABCD)",
                "solids": [{"kind": "square_pyramid", "names": ["S", "A", "B", "C", "D"],
                            "apex": "A", "diagonals": true, "x": 400, "y": 300}],
                "constructions": [{"op": "midpoint", "of": ["S", "C"], "name": "M"}],
                "lines": [{"p1": "A", "p2": "M", "style": "dashed"}]}"#,
        )
        .unwrap();
        assert!(referenced_names(&geom).is_empty());
        let (fig, warnings) = build_figure(&geom, &[]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(fig.spatial);
        let p = |n: &str| fig.points[&fig.find_point_by_label(n).unwrap()].pos;
        assert!((p("S").x - p("A").x).abs() < 1e-6);
        assert!((p("M") - (p("S") + p("C")) * 0.5).length() < 1e-6);
        // SA, SB, SC, SD, the base, its diagonals and AM
        assert_eq!(fig.lines.len(), 4 + 4 + 2 + 1);

        let bad = parse_geometry(r#"{"solids": [{"kind": "dodecahedron"}]}"#).unwrap();
        assert_eq!(build_figure(&bad, &[]).1.len(), 1);
    }

    #[test]
    fn deletes_what_the_reply_lists() {
        let mut fig = MathFigure::new();
        let a = fig.add_point(Vector2::new(0.0, 0.0), Some("A".into()));
        let b = fig.add_point(Vector2::new(100.0, 0.0), Some("B".into()));
        let c = fig.add_point(Vector2::new(0.0, 100.0), Some("C".into()));
        let o = fig.add_point(Vector2::new(50.0, 50.0), Some("O".into()));
        fig.add_segment(a, b);
        fig.add_segment(b, c);
        fig.add_segment(c, a);
        fig.add_circle_through(o, a);

        let geom = parse_geometry(
            r#"{"remove_circles": ["o"], "remove_lines": [{"p1": "B", "p2": "A"}]}"#,
        )
        .unwrap();
        assert!(wants_removal(&geom));
        assert!(remove_elements(&mut fig, &geom));
        assert!(fig.circles.is_empty());
        assert_eq!(fig.lines.len(), 2);
        // Named points stay unless asked for
        assert_eq!(fig.points.len(), 4);

        // Removing C takes its lines along; asking again changes nothing
        let geom = parse_geometry(r#"{"remove_points": ["C"]}"#).unwrap();
        assert!(remove_elements(&mut fig, &geom));
        assert!(fig.lines.is_empty() && fig.find_point_by_label("C").is_none());
        assert!(!remove_elements(&mut fig, &geom));

        let all = parse_geometry(r#"{"explanation": "Đã xoá", "remove_all": true}"#).unwrap();
        assert!(all.remove_all && wants_removal(&all));
    }

    #[test]
    fn builds_constructions_from_reply() {
        let reply = r#"```json
        {"explanation": "Tam giác vuông tại A, đường cao AH",
         "points": [{"name": "A", "x": 0, "y": 0}, {"name": "C", "x": 0, "y": 120}],
         "lines": [{"p1": "A", "p2": "B"}, {"p1": "B", "p2": "C"}, {"p1": "C", "p2": "A"},
                   {"p1": "A", "p2": "H"}],
         "circles": [{"center": "O", "through": "A"}],
         "constructions": [{"op": "altitude", "of": ["A", "B", "C"], "name": "H"},
                           {"op": "midpoint", "of": ["B", "C"], "name": "M"},
                           {"op": "circumcircle", "of": ["A", "B", "C"], "name": "O"},
                           {"op": "spiral", "of": ["A"]}]}
        ```"#;
        let geom = parse_geometry(reply).unwrap();
        // B is not in the reply: it comes from the canvas
        let existing = vec![("B".to_string(), Vector2::new(160.0, 0.0))];
        let (fig, warnings) = build_figure(&geom, &existing);

        let by_name = |n: &str| {
            fig.points
                .values()
                .find(|p| p.label.as_deref() == Some(n))
                .map(|p| p.pos)
                .unwrap()
        };
        assert_eq!(by_name("M"), Vector2::new(80.0, 60.0));
        // Foot of the altitude from A onto BC (3-4-5 triangle scaled by 40): (57.6, 76.8)
        let h = by_name("H");
        assert!((h.x - 57.6).abs() < 1e-6 && (h.y - 76.8).abs() < 1e-6);
        // Lines/circles may name construction points; repeats of what a construction drew are skipped
        assert_eq!(fig.lines.len(), 4); // 3 sides + altitude (the explicit AH is the same segment)
        assert_eq!(fig.circles.len(), 1); // circumcircle, the explicit circle (O) through A repeats it
        assert_eq!(by_name("O"), Vector2::new(80.0, 60.0));
        assert_eq!(
            warnings,
            vec!["Không dựng được bước 'spiral' (A)".to_string()]
        );
        assert!(parse_geometry("no json here").is_err());
    }

    #[test]
    fn tangents_find_the_circle_and_name_their_points() {
        // Shape of a real reply: circle in "circles", tangents in "constructions", sides in "lines"
        let reply = r#"{"explanation": "OA = 2R",
         "points": [{"name": "A", "x": 500, "y": 200}, {"name": "O", "x": 500, "y": 431.458}],
         "circles": [{"center": "O", "radius": 115.729}],
         "constructions": [{"op": "tangents", "of": ["A", "O"], "names": ["B", "C1"]}],
         "lines": [{"p1": "A", "p2": "B"}, {"p1": "A", "p2": "C1"}]}"#;
        let (fig, warnings) = build_figure(&parse_geometry(reply).unwrap(), &[]);
        assert!(warnings.is_empty(), "{warnings:?}");

        let pos = |n: &str| {
            fig.points
                .values()
                .find(|p| p.label.as_deref() == Some(n))
                .map(|p| p.pos)
                .unwrap_or_else(|| panic!("missing point {n}"))
        };
        let (a, o) = (pos("A"), pos("O"));
        for t in [pos("B"), pos("C1")] {
            assert!(((t - o).length() - 115.729).abs() < 1e-6); // on the circle
            assert!((t - o).dot(t - a).abs() < 1e-6); // radius is perpendicular to the tangent
        }
        assert_eq!(fig.lines.len(), 2); // AB, AC1 are the tangent segments, not drawn twice
    }

    #[test]
    fn line_and_circle_styles() {
        assert_eq!(line_style(Some("dashed")), Some(LineStyle::Dashed));
        assert_eq!(line_style(Some("nét đứt")), Some(LineStyle::Dashed));
        assert_eq!(line_style(Some("dotted")), Some(LineStyle::Dotted));
        assert_eq!(line_style(Some("solid")), Some(LineStyle::Solid));
        assert_eq!(line_style(Some("bold")), Some(LineStyle::Bold));
        assert_eq!(line_style(Some("nét đậm")), Some(LineStyle::Bold));
        assert_eq!(line_style(None), None);

        let reply = r#"{"points": [{"name": "A", "x": 0, "y": 0}, {"name": "B", "x": 100, "y": 0}],
         "lines": [{"p1": "A", "p2": "B", "style": "dash"}],
         "circles": [{"center": "A", "radius": 50, "style": "dashed"}]}"#;
        let (fig, _) = build_figure(&parse_geometry(reply).unwrap(), &[]);
        assert!(fig.lines.values().all(|l| l.style == LineStyle::Dashed));
        assert!(fig.circles.values().all(|c| c.style == LineStyle::Dashed));
    }

    #[test]
    fn edits_selected_figure_in_place() {
        let mut fig = MathFigure::new();
        fig.build_triangle(
            Vector2::new(0.0, 0.0),
            Vector2::new(160.0, 0.0),
            Vector2::new(0.0, 120.0),
            Some(["A", "B", "C"]),
        );

        let reply = r#"{"explanation": "Kẻ đường cao AH và đổi cạnh BC thành nét đứt",
         "constructions": [{"op": "altitude", "of": ["A", "B", "C"], "name": "H"}],
         "lines": [{"p1": "B", "p2": "C", "style": "dashed"}]}"#;
        let geom = parse_geometry(reply).unwrap();
        let warnings = apply_geometry_to_figure(&mut fig, &geom, &[]);
        assert!(warnings.is_empty());
        assert!(fig.find_point_by_label("H").is_some());
        let bc = fig
            .lines
            .values()
            .find(|l| {
                let b = fig.find_point_by_label("B").unwrap();
                let c = fig.find_point_by_label("C").unwrap();
                (l.p1 == b && l.p2 == c) || (l.p1 == c && l.p2 == b)
            })
            .unwrap();
        assert_eq!(bc.style, LineStyle::Dashed);
    }

    #[test]
    fn coordinate_replies_use_axis_units() {
        let reply = r#"{"explanation": "Đồ thị y = x^2 - 2x",
         "axes": {"x_min": -2, "x_max": 4, "unit": 50},
         "graphs": [{"f": "x^2-2*x", "table": true}],
         "points": [{"name": "A", "x": 1, "y": -1}]}"#;
        let geom = parse_geometry(reply).unwrap();
        let frame = graph_frame(&geom, Vector2::new(400.0, 300.0)).unwrap();
        assert_eq!(
            (frame.unit, frame.x_range, frame.y_range),
            (50.0, (-2.0, 4.0), (-5.0, 5.0))
        );
        // A(1; -1) is right of and below O on the canvas
        assert_eq!(frame.to_canvas(1.0, -1.0), Vector2::new(450.0, 350.0));
        assert!(geom.graphs[0].table);
        assert_eq!(Function::parse(&geom.graphs[0].f).unwrap().eval(3.0), 3.0);
        // A plain geometry reply draws no plane
        let plain = parse_geometry(r#"{"points": [{"name": "A", "x": 0, "y": 0}]}"#).unwrap();
        assert!(graph_frame(&plain, Vector2::new(0.0, 0.0)).is_none());
    }

    #[test]
    fn replies_are_measured_from_the_anchor() {
        let mut geom = parse_geometry(
            r#"{"points": [{"name": "A", "x": -100, "y": 50}],
                "solids": [{"kind": "cube"}]}"#,
        )
        .unwrap();
        assert!(!geom.on_axes());
        geom.offset_by(Vector2::new(1000.0, 500.0));
        assert_eq!((geom.points[0].x, geom.points[0].y), (900.0, 550.0));
        // A solid without x, y sits on the anchor
        assert_eq!((geom.solids[0].x, geom.solids[0].y), (1000.0, 500.0));
        // Axis units are left to the plane
        let axes =
            parse_geometry(r#"{"axes": {}, "points": [{"name": "A", "x": 1, "y": 2}]}"#).unwrap();
        assert!(axes.on_axes());
    }

    #[test]
    fn only_figures_of_their_own_are_placed_by_the_app() {
        let existing = vec![("A".to_string(), Vector2::new(10.0, 20.0))];
        let new = parse_geometry(
            r#"{"points": [{"name": "A", "x": 0, "y": 0}, {"name": "B", "x": 100, "y": 0}],
                "lines": [{"p1": "A", "p2": "B"}]}"#,
        )
        .unwrap();
        assert!(new.stands_alone(&existing));
        // Builds on A of the page
        let builds_on =
            parse_geometry(r#"{"constructions": [{"op": "midpoint", "of": ["A", "B"]}]}"#).unwrap();
        assert!(!builds_on.stands_alone(&existing));
        // Repeats A where it is
        let repeats = parse_geometry(
            r#"{"points": [{"name": "a", "x": 10, "y": 20}, {"name": "E", "x": 50, "y": 0}]}"#,
        )
        .unwrap();
        assert!(!repeats.stands_alone(&existing));
    }

    #[test]
    fn a_new_figure_moves_whole_to_its_spot() {
        let mut fig = MathFigure::new();
        let a = fig.add_point(Vector2::new(0.0, 0.0), Some("A".into()));
        let b = fig.add_point(Vector2::new(200.0, 0.0), Some("B".into()));
        let c = fig.add_point(Vector2::new(0.0, 100.0), Some("C".into()));
        fig.add_segment(a, b);
        fig.add_segment(b, c);
        fig.add_segment(c, a);
        move_figure_to(&mut fig, Vector2::new(1000.0, 1000.0));
        assert!((figure_middle(&fig) - Vector2::new(1000.0, 1000.0)).length() < 1.0);
        let ab = fig.points[&b].pos - fig.points[&a].pos;
        assert!((ab - Vector2::new(200.0, 0.0)).length() < 1e-9);
    }

    #[test]
    fn transforms_move_scale_and_turn_a_whole_figure() {
        let mut fig = MathFigure::new();
        let a = fig.add_point(Vector2::new(0.0, 0.0), Some("A".into()));
        let b = fig.add_point(Vector2::new(100.0, 0.0), Some("B".into()));
        let m = fig.add_point(Vector2::new(50.0, 0.0), Some("M".into()));
        fig.derive(m, rnote_compose::geometry::Derivation::Midpoint { a, b });
        fig.add_segment(a, b);
        let pos = |fig: &MathFigure, id| fig.points[&id].pos;

        let reply = parse_geometry(
            r#"{"transforms": [{"figure": "A", "scale": 2}, {"figure": "A", "rotate": 90},
                                {"figure": "B", "dx": 10, "dy": -20}]}"#,
        )
        .unwrap();
        transform_figure(&mut fig, &reply.transforms[0]);
        assert!(((pos(&fig, b) - pos(&fig, a)).length() - 200.0).abs() < 1e-9);
        let middle = figure_middle(&fig);
        transform_figure(&mut fig, &reply.transforms[1]);
        // Counterclockwise on screen: the right end goes up (smaller y)
        assert!(pos(&fig, b).y < pos(&fig, a).y);
        assert!((pos(&fig, b).x - pos(&fig, a).x).abs() < 1e-6);
        assert!((figure_middle(&fig) - middle).length() < 1e-6);
        let before = pos(&fig, a);
        transform_figure(&mut fig, &reply.transforms[2]);
        assert!((pos(&fig, a) - before - Vector2::new(10.0, -20.0)).length() < 1e-9);
        // The midpoint stays the midpoint
        assert!((pos(&fig, m) - (pos(&fig, a) + pos(&fig, b)) * 0.5).length() < 1e-9);
    }

    #[test]
    fn triangles_are_solved_from_what_the_problem_gives() {
        let deg = f64::to_radians;
        // Right at A with legs 3 and 4: the hypotenuse is 5
        let (s, g) =
            solve_triangle([None, Some(4.0), Some(3.0)], [Some(deg(90.0)), None, None]).unwrap();
        assert!((s[0] - 5.0).abs() < 1e-9);
        assert!((g[1] - (4.0f64 / 5.0).asin()).abs() < 1e-9);
        // Three sides
        let (_, g) = solve_triangle([Some(5.0), Some(5.0), Some(5.0)], [None; 3]).unwrap();
        assert!(g.iter().all(|a| (a - deg(60.0)).abs() < 1e-9));
        // A side and the two angles on it
        let (s, g) = solve_triangle(
            [Some(6.0), None, None],
            [None, Some(deg(45.0)), Some(deg(45.0))],
        )
        .unwrap();
        assert!((g[0] - deg(90.0)).abs() < 1e-9);
        assert!((s[1] - s[2]).abs() < 1e-9 && (s[1] - 6.0 / 2f64.sqrt()).abs() < 1e-9);
        // Impossible ones are refused
        assert!(solve_triangle([Some(1.0), Some(2.0), Some(5.0)], [None; 3]).is_err());
        assert!(solve_triangle([None; 3], [Some(deg(100.0)), Some(deg(90.0)), None]).is_err());
        // Nothing given still draws a triangle
        let (s, g) = solve_triangle([None; 3], [None; 3]).unwrap();
        assert!((g.iter().sum::<f64>() - std::f64::consts::PI).abs() < 1e-9);
        assert!((s[2] - 5.0).abs() < 1e-9);
    }

    #[test]
    fn shapes_have_the_lengths_and_angles_asked_for() {
        let cm = 40.0;
        let mut geom = parse_geometry(
            r#"{"shapes": [
                 {"kind": "right_triangle", "names": ["A", "B", "C"], "sides": {"AB": 3, "AC": 4}},
                 {"kind": "square", "names": ["M", "N", "P", "Q"], "sides": {"MN": 2}, "x": 400},
                 {"kind": "isosceles_trapezoid", "names": ["D", "E", "F", "G"],
                  "sides": {"DE": 6, "FG": 2}, "height": 3, "x": -400},
                 {"kind": "circle", "names": ["O"], "radius": 2.5, "y": 300},
                 {"kind": "dodecahedron"}],
               "points": [{"name": "A", "x": 999, "y": 999}],
               "lines": [{"p1": "B", "p2": "C", "style": "dashed"}]}"#,
        )
        .unwrap();
        let warnings = expand_shapes(&mut geom, cm);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let (fig, warnings) = build_figure(&geom, &[]);
        assert!(warnings.is_empty(), "{warnings:?}");
        let p = |n: &str| fig.points[&fig.find_point_by_label(n).unwrap()].pos;
        let len = |a: &str, b: &str| (p(a) - p(b)).length() / cm;
        assert!((len("A", "B") - 3.0).abs() < 1e-9);
        assert!((len("A", "C") - 4.0).abs() < 1e-9);
        assert!((len("B", "C") - 5.0).abs() < 1e-9);
        assert!((p("B") - p("A")).dot(p("C") - p("A")).abs() < 1e-6);
        // The shape decides where A is, BC is on the bottom, A on top
        assert!(p("A").y < p("B").y && (p("B").y - p("C").y).abs() < 1e-9);
        assert_eq!(fig.right_angles.len(), 1);
        // The side the reply listed keeps its style, no side is drawn twice
        let bc = fig.lines.values().filter(|l| {
            let ends = [l.p1, l.p2];
            ends.contains(&fig.find_point_by_label("B").unwrap())
                && ends.contains(&fig.find_point_by_label("C").unwrap())
        });
        let bc: Vec<_> = bc.collect();
        assert_eq!(bc.len(), 1);
        assert_eq!(bc[0].style, LineStyle::Dashed);
        // Square and trapezoid
        for (a, b) in [("M", "N"), ("N", "P"), ("P", "Q"), ("Q", "M")] {
            assert!((len(a, b) - 2.0).abs() < 1e-9);
        }
        assert!((len("M", "P") - 2.0 * 2f64.sqrt()).abs() < 1e-9);
        assert!((len("D", "E") - 6.0).abs() < 1e-9 && (len("F", "G") - 2.0).abs() < 1e-9);
        assert!((len("D", "G") - len("E", "F")).abs() < 1e-9);
        assert!(((p("D").y - p("G").y) / cm - 3.0).abs() < 1e-9);
        // Circle of radius 2.5 cm
        let circle = fig.circles.values().next().unwrap();
        assert!((circle.radius / cm - 2.5).abs() < 1e-9);
        // Shapes are side by side, not on top of each other
        assert!(p("M").x > p("C").x && p("E").x < p("B").x);
    }

    #[test]
    fn intersection_ratio_reflection_and_parallel() {
        let geom = parse_geometry(
            r#"{"points": [{"name": "A", "x": 0, "y": 0}, {"name": "B", "x": 300, "y": 0},
                           {"name": "C", "x": 0, "y": 300}, {"name": "D", "x": 300, "y": 300}],
                "constructions": [
                  {"op": "intersection", "of": ["A", "D", "B", "C"], "name": "I"},
                  {"op": "point_on", "of": ["A", "B"], "ratio": 0.3333333333333333, "name": "E"},
                  {"op": "reflect", "of": ["E", "I"], "name": "F"},
                  {"op": "reflect", "of": ["C", "A", "B"], "name": "G"},
                  {"op": "parallel", "of": ["C", "A", "B"], "name": "K"},
                  {"op": "intersection", "of": ["A", "B", "C", "D"], "name": "Z"}]}"#,
        )
        .unwrap();
        let (fig, warnings) = build_figure(&geom, &[]);
        // AB and CD are parallel
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let p = |n: &str| fig.points[&fig.find_point_by_label(n).unwrap()].pos;
        assert!((p("I") - Vector2::new(150.0, 150.0)).length() < 1e-9);
        assert!((p("E") - Vector2::new(100.0, 0.0)).length() < 1e-6);
        assert!((p("F") - Vector2::new(200.0, 300.0)).length() < 1e-6);
        assert!((p("G") - Vector2::new(0.0, -300.0)).length() < 1e-6);
        assert!((p("K") - Vector2::new(300.0, 300.0)).length() < 1e-6);
        // CK is drawn
        let (c, k) = (
            fig.find_point_by_label("C").unwrap(),
            fig.find_point_by_label("K").unwrap(),
        );
        assert!(
            fig.lines
                .values()
                .any(|l| (l.p1, l.p2) == (c, k) || (l.p1, l.p2) == (k, c))
        );
    }
}
