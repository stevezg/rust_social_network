//! A hand-written merge sort over our `List`.
//!
//! Merge sort is the natural choice for a linked structure: splitting and
//! merging are pure pop/push operations, so it needs no random access, no
//! extra buffer, and no `unsafe`. O(n log n), stable.
//!
//! The ordering is passed in as a comparator, `is_before(a, b)`, so the same
//! function sorts posts by creation time, by last activity, or anything else.
//! Rust closures are the "function pointer" option from the assignment; the
//! "Comparator object" option is a trait, and `Wall::sorted` in `wall.rs`
//! shows that style too.

use crate::list::List;

/// Sort `list` so that `is_before(x, y)` holds for every adjacent pair
/// where it can. Elements that compare equal keep their original order.
pub fn merge_sort<T, F>(mut list: List<T>, is_before: &F) -> List<T>
where
    F: Fn(&T, &T) -> bool,
{
    if list.len() <= 1 {
        return list;
    }

    // Split: move the first half into its own list.
    let half = list.len() / 2;
    let mut left = List::new();
    for _ in 0..half {
        left.push_back(list.pop_front().expect("half < len"));
    }

    let left = merge_sort(left, is_before);
    let right = merge_sort(list, is_before);
    merge(left, right, is_before)
}

/// Interleave two sorted lists into one sorted list.
fn merge<T, F>(mut left: List<T>, mut right: List<T>, is_before: &F) -> List<T>
where
    F: Fn(&T, &T) -> bool,
{
    let mut out = List::new();
    loop {
        match (left.get(0), right.get(0)) {
            // Take from the right only if it is *strictly* before the
            // left; on ties the left (earlier) element wins → stable.
            (Some(l), Some(r)) => {
                if is_before(r, l) {
                    out.push_back(right.pop_front().expect("peeked"));
                } else {
                    out.push_back(left.pop_front().expect("peeked"));
                }
            }
            (Some(_), None) => out.push_back(left.pop_front().expect("peeked")),
            (None, Some(_)) => out.push_back(right.pop_front().expect("peeked")),
            (None, None) => return out,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list_of<T>(items: impl IntoIterator<Item = T>) -> List<T> {
        let mut l = List::new();
        for i in items {
            l.push_back(i);
        }
        l
    }

    #[test]
    fn sorts_numbers_both_ways() {
        let l = list_of([5, 3, 9, 1, 4, 1, 8]);
        let asc = merge_sort(l, &|a, b| a < b);
        assert_eq!(asc.iter().copied().collect::<Vec<_>>(), [1, 1, 3, 4, 5, 8, 9]);
        let desc = merge_sort(asc, &|a, b| a > b);
        assert_eq!(desc.iter().copied().collect::<Vec<_>>(), [9, 8, 5, 4, 3, 1, 1]);
    }

    #[test]
    fn handles_empty_and_single() {
        assert!(merge_sort(List::<i32>::new(), &|a, b| a < b).is_empty());
        let one = merge_sort(list_of([7]), &|a, b| a < b);
        assert_eq!(one.get(0), Some(&7));
    }

    #[test]
    fn is_stable() {
        // sort by the number only; letters must keep their input order
        let l = list_of([(2, 'a'), (1, 'b'), (2, 'c'), (1, 'd')]);
        let s = merge_sort(l, &|a, b| a.0 < b.0);
        assert_eq!(
            s.iter().copied().collect::<Vec<_>>(),
            [(1, 'b'), (1, 'd'), (2, 'a'), (2, 'c')]
        );
    }

    #[test]
    fn large_random_ish_input() {
        // deterministic LCG so the test is reproducible
        let mut x: u64 = 12345;
        let mut items = Vec::new();
        for _ in 0..2000 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            items.push((x >> 33) as u32 % 1000);
        }
        let sorted = merge_sort(list_of(items.clone()), &|a, b| a < b);
        items.sort();
        assert_eq!(sorted.iter().copied().collect::<Vec<_>>(), items);
    }
}
