//! The Bag ADT: an unordered collection with duplicates allowed.
//!
//! Nothing here cares about position, which is exactly the point — a
//! `UserList` or a friends list has no meaningful order, so offering
//! `insert_at(3)` would only invite misuse. Built on our `LinkedList`.

use crate::linked_list::{self, LinkedList};

#[derive(Clone, Debug)]
pub struct Bag<T> {
    items: LinkedList<T>,
}

impl<T> Bag<T> {
    pub fn new() -> Self {
        Bag {
            items: LinkedList::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn add(&mut self, item: T) {
        // Order is irrelevant to a bag, but appending keeps the on-disk
        // order stable across save/load, which makes diffs readable.
        self.items.push_back(item);
    }

    /// Remove and return the first item matching `pred`.
    pub fn remove_where<F: Fn(&T) -> bool>(&mut self, pred: F) -> Option<T> {
        self.items.remove_where(pred)
    }

    /// Remove *every* item matching `pred`; returns how many were removed.
    pub fn remove_all_where<F: Fn(&T) -> bool>(&mut self, pred: F) -> usize {
        let mut n = 0;
        while self.items.remove_where(&pred).is_some() {
            n += 1;
        }
        n
    }

    pub fn any<F: Fn(&T) -> bool>(&self, pred: F) -> bool {
        self.items.iter().any(pred)
    }

    pub fn find<F: Fn(&T) -> bool>(&self, pred: F) -> Option<&T> {
        self.items.iter().find(|x| pred(x))
    }

    pub fn find_mut<F: Fn(&T) -> bool>(&mut self, pred: F) -> Option<&mut T> {
        self.items.iter_mut().find(|x| pred(x))
    }

    pub fn clear(&mut self) {
        while self.items.pop_front().is_some() {}
    }

    pub fn iter(&self) -> linked_list::Iter<'_, T> {
        self.items.iter()
    }

    pub fn iter_mut(&mut self) -> linked_list::IterMut<'_, T> {
        self.items.iter_mut()
    }
}

/// The by-value conveniences only make sense when items can be compared.
impl<T: PartialEq> Bag<T> {
    pub fn contains(&self, item: &T) -> bool {
        self.any(|x| x == item)
    }

    /// Remove one occurrence of `item`. Returns whether anything was removed.
    pub fn remove(&mut self, item: &T) -> bool {
        self.remove_where(|x| x == item).is_some()
    }

    /// Count how many times `item` appears.
    pub fn frequency(&self, item: &T) -> usize {
        self.iter().filter(|x| *x == item).count()
    }
}

impl<T> Default for Bag<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, T> IntoIterator for &'a Bag<T> {
    type Item = &'a T;
    type IntoIter = linked_list::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Bag<T> {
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
    fn bag_semantics() {
        let mut b = Bag::new();
        b.add(1);
        b.add(2);
        b.add(2);
        b.add(3);
        assert_eq!(b.len(), 4);
        assert!(b.contains(&2));
        assert_eq!(b.frequency(&2), 2);
        assert!(b.remove(&2));
        assert_eq!(b.frequency(&2), 1);
        assert!(!b.remove(&42));
        assert_eq!(b.remove_all_where(|x| *x >= 2), 2);
        assert_eq!(b.iter().copied().collect::<Vec<_>>(), [1]);
        b.clear();
        assert!(b.is_empty());
    }
}
