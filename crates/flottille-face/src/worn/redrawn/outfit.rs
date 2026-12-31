//! The outfit of a new face: a cloth round the foot of the head, a little wider than it, its neck under
//! the mouth. It follows any head, and goes down with a mouth that opens. x from the neck's middle, y
//! from the neck.

use super::super::SIDES;
use super::{Fill, P, Rgb, Shape, Side, Spots, fill, half_at, held, larger, lerp, mix, opened};
use super::{oval, trace, unlike};
use crate::look::Outfit;

const CREAM: Rgb = [246.0, 242.0, 232.0];
const NAVY: Rgb = [40.0, 54.0, 98.0];
const RED: Rgb = [206.0, 64.0, 54.0];
const BLACK: Rgb = [44.0, 46.0, 58.0];
const LINEN: Rgb = [176.0, 146.0, 112.0];
const COPPER: Rgb = [214.0, 150.0, 60.0];

/// The cloth: the head's outline a little larger, its neck and its foot, and the shapes cut in it.
struct Cloth {
    outline: Vec<P>,
    /// The neck's middle, its height, that of its ends, and that of the foot.
    x: f64,
    neck: f64,
    ends: f64,
    foot: f64,
    out: Vec<Fill>,
}

impl Cloth {
    fn half(&self, y: f64) -> f64 {
        half_at(&self.outline, y.min(self.foot - 0.15))
    }

    /// The cloth under a line from side to side, which starts at `y`: `edge` says it from the left to
    /// the right, given the x of a share of the half width.
    fn wrap(&mut self, rgb: Rgb, y: f64, edge: impl Fn(&dyn Fn(f64) -> f64) -> Vec<P>) {
        let Some((mut points, w)) = opened(&self.outline, y, Side::Under) else {
            return;
        };
        let x = self.x;
        // Its ends are the outline's, whatever the neck does.
        points.extend(edge(&|u| {
            let middle = if u.abs() == 1.0 { 16.0 } else { x };
            middle + u * w
        }));
        self.out.push(fill(points, rgb));
    }

    /// The same, under a round neck.
    fn round(&mut self, rgb: Rgb) {
        let (n, ends) = (self.neck, self.ends);
        self.wrap(rgb, ends, |x| {
            trace![M(x(-1.0), ends) Q(x(-0.55), n - 0.1, x(0.0), n) Q(x(0.55), n - 0.1, x(1.0), ends)]
        });
    }

    /// Seventeen points of a line that follows the neck, a share `f` of the way down to the foot.
    fn line(&self, f: f64) -> [P; 17] {
        let tall = self.foot - self.neck;
        std::array::from_fn(|i| {
            let u = i as f64 / 8.0 - 1.0;
            let middle = lerp(self.neck, self.foot - 0.2, f);
            let end = lerp(self.ends, self.ends + tall * 0.86, f);
            let y = lerp(middle, end, u.abs().powf(2.2));
            let x = 16.0 + u * self.half(y) + (1.0 - u * u) * (self.x - 16.0);
            [x, y]
        })
    }

    /// A band between two of them.
    fn band(&mut self, from: f64, to: f64, rgb: Rgb) {
        let mut points = self.line(from).to_vec();
        points.extend(self.line(to).into_iter().rev());
        self.out.push(fill(points, rgb));
    }

    /// Ribs between two of them, at some of their points.
    fn ribs(&mut self, from: f64, to: f64, at: &[usize], half: f64, rgb: Rgb) {
        let (p, q) = (self.line(from), self.line(to));
        for &i in at {
            let ([x, y], [z, low]) = (p[i], q[i]);
            let rib = vec![
                [x - half, y],
                [x + half, y],
                [z + half, low],
                [z - half, low],
            ];
            self.out.push(fill(rib, rgb));
        }
    }

    /// Where what lies on the cloth is, `x` from the middle of the body and `y` from the neck: it goes
    /// with the middle of a body that turns and stays put at its sides, never past them.
    fn lie(&self, x: f64, y: f64) -> P {
        let y = (self.neck + y).min(self.foot - 0.15);
        let w = self.half(y.max(self.ends)).max(1e-6);
        let along = 1.0 - (x.abs() / w).min(1.0).powi(2);
        [16.0 + held(x + (self.x - 16.0) * along, -w, w), y]
    }

    /// A shape that lies on it.
    fn put(&mut self, points: Vec<P>, rgb: Rgb) {
        let points = points.into_iter().map(|[x, y]| self.lie(x, y)).collect();
        self.out.push(fill(points, rgb));
    }
}

/// `rgb` in the shade.
fn dim(rgb: Rgb, k: f64) -> Rgb {
    mix(rgb, [40.0, 24.0, 30.0], k)
}

pub(super) fn outfit(outfit: Outfit, head: &Shape, c: Rgb, spots: &Spots) -> Vec<Fill> {
    if outfit == Outfit::None {
        return Vec::new();
    }
    let (mouth, little) = (spots.mouth_y, spots.little);
    let give = held(spots.mouth.bottom + 0.5 - (mouth + 2.4), 0.0, 1.4);
    let neck = (mouth + 2.4).min(head.base - 4.1) + give;
    let mut on = Cloth {
        outline: larger(head, 0.55),
        x: 16.0 + spots.turn * 5.0,
        neck,
        ends: neck - 2.7,
        foot: head.base + 0.5,
        out: Vec::new(),
    };
    // How tall the cloth is, and how wide at the ends of its neck.
    let (tall, w) = (on.foot - on.neck, on.half(on.ends));
    let pale = unlike(c, [CREAM, LINEN]);
    let dark = unlike(c, [NAVY, BLACK]);
    match outfit {
        Outfit::None => {}
        Outfit::Jersey => {
            on.round(CREAM);
            if little {
                on.band(0.36, 0.68, dark);
            } else {
                on.band(0.24, 0.42, dark);
                on.band(0.6, 0.78, dark);
            }
        }
        Outfit::ShirtAndTie => {
            let (tie, q) = (unlike(c, [RED, NAVY]), (tall - 1.0).min(3.4));
            on.round([226.0; 3]);
            on.put(
                trace![M(-1.1, 0.4) L(1.1, 0.4) L(1.9, tall - 1.0) L(0.0, tall - 0.1)
                    L(-1.9, tall - 1.0)],
                tie,
            );
            on.put(
                trace![M(-1.4, -0.2) L(1.4, -0.2) L(0.9, 1.8) L(-0.9, 1.8)],
                mix(tie, [16.0, 14.0, 30.0], 0.28),
            );
            for s in SIDES {
                on.put(
                    trace![M(s * (w - 0.2), -2.9) Q(s * w * 0.5, -0.5, s * 0.5, -0.2)
                        L(s * 3.2, q - 0.4) L(s * w * 0.74, 0.3) L(s * (w - 0.1), -1.1)],
                    CREAM,
                );
            }
        }
        Outfit::RollNeck => {
            let wool = unlike(c, [LINEN, [96.0, 72.0, 62.0]]);
            let shade = |k: f64| mix(wool, [20.0, 12.0, 16.0], k);
            on.round(wool);
            on.band(0.46, 0.6, shade(0.34));
            on.band(0.0, 0.5, mix(wool, [255.0; 3], 0.2));
            if !little {
                on.ribs(0.06, 0.44, &[2, 4, 6, 8, 10, 12, 14], 0.22, shade(0.12));
            }
        }
        Outfit::Neckerchief => {
            let cloth = unlike(c, [RED, NAVY]);
            on.round(pale);
            on.band(-0.04, 0.2, cloth);
            if !little {
                on.band(0.32, 0.4, cloth);
            }
            on.put(
                trace![M(-1.5, -0.7) Q(0.0, -1.2, 1.5, -0.7) Q(2.0, 0.7, 1.4, 1.7)
                    Q(0.0, 2.3, -1.4, 1.7) Q(-2.0, 0.7, -1.5, -0.7)],
                dim(cloth, 0.25),
            );
        }
        Outfit::WatchJacket => {
            on.round(pale);
            on.put(
                trace![M(-0.3, 0.2) L(0.3, 0.2) L(0.3, tall - 0.4) L(-0.3, tall - 0.4)],
                dim(pale, 0.2),
            );
            for s in SIDES {
                on.put(
                    trace![M(s * (w - 0.1), -2.9) Q(s * w * 0.5, -0.5, s * 0.2, -0.1)
                        L(s * 3.4, tall * 0.6) L(s * w * 0.76, 0.5) L(s * w, -1.0)],
                    dark,
                );
            }
            for x in [-1.6, 1.6] {
                let [x, y] = on.lie(x, tall * 0.72);
                on.out.push(fill(oval(x, y, 0.62, 0.62), COPPER));
            }
        }
        Outfit::Apron => {
            let cloth = unlike(c, [[168.0, 116.0, 76.0], [84.0, 60.0, 52.0]]);
            on.round([228.0; 3]);
            on.band(0.0, 0.14, CREAM);
            let w = on.half(on.foot - 2.0);
            let b = (7.8 / w).min(0.74);
            let y = on.foot - 1.6;
            // The bib lies on the cloth as its straps do.
            let [left, right] = [-b, b].map(|b| on.lie(b * on.half(y), tall * 0.36));
            on.wrap(cloth, y, |x| {
                trace![M(x(-1.0), y) Q(left[0], y - 0.2, left[0], left[1])
                    L(right[0], right[1]) Q(right[0], y - 0.2, x(1.0), y)]
            });
            for s in SIDES {
                on.put(
                    trace![M(s * (b * w - 0.2), tall * 0.4) L(s * (b * w - 2.0), tall * 0.4)
                        L(s * (b * w - 1.3), -1.2) L(s * (b * w + 0.5), -1.7)],
                    cloth,
                );
            }
        }
        Outfit::SailorJumper => {
            let wool = unlike(c, [[190.0, 194.0, 204.0], [74.0, 84.0, 112.0]]);
            on.round(wool);
            on.band(0.0, 0.24, dim(wool, 0.2));
            on.band(0.24, 0.29, dim(wool, 0.36));
            if !little {
                on.ribs(
                    0.4,
                    0.86,
                    &[1, 3, 5, 7, 9, 11, 13, 15],
                    0.2,
                    dim(wool, 0.14),
                );
            }
        }
    }
    on.out
}
