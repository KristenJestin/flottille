//! Outlines as polygons: the smooth curve through an outline, a stroke with round joins as the
//! outline grown by half its width, and a glint fitted to what the lids leave of its eye.

use std::f64::consts::{PI, TAU};

use super::model::P;

/// The segments each quadratic piece of a smooth outline is flattened into.
const STEPS: usize = 4;

/// The closed curve through the midpoints of an outline, each point being the control of a
/// quadratic piece, flattened.
pub(crate) fn smooth(points: &[P]) -> Vec<P> {
    let n = points.len();
    let mid = |a: P, b: P| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let mut out = Vec::with_capacity(n * STEPS);
    let mut from = mid(points[n - 1], points[0]);
    for i in 0..n {
        let control = points[i];
        let to = mid(control, points[(i + 1) % n]);
        for step in 1..=STEPS {
            let t = step as f64 / STEPS as f64;
            let u = 1.0 - t;
            out.push([
                u * u * from[0] + 2.0 * u * t * control[0] + t * t * to[0],
                u * u * from[1] + 2.0 * u * t * control[1] + t * t * to[1],
            ]);
        }
        from = to;
    }
    out
}

/// Twice the signed area: positive when the polygon runs clockwise on screen (y down).
fn area2(points: &[P]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// The polygon clockwise on screen, with no two consecutive points the same.
fn clockwise(points: &[P]) -> Vec<P> {
    let mut out: Vec<P> = Vec::with_capacity(points.len());
    for &p in points {
        if out
            .last()
            .is_none_or(|q: &P| (p[0] - q[0]).hypot(p[1] - q[1]) > 1e-6)
        {
            out.push(p);
        }
    }
    while out.len() > 1 && {
        let (a, b) = (out[0], out[out.len() - 1]);
        (a[0] - b[0]).hypot(a[1] - b[1]) <= 1e-6
    } {
        out.pop();
    }
    if area2(&out) < 0.0 {
        out.reverse();
    }
    out
}

/// A filled outline stroked `width` wide with round joins: the outline grown by half the width,
/// each corner an arc. Meant for convex outlines (an eye); at a corner that turns the other way,
/// the two offset points are joined straight. An eye's sloped lid may leave a hair at its end, there
/// and back: its tip is round, whichever way the rounding of its numbers says it turns.
pub(crate) fn grow(points: &[P], width: f64) -> Vec<P> {
    let points = clockwise(points);
    let n = points.len();
    let r = width / 2.0;
    if n < 3 || r <= 0.0 {
        return points;
    }
    // Past this turn, a corner is the tip of a hair: there and back, whose tip is on the outside
    // whichever way the last bit of its numbers says it turns. An eye quite shut is flat, one hair
    // whole, and so are both its ends.
    const HAIR: f64 = 3.1;
    let normal = |a: P, b: P| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        [dy / l, -dx / l]
    };
    let mut out = Vec::with_capacity(n * 3);
    for i in 0..n {
        let (prev, c, next) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        let (n0, n1) = (normal(prev, c), normal(c, next));
        let a0 = n0[1].atan2(n0[0]);
        let mut turn = n1[1].atan2(n1[0]) - a0;
        if turn > PI {
            turn -= TAU;
        } else if turn <= -PI {
            turn += TAU;
        }
        if turn < -HAIR {
            turn += TAU;
        }
        if turn <= 0.0 {
            out.push([c[0] + r * n0[0], c[1] + r * n0[1]]);
            out.push([c[0] + r * n1[0], c[1] + r * n1[1]]);
            continue;
        }
        let steps = (turn / (PI / 8.0)).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let a = a0 + turn * step as f64 / steps as f64;
            out.push([c[0] + r * a.cos(), c[1] + r * a.sin()]);
        }
    }
    out
}

/// A circle as a polygon.
pub(crate) fn circle(centre: P, radius: f64) -> Vec<P> {
    const POINTS: usize = 24;
    (0..POINTS)
        .map(|i| {
            let a = TAU * i as f64 / POINTS as f64;
            [centre[0] + radius * a.cos(), centre[1] + radius * a.sin()]
        })
        .collect()
}

/// Whether `p` is inside the closed polygon (even-odd).
pub(crate) fn inside(p: P, polygon: &[P]) -> bool {
    let n = polygon.len();
    let mut within = false;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            within = !within;
        }
    }
    within
}

/// The signed distance from `p` to the closed outline (positive inside), and the nearest point
/// on it.
pub(crate) fn edge_distance(outline: &[P], p: P) -> (f64, P) {
    let n = outline.len();
    let (mut best, mut near) = (f64::INFINITY, p);
    for i in 0..n {
        let (a, b) = (outline[(i + n - 1) % n], outline[i]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx * dx + dy * dy;
        let t = if l > 0.0 {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = [a[0] + t * dx, a[1] + t * dy];
        let d = (p[0] - q[0]).hypot(p[1] - q[1]);
        if d < best {
            (best, near) = (d, q);
        }
    }
    (if inside(p, outline) { best } else { -best }, near)
}

/// A glint fitted to what the lids leave of an eye (`outline`): from `at`, its place on the round
/// eye, it is pushed away from the nearest edge until it clears it by `margin`; its radius is the
/// room left there, never more than `r0`; and the share of it shown falls to nothing as that room
/// falls under a part of `r0`. Every step is continuous in every input, so a glint never jumps
/// between frames. Returns the centre, the radius and the share shown.
pub(crate) fn fit_glint(outline: &[P], at: P, r0: f64, margin: f64) -> (P, f64, f64) {
    use super::model::{glint, smooth as smoothstep};
    let mut c = at;
    for _ in 0..glint::FIT_STEPS {
        let (d, near) = edge_distance(outline, c);
        let need = r0 + margin - d;
        if need <= 0.001 {
            break;
        }
        let (vx, vy) = (c[0] - near[0], c[1] - near[1]);
        let l = match vx.hypot(vy) {
            0.0 => 1.0,
            l => l,
        };
        let away = if d >= 0.0 { 1.0 } else { -1.0 } * need * glint::FIT_PUSH / l;
        c = [c[0] + vx * away, c[1] + vy * away];
    }
    let room = edge_distance(outline, c).0 - margin;
    let r = room.min(r0).max(0.0);
    let shown = if r0 > 0.0 {
        smoothstep((r / r0 - glint::FIT_FADE_FROM) / glint::FIT_FADE_BAND)
    } else {
        0.0
    };
    (c, r, shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: [P; 4] = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];

    #[test]
    fn a_grown_outline_keeps_half_the_stroke_from_it() {
        for points in [SQUARE.to_vec(), SQUARE.iter().rev().copied().collect()] {
            let grown = grow(&points, 2.0);
            for p in &grown {
                let off = [p[0] - p[0].clamp(0.0, 4.0), p[1] - p[1].clamp(0.0, 4.0)];
                assert!((off[0].hypot(off[1]) - 1.0).abs() < 1e-9, "{p:?}");
            }
            assert!(inside([-0.9, 2.0], &grown) && !inside([-1.1, 2.0], &grown));
        }
    }

    #[test]
    fn a_hair_at_the_end_of_an_outline_has_a_round_tip() {
        // There and back along a slope, a little apart one way, then the other.
        for apart in [1e-9, -1e-9] {
            let square = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
            let mut points = square.to_vec();
            points.extend([[0.0, 2.0 + apart], [-3.0, 1.5], [0.0, 2.0 - apart]]);
            let grown = grow(&points, 2.0);
            let left = grown.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
            assert!((left + 4.0).abs() < 0.03, "{left}");
        }
    }

    #[test]
    fn a_flat_outline_has_two_round_ends() {
        // There and back on a line, an end a hair over or under it, whichever way it is run.
        for apart in [0.0, 1e-9, -1e-9] {
            for back in [false, true] {
                let mut points = vec![[0.0, 1.0], [2.0, 1.0], [4.0, 1.0 + apart]];
                points.extend([[2.0, 1.0 - apart], [1.0, 1.0]]);
                if back {
                    points.reverse();
                }
                let grown = grow(&points, 2.0);
                let xs = || grown.iter().map(|p| p[0]);
                let (left, right) = (xs().fold(f64::MAX, f64::min), xs().fold(f64::MIN, f64::max));
                assert!((left + 1.0).abs() < 0.03, "{apart}, {back}: {left}");
                assert!((right - 5.0).abs() < 0.03, "{apart}, {back}: {right}");
            }
        }
    }

    #[test]
    fn a_smooth_outline_runs_inside_a_convex_one() {
        let curve = smooth(&SQUARE);
        assert_eq!(curve.len(), SQUARE.len() * STEPS);
        assert!(
            curve
                .iter()
                .all(|p| (0.0..=4.0).contains(&p[0]) && (0.0..=4.0).contains(&p[1]))
        );
    }
}
