//! The numbers of the new faces (#2695), beside those of `model.rs`, which the faces of before and the
//! fixture of their ports (`phone.rs`) keep as they are.
//!
//! How composed a new face is: what it says stays the same, but its head goes less far, no change
//! overshoots, its mouth opens less, each eye has one glint and it moves less often. The shares left of
//! each number.

use super::acts::Key;
use super::model::{HeadDef, HeadKind, MouthDef, MouthMotion, MouthShape, P, head_def, lerp};

pub(crate) const MOVES: [(Key, f64); 8] = [
    (Key::Bob, 0.38),
    (Key::Hx, 0.35),
    (Key::Roll, 0.42),
    (Key::Grow, 0.0),
    (Key::Wink, 0.0),
    (Key::Yaw, 0.85),
    (Key::Pitch, 0.7),
    (Key::Glint, GLINT),
];
/// Of how far the head is from its own width and height.
pub(crate) const STRETCH: f64 = 0.3;
pub(crate) const GLINT: f64 = 0.82;
/// Of what an act opens the mouth by, and of a mouth that is open at rest.
pub(crate) const MOUTH: f64 = 0.4;
pub(crate) const WIDE: f64 = 0.55;
pub(crate) const ROUND: f64 = 0.15;
/// Asking's mouth, half its width and half its height; and how far its eyes go back to the round
/// ones.
pub(crate) const ASKING: [f64; 2] = [1.05, 0.36];
pub(crate) const ASKING_EYES: f64 = 0.85;
/// How fast an act is played, and how much longer the pause after it is, in seconds.
pub(crate) const TEMPO: f64 = 0.88;
pub(crate) const MORE_REST: [f64; 2] = [0.84, 1.68];

/// The white of a new face's eye and its pupil (#2809), in the drawing's numbers: today's eye stays
/// dark.
pub(crate) mod white {
    use super::P;

    /// The white itself, the same on every head.
    pub(crate) const PAPER: [f64; 3] = [250.0, 251.0, 253.0];
    /// How much larger the eye is than the dark one.
    pub(crate) const GROW: f64 = 1.1;
    /// How far the eye follows the gaze, across and down, and how far it sinks: the pupil does the
    /// rest.
    pub(crate) const FOLLOWS: [f64; 3] = [0.3, 0.2, 0.4];
    /// The ball behind the lids: how much ink is in the head's colour, and how far it goes past the
    /// eye, on a face of 22 px or less and on a larger one.
    pub(crate) const SHADE: f64 = 0.07;
    pub(crate) const RIM: [f64; 2] = [0.5, 0.35];
    /// How far open the eye is where its white begins to show, and over how much more it is there.
    pub(crate) const SHUT: [f64; 2] = [0.13, 0.05];
    /// The pupil's radius, of the smaller one of the eye, small and larger, how much taller it is
    /// than wide, and how far it stays from the ball's edge.
    pub(crate) const PUPIL: [f64; 2] = [0.68, 0.66];
    pub(crate) const TALLER: f64 = 1.06;
    pub(crate) const ROOM: f64 = 0.25;
    /// Of the room it has: how far in it is when it looks straight ahead, and how far down it goes.
    pub(crate) const CROSS: f64 = 0.14;
    pub(crate) const DOWN: f64 = 0.6;
    /// How much of its height the lids leave seen, over or under its middle.
    pub(crate) const KEEP: f64 = 0.72;
    /// Its light: where, its radius, small and larger, in the pupil's, and its opacity.
    pub(crate) const LIGHT_AT: P = [0.32, -0.36];
    pub(crate) const LIGHT: [f64; 2] = [0.3, 0.27];
    pub(crate) const LIGHT_OPACITY: f64 = 0.95;
}

/// Half the height of a mouth that is a line.
const LINE: f64 = 0.12;

/// A mouth less open and less wavy.
pub(crate) fn quieter(shape: MouthShape) -> MouthShape {
    let mut m = shape;
    // From a line's height on, so that a mouth that opens never jumps.
    if m.top > LINE {
        m.top = lerp(LINE, m.top, MOUTH);
        m.bottom = m.top;
    }
    m.wave *= MOUTH;
    m
}

/// The mouth of an expression at rest.
pub(crate) fn mouth_at_rest(def: &MouthDef) -> MouthShape {
    let mut m = quieter(def.shape);
    if let MouthMotion::Pop { .. } = def.motion {
        [m.w, m.top] = ASKING;
        m.bottom = m.top;
    }
    m
}

/// The head of a new face: four are drawn again, with true arcs and straight lines and the mass of the
/// round one.
pub(crate) const fn redrawn_head(head: super::Head) -> HeadDef {
    use super::Head;
    let (kind, cy, eyes_y, spread, mouth_y, base) = match head {
        Head::Pill => (
            HeadKind::Stadium { a: 14.4, r: 11.0 },
            16.6,
            16.2,
            6.3,
            21.8,
            27.6,
        ),
        Head::Dome => (
            HeadKind::Corners {
                a: 14.2,
                b: 10.8,
                r: [14.2, 4.0, 4.0, 14.2],
            },
            17.6,
            18.0,
            6.2,
            23.2,
            28.4,
        ),
        Head::Egg => (
            HeadKind::Superellipse {
                a: 12.8,
                b_top: 15.0,
                b_bottom: 11.0,
                n_top: 2.0,
                n_bottom: 2.15,
            },
            18.4,
            17.8,
            5.7,
            23.6,
            29.4,
        ),
        Head::Hexagon => (
            HeadKind::Rounded {
                core: &SOFT_HEXAGON,
                r: 4.6,
            },
            16.5,
            16.0,
            5.9,
            21.6,
            29.6,
        ),
        _ => return head_def(head),
    };
    HeadDef {
        kind,
        cx: 16.0,
        cy,
        eyes_y,
        spread,
        mouth_y,
        base,
    }
}

const SOFT_HEXAGON: [P; 6] = [
    [-4.9, -8.5],
    [4.9, -8.5],
    [9.8, 0.0],
    [4.9, 8.5],
    [-4.9, 8.5],
    [-9.8, 0.0],
];
