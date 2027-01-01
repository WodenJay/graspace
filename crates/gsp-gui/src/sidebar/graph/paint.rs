use super::{HEIGHT, layout::Row};
use crate::tokens::Colors;
use gpui_kit::*;

const STEP: f32 = 15.;
fn x(lane: usize) -> f32 {
    4. + STEP * lane as f32
}

pub fn width(lanes: usize) -> f32 {
    x(lanes.max(4)) + 22.
}

pub fn connector(color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let center = bounds.center();
            let mut path = PathBuilder::stroke(px(1.)).dash_array(&[px(4.), px(3.)]);
            path.move_to(point(bounds.left(), center.y));
            path.line_to(point(bounds.right(), center.y));
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(color).opacity(0.7));
            }
        },
    )
    .h_full()
    .min_w(px(8.))
    .flex_1()
}

pub fn graph(row: &Row, c: Colors, width: f32) -> impl IntoElement {
    let node = row.node;
    let through = row.through.clone();
    let above = row.above.clone();
    let below = row.below.clone();
    let label = row
        .label
        .as_ref()
        .map(|(_, n)| *n)
        .or_else(|| (!row.tags.is_empty()).then_some(None));
    let dirty = row.changes.is_some();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(HEIGHT / 2. + y));
            let center = x(node.lane);
            if let Some(label) = label {
                let mut path = PathBuilder::stroke(px(1.)).dash_array(&[px(4.), px(3.)]);
                path.move_to(at(0., 0.));
                path.line_to(at(center, 0.));
                if let Ok(path) = path.build() {
                    window.paint_path(
                        path,
                        rgb(label.map_or(c.muted, |n| c.lanes[n])).opacity(0.7),
                    );
                }
            }
            for (lines, sign, end) in [
                (&through, -1., HEIGHT / 2.),
                (&above, -1., 0.),
                (&below, 1., 0.),
            ] {
                for line in lines {
                    let mut path = PathBuilder::stroke(px(2.));
                    if line.dashed {
                        path = path.dash_array(&[px(3.), px(3.)]);
                    }
                    let left = x(line.lane);
                    path.move_to(at(left, sign * HEIGHT / 2.));
                    if end != 0. || left == center {
                        path.line_to(at(left, end));
                    } else {
                        path.line_to(at(left, sign * 7.));
                        path.curve_to(at(left + (center - left).signum() * 7., 0.), at(left, 0.));
                        path.line_to(at(center, 0.));
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(c.lanes[line.color]));
                    }
                }
            }
            let color = c.lanes[node.color];
            let mut disk = |r: f32, color| {
                window.paint_quad(quad(
                    Bounds::new(at(center - r, -r), size(px(r * 2.), px(r * 2.))),
                    px(r),
                    rgb(color),
                    px(0.),
                    transparent_black(),
                    BorderStyle::Solid,
                ))
            };
            let radius = if dirty { 5.5 } else { 4. };
            disk(radius + 1., color);
            disk(radius - 1., c.pane);
            if dirty {
                disk(2., color);
            }
        },
    )
    .w(px(width))
    .h_full()
    .flex_none()
}
