//! A face dimmed as a whole, for GPUI, which has no opacity for a group: two layers that cover one
//! another, each half transparent, would show one through the other. The layers are cut into pieces
//! that do not overlap, each in the one colour seen there once they are all laid, to be filled at
//! the face's opacity. Only a face that is off and wears something needs it, and it hardly moves.

use std::collections::HashMap;

use flottille_face::{Layer, P, Rgb};

/// What is laid: its outlines, filled even-odd, its colour and its opacity.
pub(super) struct Laid {
    pub outlines: Vec<Vec<P>>,
    pub rgb: Rgb,
    pub alpha: f64,
}

impl Laid {
    pub(super) fn of(layer: &Layer) -> Self {
        Self {
            outlines: layer.outlines.iter().map(|o| o.to_vec()).collect(),
            rgb: layer.rgb,
            alpha: layer.alpha,
        }
    }
}

/// The pieces of one colour: each is a quadrilateral, its top edge left to right, then its bottom
/// edge right to left.
pub(super) struct Piece {
    pub rgb: Rgb,
    pub alpha: f64,
    pub quads: Vec<[P; 4]>,
}

/// An edge of a layer, downwards.
struct Edge {
    from: P,
    to: P,
    layer: usize,
}

impl Edge {
    fn x(&self, y: f64) -> f64 {
        let k = ((y - self.from[1]) / (self.to[1] - self.from[1])).clamp(0.0, 1.0);
        self.from[0] + (self.to[0] - self.from[0]) * k
    }

    /// The y at which it crosses `other`, if it does.
    fn crosses(&self, other: &Self) -> Option<f64> {
        let top = self.from[1].max(other.from[1]);
        let bottom = self.to[1].min(other.to[1]);
        if bottom <= top {
            return None;
        }
        let (above, below) = (self.x(top) - other.x(top), self.x(bottom) - other.x(bottom));
        (above * below < 0.0).then(|| top + (bottom - top) * above / (above - below))
    }
}

/// How far a point may be from the line that replaces it, in units of the face: under a tenth of a
/// pixel at its largest.
const CLOSE: f64 = 0.01;

/// An outline with fewer points: those nearly in line are left out.
fn simpler(points: &[P]) -> Vec<P> {
    let mut out: Vec<P> = Vec::new();
    let mut skipped: Vec<P> = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        let next = points[(i + 1) % points.len()];
        skipped.push(p);
        let inline = out.last().is_some_and(|&[x, y]| {
            let (dx, dy) = (next[0] - x, next[1] - y);
            let long = dx.hypot(dy);
            long > 0.0
                && skipped
                    .iter()
                    .all(|q| ((q[0] - x) * dy - (q[1] - y) * dx).abs() <= CLOSE * long)
        });
        if !inline {
            out.push(p);
            skipped.clear();
        }
    }
    out
}

/// The colour and the opacity of the layers `on` (a bit each), laid one over the other.
fn blend(layers: &[Laid], on: u64) -> (Rgb, f64) {
    let (mut rgb, mut alpha) = ([0.0; 3], 0.0);
    for (i, layer) in layers.iter().enumerate() {
        if on & (1 << i) != 0 {
            let under = alpha * (1.0 - layer.alpha);
            alpha = under + layer.alpha;
            if alpha > 0.0 {
                rgb = [0, 1, 2].map(|c| (rgb[c] * under + layer.rgb[c] * layer.alpha) / alpha);
            }
        }
    }
    (rgb, alpha)
}

/// The pieces of `layers`, back to front, of which there are 64 at most.
pub(super) fn flattened(layers: &[Laid]) -> Vec<Piece> {
    let mut edges = Vec::new();
    for (layer, laid) in layers.iter().enumerate() {
        for outline in &laid.outlines {
            let points = simpler(outline);
            for (i, &a) in points.iter().enumerate() {
                let b = points[(i + 1) % points.len()];
                if a[1] != b[1] {
                    let (from, to) = if a[1] < b[1] { (a, b) } else { (b, a) };
                    edges.push(Edge { from, to, layer });
                }
            }
        }
    }
    edges.sort_by(|a, b| a.from[1].total_cmp(&b.from[1]));
    // Between two of these heights no edge begins, ends or crosses another.
    let mut heights: Vec<f64> = edges.iter().flat_map(|e| [e.from[1], e.to[1]]).collect();
    for (i, edge) in edges.iter().enumerate() {
        let later = edges[i + 1..].iter();
        let beside = later.take_while(|other| other.from[1] < edge.to[1]);
        heights.extend(beside.filter_map(|other| edge.crosses(other)));
    }
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|a, b| *a - *b < 1e-9);

    let mut pieces: Vec<Piece> = Vec::new();
    // The piece of each set of layers; and the cells that end where this band begins: their two
    // edges, their set, and the height they began at.
    let mut piece_of: HashMap<u64, usize> = HashMap::new();
    let mut open: Vec<(usize, usize, u64, f64)> = Vec::new();
    let close = |pieces: &mut Vec<Piece>,
                 piece_of: &mut HashMap<u64, usize>,
                 (left, right, on, top): (usize, usize, u64, f64),
                 bottom: f64| {
        let at = *piece_of.entry(on).or_insert_with(|| {
            let (rgb, alpha) = blend(layers, on);
            pieces.push(Piece {
                rgb,
                alpha,
                quads: Vec::new(),
            });
            pieces.len() - 1
        });
        let (left, right) = (&edges[left], &edges[right]);
        pieces[at].quads.push([
            [left.x(top), top],
            [right.x(top), top],
            [right.x(bottom), bottom],
            [left.x(bottom), bottom],
        ]);
    };
    let mut active: Vec<usize> = Vec::new();
    let mut coming = 0;
    for band in heights.windows(2) {
        let (top, bottom) = (band[0], band[1]);
        let middle = (top + bottom) / 2.0;
        while coming < edges.len() && edges[coming].from[1] < middle {
            active.push(coming);
            coming += 1;
        }
        active.retain(|&edge| edges[edge].to[1] > middle);
        active.sort_by(|&a, &b| edges[a].x(middle).total_cmp(&edges[b].x(middle)));
        let mut cells = Vec::new();
        let (mut on, mut left) = (0u64, 0);
        for &edge in &active {
            if on != 0 {
                cells.push((left, edge, on));
            }
            on ^= 1 << edges[edge].layer;
            left = edge;
        }
        // A cell goes on through the bands while its two edges do.
        let before = std::mem::take(&mut open);
        for cell in &before {
            if !cells.contains(&(cell.0, cell.1, cell.2)) {
                close(&mut pieces, &mut piece_of, *cell, top);
            }
        }
        open.extend(cells.into_iter().map(|(left, right, on)| {
            let same = before
                .iter()
                .find(|cell| (cell.0, cell.1, cell.2) == (left, right, on));
            (left, right, on, same.map_or(top, |cell| cell.3))
        }));
    }
    if let Some(&bottom) = heights.last() {
        for cell in open {
            close(&mut pieces, &mut piece_of, cell, bottom);
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_face::{Expression, FaceSize, Head, Life, Mark, Style, Temper, Top};

    fn square(x0: f64, y0: f64, x1: f64, y1: f64, rgb: Rgb, alpha: f64) -> Laid {
        Laid {
            outlines: vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]],
            rgb,
            alpha,
        }
    }

    fn inside(p: P, outline: &[P]) -> bool {
        let mut within = false;
        for (i, a) in outline.iter().enumerate() {
            let b = outline[(i + 1) % outline.len()];
            if (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
            {
                within = !within;
            }
        }
        within
    }

    /// What `pieces` fill at `p`: never more than one.
    fn seen(pieces: &[Piece], p: P) -> Option<(Rgb, f64)> {
        let mut at = pieces.iter().flat_map(|piece| {
            let quads = piece.quads.iter().filter(|quad| inside(p, &quad[..]));
            quads.map(|_| (piece.rgb, piece.alpha))
        });
        let first = at.next();
        assert!(at.next().is_none(), "two pieces at {p:?}");
        first
    }

    #[test]
    fn layers_that_cover_one_another_are_cut_into_pieces_that_do_not() {
        let (red, blue) = ([200.0, 0.0, 0.0], [0.0, 0.0, 200.0]);
        let layers = [
            square(0.0, 0.0, 4.0, 4.0, red, 1.0),
            square(2.0, 1.0, 6.0, 3.0, blue, 0.5),
        ];
        let pieces = flattened(&layers);
        assert_eq!(seen(&pieces, [1.0, 2.0]), Some((red, 1.0)));
        assert_eq!(seen(&pieces, [3.0, 0.5]), Some((red, 1.0)));
        assert_eq!(seen(&pieces, [3.0, 2.0]), Some(([100.0, 0.0, 100.0], 1.0)));
        assert_eq!(seen(&pieces, [5.0, 2.0]), Some((blue, 0.5)));
        assert_eq!(seen(&pieces, [5.0, 3.5]), None);
    }

    #[test]
    fn a_dressed_face_that_is_off_is_seen_as_its_layers_are_laid() {
        let teal = [57.0, 197.0, 187.0];
        for (top, mark) in [
            (Top::Jester, Mark::RoundGlasses),
            (Top::Astronaut, Mark::Cheeks),
            (Top::Rabbit, Mark::Stripes),
        ] {
            let mut life = Life::new(1, Expression::Offline, Head::Circle, teal, FaceSize::Large);
            life.set_mouth(true, 0.0, true);
            let style = Style {
                top,
                mark,
                temper: Some(Temper::Shy),
                ..Style::default()
            };
            life.set_style(style, 0.0, true);
            let sketch = life.sketch(0.0, true);
            let drawing = life.build(&sketch);
            assert!(drawing.dims_whole());
            let laid: Vec<Laid> = drawing.layers().iter().map(Laid::of).collect();
            let pieces = flattened(&laid);
            let (mut wrong, mut filled) = (0, 0);
            for x in 0..90 {
                for y in 0..90 {
                    let p = [f64::from(x) * 0.42 - 2.83, f64::from(y) * 0.42 - 4.47];
                    let mut on = 0;
                    for (i, layer) in laid.iter().enumerate() {
                        let odd = layer.outlines.iter().filter(|o| inside(p, o)).count() % 2;
                        on |= (odd as u64) << i;
                    }
                    let due = blend(&laid, on);
                    let ours = seen(&pieces, p).unwrap_or(([0.0; 3], 0.0));
                    filled += usize::from(due.1 > 0.0);
                    wrong += usize::from(due != ours);
                }
            }
            // The points left out of an outline move its edge by a hundredth of a unit.
            assert!(filled > 2000, "{top:?}: {filled}");
            assert!(wrong < filled / 100, "{top:?}: {wrong} of {filled}");
            let quads: usize = pieces.iter().map(|piece| piece.quads.len()).sum();
            assert!(quads < 4000, "{top:?}: {quads}");
        }
    }
}
