//! The hair of a new face: a piece of its own, which follows the outline of any head. Under a hat, only
//! what comes out of it is left.

use super::super::{OnHead, SIDES};
use super::{Fill, P, Rgb, Shape, Side, cut, fill, held, larger, mix, opened, stubble, trace};
use crate::look::Hair;

/// The red of what ties it.
const TIE: Rgb = [204.0, 76.0, 60.0];

/// The lower edge of a cap of hair, given the x of a share of its half width, and its height.
type Edge = dyn Fn(&dyn Fn(f64) -> f64, f64) -> Vec<P>;

/// The hair `hair` in `ink` on a head in `c` tilted by `lean` degrees, its eyes at the height `eyes`,
/// under a hat that covers it down to `hat`.
pub(super) fn hair(
    hair: Hair,
    head: &Shape,
    c: Rgb,
    ink: Rgb,
    eyes: f64,
    lean: f64,
    hat: Option<f64>,
) -> OnHead {
    let (mut back, mut front) = (Vec::new(), Vec::new());
    let deep = mix(ink, [24.0, 20.0, 30.0], 0.3);
    // The brow, the top of the head, and its half width under it.
    let (brow, t) = (eyes - 4.1, head.top_at(16.0));
    let wide = |y: f64| head.half_at(y);
    let a = wide(t + 3.4);
    // The head's own outline, `grow` larger, down to `y`; its edge from the right to the left, in
    // shares of the half width there and from `y`.
    let cap = |grow: f64, y: f64, edge: &Edge, rgb: Rgb| {
        opened(&larger(head, grow), y, Side::Over).map(|(mut points, half)| {
            points.extend(edge(&|u| 16.0 + u * half, y));
            fill(points, rgb)
        })
    };
    // A lock before each ear, down to `low`, `k` wide.
    let sides = |low: f64, k: f64, grow: f64| {
        SIDES.map(|s| {
            let (a, b) = (wide(brow) + grow, wide(low) + grow);
            let lock = trace![M(16.0 + s * a, brow - 0.8) L(16.0 + s * b, low)
                Q(16.0 + s * (b - k), low - 0.6, 16.0 + s * (a - k * 1.25), brow - 0.8)];
            fill(lock, ink)
        })
    };
    match hair {
        Hair::None => {}
        Hair::Shaved => front.extend(cap(
            0.12,
            brow - 0.2,
            &|x, y| {
                trace![M(x(1.0), y + 0.6) C(x(0.5), y - 1.7, x(-0.5), y - 1.7, x(-1.0), y + 0.6)]
            },
            stubble(c, 0.24),
        )),
        Hair::Short => {
            if hat.is_none() {
                let mass = trace![M(16.0 - a * 0.98, t + 4.0)
                    C(16.0 - a * 1.08, t + 0.4, 16.0 - a * 0.7, t - 1.4, 16.0 - a * 0.36, t - 1.2)
                    C(16.0, t - 3.2, 16.0 + a * 0.9, t - 2.6, 16.0 + a * 1.04, t + 0.8)
                    L(16.0 + a * 1.02, t + 4.0)];
                front.push(fill(mass, ink));
            }
            front.extend(cap(
                0.55,
                brow,
                &|x, y| {
                    trace![M(x(1.0), y - 0.3) Q(x(0.9), y - 1.6, x(0.72), y - 2.2)
                        Q(x(0.1), y - 1.4, x(-0.44), y - 3.6) Q(x(-0.7), y - 2.6, x(-0.84), y - 1.8)
                        Q(x(-0.94), y - 1.0, x(-1.0), y - 0.3)]
                },
                ink,
            ));
            front.extend(sides(eyes - 0.4, 1.2, 0.4));
            let parting = trace![M(16.0 - a * 0.5, brow - 3.4) L(16.0 - a * 0.38, t - 1.1)
                L(16.0 - a * 0.3, t - 1.2) L(16.0 - a * 0.4, brow - 3.2)];
            front.push(fill(parting, deep));
        }
        Hair::Fringe => {
            front.extend(cap(
                1.0,
                brow,
                &|x, y| {
                    trace![M(x(1.0), y - 0.4) Q(x(0.86), y + 1.3, x(0.5), y + 1.5)
                        Q(x(0.62), y + 0.5, x(0.56), y - 0.4) Q(x(0.36), y + 1.5, x(-0.12), y + 1.3)
                        Q(x(0.06), y + 0.4, x(0.02), y - 0.6) Q(x(-0.3), y + 0.9, x(-0.72), y + 0.5)
                        Q(x(-0.54), y - 0.3, x(-0.56), y - 1.0) Q(x(-0.8), y, x(-1.0), y - 0.4)]
                },
                ink,
            ));
            front.extend(sides(eyes - 0.4, 1.2, 0.6));
            let strand = trace![M(16.0 + a * 0.34, t - 0.6)
                Q(16.0 - a * 0.1, t + 1.6, 16.0 - a * 0.2, brow - 1.6)
                Q(16.0 - a * 0.3, t + 1.4, 16.0 + a * 0.2, t - 0.7)];
            front.push(fill(strand, deep));
        }
        Hair::TiedBack => {
            let (x, q, z) = (
                16.0 + wide(t + 3.0) * 0.62,
                held(lean * 0.12, -2.0, 2.0),
                t + 1.6,
            );
            let tail = trace![M(x - 1.4, z) C(x + 2.0, z - 5.4, x + 9.0 - q, z - 4.6, x + 10.0 - q, z + 2.6)
                C(x + 10.6 - q, z + 7.6, x + 9.4 - q, z + 11.6, x + 6.4 - q * 1.4, z + 14.6)
                C(x + 7.2 - q, z + 10.0, x + 6.0 - q, z + 5.0, x + 1.6, z + 4.0)];
            back.push(fill(tail, deep));
            front.extend(cap(
                0.75,
                brow,
                &|x, y| {
                    trace![M(x(1.0), y - 0.2) Q(x(0.7), y - 3.4, x(0.1), y - 3.6)
                        Q(x(-0.7), y - 3.2, x(-1.0), y - 0.2)]
                },
                ink,
            ));
            front.extend(sides(eyes - 1.4, 1.0, 0.5));
            if hat.is_none() {
                let tie = trace![M(x - 0.4, z - 2.5) L(x + 1.9, z - 3.0) L(x + 3.4, z - 0.2)
                    L(x + 1.4, z + 1.0)];
                front.push(fill(tie, TIE));
            }
            for u in [-0.45, 0.1] {
                let y = brow - 3.6;
                let strand = trace![M(16.0 + u * a, y)
                    Q(16.0 + (u * 0.6 + 0.24) * a, t + 1.0, 16.0 + (u * 0.4 + 0.4) * a, t - 0.3)
                    Q(16.0 + (u * 0.6 + 0.3) * a, t + 1.4, 16.0 + u * a + 0.5, y)];
                front.push(fill(strand, deep));
            }
        }
        Hair::Curls => {
            // One soft mass of thirteen curls, from ear to ear.
            const N: usize = 13;
            let (w, cy) = ((wide(eyes) + 3.6).min(16.6), eyes - 3.6);
            let end = |i: usize| {
                let (s, c) =
                    (std::f64::consts::PI * (1.13 - 1.26 * i as f64 / N as f64)).sin_cos();
                [16.0 + c * w, cy - s * (cy - t + 3.4)]
            };
            let mut mass = super::Path(vec![end(0)]);
            for i in 0..N {
                let (p, q) = (end(i), end(i + 1));
                let (x, y) = ((p[0] + q[0]) / 2.0 - 16.0, (p[1] + q[1]) / 2.0 - cy);
                let out = 1.0 + 2.3 / x.hypot(y);
                mass.Q([16.0 + x * out, cy + y * out, q[0], q[1]]);
            }
            back.push(fill(mass.0, ink));
            front.extend(cap(
                0.9,
                brow,
                &|x, y| {
                    trace![M(x(1.0), y + 2.0) Q(x(0.86), y - 0.4, x(0.6), y - 1.4)
                        Q(x(0.4), y - 0.6, x(0.2), y - 1.8) Q(x(0.0), y - 0.8, x(-0.2), y - 1.8)
                        Q(x(-0.4), y - 0.6, x(-0.6), y - 1.4) Q(x(-0.86), y - 0.4, x(-1.0), y + 2.0)]
                },
                ink,
            ));
        }
    }
    let out = |fills: Vec<Fill>| match hat {
        None => fills,
        Some(y) => {
            let under = fills.into_iter().map(|fill| Fill {
                points: cut(&fill.points, y + 1.0, Side::Under),
                ..fill
            });
            under.filter(|fill| fill.points.len() > 2).collect()
        }
    };
    OnHead {
        back: out(back),
        front: out(front),
    }
}
