// Rendering logic for MathFigure using Piet
use super::entity::LineStyle;
use super::figure::MathFigure;
use p2d::math::Vector2;
use piet::{Color, RenderContext, StrokeStyle, Text, TextLayout, TextLayoutBuilder};

/// Render a MathFigure onto a Piet RenderContext.
pub fn draw_math_figure(
    figure: &MathFigure,
    cx: &mut impl RenderContext,
    stroke_color: Color,
    stroke_width: f64,
) {
    cx.save().unwrap();

    let stroke_brush = cx.solid_brush(stroke_color.clone());
    let solid_style = StrokeStyle::new();
    let dashed_style = StrokeStyle::new().dash_pattern(&[6.0, 4.0]);
    let dotted_style = StrokeStyle::new().dash_pattern(&[2.0, 3.0]);
    let dashdot_style = StrokeStyle::new().dash_pattern(&[9.0, 3.0, 2.0, 3.0]);

    // 1. Draw Lines
    for line in figure.lines.values() {
        if !line.visible {
            continue;
        }
        if let (Some(p1), Some(p2)) = (figure.points.get(&line.p1), figure.points.get(&line.p2)) {
            let kurbo_line = kurbo::Line::new(
                kurbo::Point::new(p1.pos.x, p1.pos.y),
                kurbo::Point::new(p2.pos.x, p2.pos.y),
            );

            let style = match line.style {
                LineStyle::Solid => &solid_style,
                LineStyle::Dashed => &dashed_style,
                LineStyle::Dotted => &dotted_style,
                LineStyle::DashDot => &dashdot_style,
            };

            cx.stroke_styled(kurbo_line, &stroke_brush, stroke_width, style);

            // Draw tick marks if any
            if line.tick_marks > 0 {
                let mid = (p1.pos + p2.pos) * 0.5;
                let dir = (p2.pos - p1.pos).normalize();
                let normal = Vector2::new(-dir.y, dir.x);
                let tick_len = 5.0;

                // "/", "//", "///": equal segments carry the same number of marks
                let n = line.tick_marks.min(3) as i32;
                for k in 0..n {
                    let center = mid + dir * ((k as f64 - (n - 1) as f64 / 2.0) * 5.0);
                    let t1 = center - normal * tick_len;
                    let t2 = center + normal * tick_len;
                    cx.stroke(
                        kurbo::Line::new(
                            kurbo::Point::new(t1.x, t1.y),
                            kurbo::Point::new(t2.x, t2.y),
                        ),
                        &stroke_brush,
                        stroke_width,
                    );
                }
            }
        }
    }

    // 2. Draw Circles
    for circ in figure.circles.values() {
        if !circ.visible {
            continue;
        }
        if let Some(c) = figure.points.get(&circ.center) {
            let circle = kurbo::Circle::new(kurbo::Point::new(c.pos.x, c.pos.y), circ.radius);
            let style = match circ.style {
                LineStyle::Solid => &solid_style,
                LineStyle::Dashed => &dashed_style,
                LineStyle::Dotted => &dotted_style,
                LineStyle::DashDot => &dashdot_style,
            };
            cx.stroke_styled(circle, &stroke_brush, stroke_width, style);
        }
    }

    // 2b. Draw Ellipses: the visible arc in the ellipse's style, the hidden arc dashed
    for e in figure.ellipses.iter().filter(|e| e.visible) {
        let Some(pts) = figure.ellipse_samples(e, 96) else {
            continue;
        };
        let mut k = 0;
        while k + 1 < pts.len() {
            let hidden = pts[k].1 && pts[k + 1].1;
            let mut path = kurbo::BezPath::new();
            path.move_to(kurbo::Point::new(pts[k].0.x, pts[k].0.y));
            while k + 1 < pts.len() && (pts[k].1 && pts[k + 1].1) == hidden {
                k += 1;
                path.line_to(kurbo::Point::new(pts[k].0.x, pts[k].0.y));
            }
            let style = if hidden { e.hidden_style } else { e.style };
            let style = match style {
                LineStyle::Solid => &solid_style,
                LineStyle::Dashed => &dashed_style,
                LineStyle::Dotted => &dotted_style,
                LineStyle::DashDot => &dashdot_style,
            };
            cx.stroke_styled(path, &stroke_brush, stroke_width, style);
        }
    }

    // 3. Draw Right Angle Marks
    for ra in &figure.right_angles {
        if let (Some(v), Some(a1), Some(a2)) = (
            figure.points.get(&ra.vertex),
            figure.points.get(&ra.arm1),
            figure.points.get(&ra.arm2),
        ) {
            let d1 = (a1.pos - v.pos).normalize();
            let d2 = (a2.pos - v.pos).normalize();
            let c1 = v.pos + d1 * ra.size;
            let c_mid = v.pos + (d1 + d2) * ra.size;
            let c2 = v.pos + d2 * ra.size;

            let mut path = kurbo::BezPath::new();
            path.move_to(kurbo::Point::new(c1.x, c1.y));
            path.line_to(kurbo::Point::new(c_mid.x, c_mid.y));
            path.line_to(kurbo::Point::new(c2.x, c2.y));

            cx.stroke(path, &stroke_brush, stroke_width * 0.8);
        }
    }

    // 4. Draw Points & Labels
    const POINT_DOT_RADIUS: f64 = 3.2;
    // The ring around a point stands out from the ink: dark around chalk-white ink, white around dark ink
    let (r, g, b, _) = stroke_color.as_rgba();
    let halo = if 0.299 * r + 0.587 * g + 0.114 * b > 0.6 {
        Color::rgba8(20, 20, 20, 200)
    } else {
        Color::rgba8(255, 255, 255, 245)
    };
    let white_brush = cx.solid_brush(halo);
    // Labels go outwards, away from the middle of the figure, so they do not sit on its sides
    let visible: Vec<Vector2> = figure
        .points
        .values()
        .filter(|p| p.visible)
        .map(|p| p.pos)
        .collect();
    let middle = visible.iter().copied().sum::<Vector2>() / visible.len().max(1) as f64;

    for pt in figure.points.values() {
        if !pt.visible {
            continue;
        }
        let p = kurbo::Point::new(pt.pos.x, pt.pos.y);

        // Unnamed points (crossings, split points) are small plain dots; the blue handles
        // only show in the shaper overlay while the figure is selected
        if pt.label.is_none() {
            cx.fill(kurbo::Circle::new(p, POINT_DOT_RADIUS * 0.8), &stroke_brush);
        } else {
            let halo = kurbo::Circle::new(p, POINT_DOT_RADIUS + 1.6);
            cx.fill(halo, &white_brush);
            let dot = kurbo::Circle::new(p, POINT_DOT_RADIUS);
            cx.fill(dot, &stroke_brush);

            if pt.label.as_deref() == Some("O") {
                let ring = kurbo::Circle::new(p, POINT_DOT_RADIUS * 2.1);
                cx.stroke(ring, &stroke_brush, stroke_width * 0.7);
            }
        }

        // Point label
        if let Some(ref text) = pt.label {
            if let Ok(layout) = cx
                .text()
                .new_text_layout(text.clone())
                .font(piet::FontFamily::SANS_SERIF, 13.0)
                .text_color(stroke_color.clone())
                .build()
            {
                let dir = (pt.pos - middle)
                    .try_normalize()
                    .unwrap_or_else(|| Vector2::new(0.7, -0.7));
                let size = layout.size();
                let c = pt.pos + dir * 13.0;
                let label_pos = kurbo::Point::new(c.x - size.width * 0.5, c.y - size.height * 0.5);
                cx.draw_text(&layout, label_pos);
            }
        }
    }

    cx.restore().unwrap();
}
