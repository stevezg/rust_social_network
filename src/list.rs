//! The List ADT: an ordered, position-indexed sequence.
//!
//! This is the textbook `ListInterface` (insert / remove / get by position)
//! layered over our `LinkedList`. Positions are 0-based here, unlike the
//! 1-based convention in the C++ textbook — `main.rs` adds the 1 when
//! talking to a human.

use crate::linked_list::{self, LinkedList};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct List<T> {
    items: LinkedList<T>,
}

impl<T> List<T> {
    pub fn new() -> Self {
        List {
            items: LinkedList::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Insert at `position` (0 = front, `len()` = back).
    /// Fails, returning the value, if `position > len()`.
    pub fn insert(&mut self, position: usize, item: T) -> Result<(), T> {
        self.items.insert(position, item)
    }

    /// Remove and return the item at `position`, or `None` if out of range.
    pub fn remove(&mut self, position: usize) -> Option<T> {
        self.items.remove(position)
    }

    pub fn get(&self, position: usize) -> Option<&T> {
        self.items.get(position)
    }

    pub fn get_mut(&mut self, position: usize) -> Option<&mut T> {
        self.items.get_mut(position)
    }

    /// Replace the item at `position`, returning the old one.
    pub fn set(&mut self, position: usize, item: T) -> Option<T> {
        self.get_mut(position)
            .map(|slot| std::mem::replace(slot, item))
    }

    /// Convenience wrappers for the two most common positions.
    pub fn pop_front(&mut self) -> Option<T> {
        self.items.pop_front()
    }

    pub fn push_front(&mut self, item: T) {
        self.items.push_front(item);
    }

    pub fn push_back(&mut self, item: T) {
        self.items.push_back(item);
    }

    pub fn clear(&mut self) {
        while self.items.pop_front().is_some() {}
    }

    /// Sort in place using our merge sort; see `sort.rs`.
    pub fn sort_by<F: Fn(&T, &T) -> bool>(&mut self, is_before: F) {
        let taken = std::mem::take(self);
        *self = crate::sort::merge_sort(taken, &is_before);
    }

    pub fn iter(&self) -> linked_list::Iter<'_, T> {
        self.items.iter()
    }

    pub fn iter_mut(&mut self) -> linked_list::IterMut<'_, T> {
        self.items.iter_mut()
    }
}

impl<T> Default for List<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> FromIterator<T> for List<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        List {
            items: iter.into_iter().collect(),
        }
    }
}

impl<'a, T> IntoIterator for &'a List<T> {
    type Item = &'a T;
    type IntoIter = linked_list::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut List<T> {
    type Item = &'a mut T;
    type IntoIter = linked_list::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positional_ops() {
        let mut l = List::new();
        l.push_back("b");
        l.push_front("a");
        assert_eq!(l.insert(2, "d"), Ok(()));
        assert_eq!(l.insert(2, "c"), Ok(()));
        assert_eq!(l.insert(9, "x"), Err("x"));
        assert_eq!(l.iter().copied().collect::<Vec<_>>(), ["a", "b", "c", "d"]);
        assert_eq!(l.set(1, "B"), Some("b"));
        assert_eq!(l.remove(1), Some("B"));
        assert_eq!(l.remove(5), None);
        assert_eq!(l.get(1), Some(&"c"));
        assert_eq!(l.pop_front(), Some("a"));
        l.sort_by(|a, b| a > b);
        assert_eq!(l.iter().copied().collect::<Vec<_>>(), ["d", "c"]);
        l.clear();
        assert!(l.is_empty());
    }
}
