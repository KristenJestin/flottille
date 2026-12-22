//! What one answer holds at most (#2105): a list or a page a method answers keeps, of its items,
//! as many as fit in `PAGE_BYTES` with the rest of the answer, one at least, and says `more` when
//! it left some out. The same rule whoever asks: a client of this machine, or one of another
//! machine, whose answer comes in one frame of the link (`flottille_link::FRAME_LIMIT`).

use serde::Serialize;

/// The bytes one answer holds at most, the items and what is around them counted whole.
pub const PAGE_BYTES: usize = 1_000_000;
const _: () = assert!(PAGE_BYTES < flottille_link::FRAME_LIMIT);

/// Which end of a list is kept when not all of it fits.
#[derive(Clone, Copy)]
pub enum Keep {
    /// The first items: a page read forward.
    First,
    /// The last items: the newest of a list kept oldest first.
    Last,
}

/// Keeps of `items` as many as fit in [`PAGE_BYTES`] beside `around` bytes of the rest of the
/// answer, one at least, from the end `keep` says: whether some were left out.
pub fn fit<T: Serialize>(items: &mut Vec<T>, around: usize, keep: Keep) -> bool {
    fit_within(items, around, keep, PAGE_BYTES)
}

/// [`fit`] within `budget` bytes, for a message with less room than an answer (a ghost's frame).
pub fn fit_within<T: Serialize>(
    items: &mut Vec<T>,
    around: usize,
    keep: Keep,
    budget: usize,
) -> bool {
    let size = |item: &T| serde_json::to_string(item).map_or(0, |said| said.len() + 1);
    let mut bytes = around;
    let mut kept = 0;
    let order: Box<dyn Iterator<Item = &T>> = match keep {
        Keep::First => Box::new(items.iter()),
        Keep::Last => Box::new(items.iter().rev()),
    };
    for item in order {
        let size = size(item);
        if kept > 0 && bytes + size > budget {
            break;
        }
        bytes += size;
        kept += 1;
    }
    if kept == items.len() {
        return false;
    }
    match keep {
        Keep::First => items.truncate(kept),
        Keep::Last => {
            items.drain(..items.len() - kept);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_fits_is_kept_from_the_end_asked_one_at_least() {
        let item = "x".repeat(PAGE_BYTES / 4);
        let mut first: Vec<String> = (0..6).map(|n| format!("{n}{item}")).collect();
        assert!(fit(&mut first, 0, Keep::First));
        assert_eq!(first.len(), 3);
        assert!(first[0].starts_with('0'));
        let mut last: Vec<String> = (0..6).map(|n| format!("{n}{item}")).collect();
        assert!(fit(&mut last, 0, Keep::Last));
        assert_eq!(last.len(), 3);
        assert!(last[2].starts_with('5'));
        let mut huge = vec!["x".repeat(2 * PAGE_BYTES), "y".to_owned()];
        assert!(fit(&mut huge, 0, Keep::First));
        assert_eq!(huge.len(), 1, "one at least");
        let mut small = vec!["a", "b"];
        assert!(!fit(&mut small, 0, Keep::Last));
        assert_eq!(small.len(), 2);
    }
}
