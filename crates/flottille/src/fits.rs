//! What one answer holds at most (#2105): a list or a page a method answers keeps, of its items,
//! as many as fit in `PAGE_BYTES` with the rest of the answer, one at least, and says `more` when
//! it left some out, with the `cursor` its rest is asked for after (`page`, #2481). One item too large alone is given cut (`bounded`, #2217). The same rule whoever asks: a client of this machine, or one of another
//! machine, whose answer comes in one frame of the link (`flottille_link::FRAME_LIMIT`).

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::projects::Failure;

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
/// answer, one at least (cut when it does not fit alone), from the end `keep` says: whether some were left out.
pub fn fit<T: Serialize + DeserializeOwned>(items: &mut Vec<T>, around: usize, keep: Keep) -> bool {
    fit_within(items, around, keep, PAGE_BYTES)
}

/// [`fit`] within `budget` bytes, for a message with less room than an answer (a ghost's frame).
pub fn fit_within<T: Serialize + DeserializeOwned>(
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
    let more = kept < items.len();
    match keep {
        Keep::First => items.truncate(kept),
        Keep::Last => {
            items.drain(..items.len() - kept);
        }
    }
    if bytes > budget
        && let [alone] = items.as_mut_slice()
    {
        cut(alone, budget.saturating_sub(around + 1));
    }
    more
}

/// The page of `items` after the place `cursor`: as many as fit, each as `show` gives it, and the
/// place the next page starts after when some are left. The `place` of an item never changes while
/// it is listed, so that what comes or goes between two pages moves no other: none is given twice,
/// none missed. A list that fits whole keeps its own order; its pages follow the places.
pub fn page<T>(
    mut items: Vec<T>,
    cursor: Option<&str>,
    place: impl Fn(&T) -> String,
    show: impl Fn(&T) -> Value,
) -> (Vec<Value>, Option<String>) {
    if cursor.is_none() {
        let (shown, all) = first(&items, &show);
        if all {
            return (shown, None);
        }
    }
    items.retain(|item| cursor.is_none_or(|cursor| place(item).as_str() > cursor));
    items.sort_by_cached_key(&place);
    let (shown, all) = first(&items, &show);
    let next = (!all).then(|| place(&items[shown.len() - 1]));
    (shown, next)
}

/// The first of `items` that fit, one at least, cut when it does not fit alone; whether all did.
fn first<T>(items: &[T], show: impl Fn(&T) -> Value) -> (Vec<Value>, bool) {
    let mut shown = Vec::new();
    let mut bytes = 0;
    for item in items {
        let mut said = show(item);
        let size = said.to_string().len() + 1;
        if size > PAGE_BYTES && shown.is_empty() {
            cut(&mut said, PAGE_BYTES - 1);
        } else if bytes + size > PAGE_BYTES {
            return (shown, false);
        }
        bytes += size;
        shown.push(said);
    }
    (shown, true)
}

/// The place of what was made at `at` (ms), in the order it was made.
pub fn made_at(at: u64, id: &str) -> String {
    format!("{at:020} {id}")
}

/// What was made at the place `cursor`, as [`made_at`] writes it; `None` for the start (empty).
/// Refused in words when it is no such place.
pub fn made(cursor: &str) -> Result<Option<(u64, &str)>, Failure> {
    if cursor.is_empty() {
        return Ok(None);
    }
    cursor
        .split_once(' ')
        .filter(|(at, _)| at.len() == 20 && at.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|(at, id)| Some((at.parse().ok()?, id)))
        .map(Some)
        .ok_or_else(|| no_page(cursor))
}

/// Refused in words unless `cursor` is a place of [`made_at`].
pub fn made_place(cursor: Option<&str>) -> Result<(), Failure> {
    cursor.map_or(Ok(()), |cursor| made(cursor).map(drop))
}

/// Refused in words unless `cursor` is a place of [`named`].
pub fn named_place(cursor: Option<&str>) -> Result<(), Failure> {
    match cursor {
        Some(cursor) if !cursor.is_empty() && !cursor.contains('\n') => Err(no_page(cursor)),
        _ => Ok(()),
    }
}

/// The place of what is listed by the name of what holds it, then by its own.
pub fn named(of: &str, name: &str) -> String {
    format!("{of}\n{name}")
}

pub fn no_page(cursor: &str) -> Failure {
    Failure::new(
        "invalid-params",
        format!("there is no page after `{cursor}`: give the `cursor` of the answer before"),
    )
}

/// The answer that holds a page of the list `name`.
pub fn answer(name: &str, (items, next): (Vec<Value>, Option<String>)) -> Value {
    let mut answer = json!({"more": next.is_some()});
    answer[name] = items.into();
    if let Some(next) = next {
        answer["cursor"] = next.into();
    }
    answer
}

/// Cuts the long texts and lists of `item` until it fits in `budget` bytes: whether it does; it is
/// left as it is when no cut leaves such an item.
pub fn cut<T: Serialize + DeserializeOwned>(item: &mut T, budget: usize) -> bool {
    let Ok(whole) = serde_json::to_value(&*item) else {
        return false;
    };
    let (bounded, _) = flottille_core::bounded::within(&whole, budget, 10_000, budget);
    if whole.is_object() && !bounded.is_object() {
        return false;
    }
    match serde_json::from_value(bounded) {
        Ok(bounded) => {
            *item = bounded;
            true
        }
        Err(_) => false,
    }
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
        assert!(huge[0].len() < PAGE_BYTES, "cut to fit");
        assert!(huge[0].ends_with(" chars›"));
        let mut small = vec!["a".to_owned(), "b".to_owned()];
        assert!(!fit(&mut small, 0, Keep::Last));
        assert_eq!(small.len(), 2);
    }

    #[test]
    fn the_pages_of_a_list_miss_none_and_repeat_none_while_it_changes() {
        let item = |n: usize| (n, "x".repeat(PAGE_BYTES / 4));
        let place = |item: &(usize, String)| made_at(item.0 as u64, "");
        let show = |item: &(usize, String)| json!(item);
        let numbers = |page: &[Value]| -> Vec<u64> {
            page.iter().map(|item| item[0].as_u64().unwrap()).collect()
        };
        let (small, next) = page(vec![2, 1], None, |n| n.to_string(), |n| json!(n));
        assert_eq!((small, next), (vec![json!(2), json!(1)], None));

        let list: Vec<_> = [7, 2, 3, 4, 5, 6].map(item).into();
        let (given, next) = page(list, None, place, show);
        assert_eq!(numbers(&given), [2, 3, 4]);
        // The last one given and one before it went, one came.
        let list: Vec<_> = [7, 3, 5, 6, 8].map(item).into();
        let (given, next) = page(list, next.as_deref(), place, show);
        assert_eq!(numbers(&given), [5, 6, 7]);
        let (given, next) = page(vec![item(8)], next.as_deref(), place, show);
        assert_eq!((numbers(&given), next), (vec![8], None));

        let huge = vec![(1, "x".repeat(2 * PAGE_BYTES)), item(2)];
        let (given, next) = page(huge, None, place, show);
        assert_eq!(given.len(), 1, "one at least");
        assert!(next.is_some() && given[0].to_string().len() < PAGE_BYTES);
    }
}
