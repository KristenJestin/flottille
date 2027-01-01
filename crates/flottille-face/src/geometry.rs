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

/// What of an oval about `centre`, of the half axes `radii`, is inside a closed outline, concave or
/// not: empty when nothing is. The outline is followed where it runs inside the oval, and the
/// oval's edge where it does not, by as much as the outline turns about the centre out there: what
/// winds round a point of the oval still does. Where the outline cuts the oval in two, the two are
/// one polygon, joined along its edge by a line there and back, which fills nothing.
pub(crate) fn oval_within(outline: &[P], centre: P, radii: [f64; 2]) -> Vec<P> {
    /// The longest piece of the oval's edge said by its two ends.
    const STEP: f64 = PI / 16.0;
    if radii[0] <= 0.0 || radii[1] <= 0.0 {
        return Vec::new();
    }
    // In the oval's own measure it is the circle of radius 1.
    let own = |p: P| [0, 1].map(|i| (p[i] - centre[i]) / radii[i]);
    let turn = |a: P, b: P| (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]);
    let arc = |out: &mut Vec<P>, from: f64, by: f64| {
        let steps = (by.abs() / STEP).ceil();
        out.extend((1..steps as usize).map(|i| {
            let (s, c) = (from + by * i as f64 / steps).sin_cos();
            [c, s]
        }));
    };
    let mut out: Vec<P> = Vec::with_capacity(outline.len());
    // Where the outline went out last, how far it turned since, and how far before it first came in.
    let (mut left, mut turned, mut before) = (None, 0.0, 0.0);
    for (i, &a) in outline.iter().enumerate() {
        let (a, b) = (own(a), own(outline[(i + 1) % outline.len()]));
        let d = [b[0] - a[0], b[1] - a[1]];
        let long = d[0] * d[0] + d[1] * d[1];
        if long == 0.0 {
            continue;
        }
        // The part of the edge inside, from `t0` to `t1`.
        let along = a[0] * d[0] + a[1] * d[1];
        let root = along * along - long * (a[0] * a[0] + a[1] * a[1] - 1.0);
        let root = root.max(0.0).sqrt();
        let (t0, t1) = (
            ((-along - root) / long).max(0.0),
            ((-along + root) / long).min(1.0),
        );
        if t0 >= t1 {
            turned += turn(a, b);
            continue;
        }
        let [enters, leaves] = [t0, t1].map(|t| [a[0] + t * d[0], a[1] + t * d[1]]);
        if t0 > 0.0 {
            turned += turn(a, enters);
            match left {
                Some(from) => arc(&mut out, from, turned),
                None => before = turned,
            }
            turned = 0.0;
            out.push(enters);
        }
        out.push(leaves);
        if t1 < 1.0 {
            left = Some(leaves[1].atan2(leaves[0]));
            turned = turn(leaves, b);
        }
    }
    match left {
        Some(from) => arc(&mut out, from, turned + before),
        // It never comes in: it goes round the whole oval, or beside it.
        None if out.is_empty() && turned.abs() > PI => {
            out.push([1.0, 0.0]);
            arc(&mut out, 0.0, turned);
        }
        None => {}
    }
    for p in &mut out {
        *p = [0, 1].map(|i| centre[i] + p[i] * radii[i]);
    }
    out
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
    fn an_oval_is_cut_by_an_outline_concave_or_not() {
        // A square, one with a notch from under it, and one with a notch that cuts the oval in two.
        let notched = |high: f64| {
            let foot = [[4.0, 4.0], [2.6, 4.0], [2.4, high], [1.6, high]];
            let mut points = vec![[0.0, 0.0], [4.0, 0.0]];
            points.extend(foot);
            points.extend([[1.4, 4.0], [0.0, 4.0]]);
            points
        };
        for outline in [SQUARE.to_vec(), notched(2.5), notched(0.1)] {
            for back in [false, true] {
                let mut outline = outline.clone();
                if back {
                    outline.reverse();
                }
                for (centre, radii) in [
                    ([2.0, 2.0], [1.0, 1.2]),
                    ([2.0, 2.0], [1.9, 1.5]),
                    ([0.2, 0.3], [1.0, 1.0]),
                    ([2.0, 3.9], [1.7, 0.8]),
                    ([2.0, 2.0], [9.0, 9.0]),
                    ([9.0, 2.0], [1.0, 1.0]),
                    ([-3.0, -3.0], [2.0, 2.0]),
                ] {
                    let cut = oval_within(&outline, centre, radii);
                    let what = format!("{outline:?}, {centre:?}, {radii:?}");
                    let mut filled = 0;
                    for x in 0..70 {
                        for y in 0..70 {
                            let p = [f64::from(x) * 0.0617 - 0.1, f64::from(y) * 0.0617 - 0.1];
                            let far = (0..2).map(|i| ((p[i] - centre[i]) / radii[i]).powi(2));
                            let far = far.sum::<f64>().sqrt();
                            // The edge is said by its chords.
                            if (0.99..=1.0).contains(&far) {
                                continue;
                            }
                            let due = far < 1.0 && inside(p, &outline);
                            assert_eq!(inside(p, &cut), due, "{what}: {p:?}");
                            filled += usize::from(due);
                        }
                    }
                    assert_eq!(cut.is_empty(), filled == 0, "{what}");
                }
            }
        }
        assert!(oval_within(&SQUARE, [2.0, 2.0], [0.0, 1.0]).is_empty());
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
