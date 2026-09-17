//! A hand-rolled doubly linked list, the Rust analogue of the C++ `template`
//! class from the assignment.
//!
//! Rust's ownership rules make a *doubly* linked list awkward to express with
//! only safe code: every node would need to be owned by its predecessor *and*
//! reachable from its successor, which is exactly the kind of shared mutation
//! the borrow checker exists to forbid. The idiomatic answers are either
//! `Rc<RefCell<Node>>` (runtime-checked, noisy) or raw pointers wrapped in a
//! small, carefully audited `unsafe` core. This file does the latter, which is
//! also what `std::collections::LinkedList` does internally.
//!
//! Invariants that every `unsafe` block below relies on:
//!   * Every node is heap-allocated with `Box::new` and freed exactly once
//!     with `Box::from_raw`.
//!   * `head.prev` and `tail.next` are always null.
//!   * For any node `n`, `n.next.prev == n` and `n.prev.next == n`
//!     (when those pointers are non-null).
//!   * `len` equals the number of reachable nodes.

use std::ptr;

/// One cell of the list. Only ever touched through raw pointers.
struct Node<T> {
    value: T,
    prev: *mut Node<T>,
    next: *mut Node<T>,
}

/// A doubly linked list of `T`.
pub struct LinkedList<T> {
    head: *mut Node<T>,
    tail: *mut Node<T>,
    len: usize,
}

impl<T> LinkedList<T> {
    /// The constructor. An empty list owns no heap memory at all.
    pub fn new() -> Self {
        LinkedList {
            head: ptr::null_mut(),
            tail: ptr::null_mut(),
            len: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Append an element to the end of the list. O(1).
    pub fn push_back(&mut self, value: T) {
        // Box::into_raw hands us ownership of the allocation as a raw
        // pointer; we are now responsible for freeing it (see `Drop`).
        let node = Box::into_raw(Box::new(Node {
            value,
            prev: self.tail,
            next: ptr::null_mut(),
        }));

        // SAFETY: `node` was just allocated and is valid. `self.tail`, if
        // non-null, points to a live node we own.
        unsafe {
            if self.tail.is_null() {
                self.head = node;
            } else {
                (*self.tail).next = node;
            }
        }
        self.tail = node;
        self.len += 1;
    }

    /// Prepend an element to the front of the list. O(1).
    pub fn push_front(&mut self, value: T) {
        let node = Box::into_raw(Box::new(Node {
            value,
            prev: ptr::null_mut(),
            next: self.head,
        }));

        // SAFETY: symmetric to `push_back`.
        unsafe {
            if self.head.is_null() {
                self.tail = node;
            } else {
                (*self.head).prev = node;
            }
        }
        self.head = node;
        self.len += 1;
    }

    /// Insert `value` so that it ends up at position `index` (0 = front,
    /// `len` = back). Returns `Err(value)` if `index > len`, handing the
    /// value back so nothing is lost. O(n).
    pub fn insert(&mut self, index: usize, value: T) -> Result<(), T> {
        if index > self.len {
            return Err(value);
        }
        if index == 0 {
            self.push_front(value);
            return Ok(());
        }
        if index == self.len {
            self.push_back(value);
            return Ok(());
        }
        // Strictly in the middle: `next` and `next.prev` are both non-null.
        let next = self.node_at(index).expect("index < len checked above");
        // SAFETY: `next` is a live node with a live predecessor, because
        // 0 < index < len.
        unsafe {
            let prev = (*next).prev;
            let node = Box::into_raw(Box::new(Node { value, prev, next }));
            (*prev).next = node;
            (*next).prev = node;
        }
        self.len += 1;
        Ok(())
    }

    /// Remove and return the first element, or `None` if empty. O(1).
    pub fn pop_front(&mut self) -> Option<T> {
        if self.head.is_null() {
            return None;
        }
        // SAFETY: head is non-null, so it points at a live node.
        unsafe { Some(self.unlink(self.head)) }
    }

    /// Remove and return the last element, or `None` if empty. O(1).
    pub fn pop_back(&mut self) -> Option<T> {
        if self.tail.is_null() {
            return None;
        }
        // SAFETY: tail is non-null, so it points at a live node.
        unsafe { Some(self.unlink(self.tail)) }
    }

    /// Remove and return the element at `index`, or `None` if out of range.
    /// O(n) — this is a linked list, after all.
    pub fn remove(&mut self, index: usize) -> Option<T> {
        let node = self.node_at(index)?;
        // SAFETY: `node_at` only returns pointers to live nodes in this list.
        unsafe { Some(self.unlink(node)) }
    }

    /// Remove the first element for which `pred` returns true.
    /// Returns the removed element, or `None` if nothing matched.
    pub fn remove_where<F: Fn(&T) -> bool>(&mut self, pred: F) -> Option<T> {
        let mut cur = self.head;
        // SAFETY: we walk only through `next` pointers of live nodes and stop
        // at null; `unlink` is called at most once and we return immediately.
        unsafe {
            while !cur.is_null() {
                if pred(&(*cur).value) {
                    return Some(self.unlink(cur));
                }
                cur = (*cur).next;
            }
        }
        None
    }

    /// Borrow the element at `index`.
    pub fn get(&self, index: usize) -> Option<&T> {
        // SAFETY: `node_at` returns a live node; the returned reference is
        // tied to `&self`, so the list cannot be mutated while it is alive.
        self.node_at(index).map(|n| unsafe { &(*n).value })
    }

    /// Mutably borrow the element at `index`.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        // SAFETY: as in `get`, but tied to `&mut self`, so it is exclusive.
        self.node_at(index).map(|n| unsafe { &mut (*n).value })
    }

    /// Iterate front to back. This is the Rust version of "return the head
    /// so callers can walk the list" — except callers can't corrupt it.
    pub fn iter(&self) -> Iter<'_, T> {
        Iter {
            cur: self.head,
            _marker: std::marker::PhantomData,
        }
    }

    /// Iterate front to back with mutable access to each element.
    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        IterMut {
            cur: self.head,
            _marker: std::marker::PhantomData,
        }
    }

    // ----- private helpers -------------------------------------------------

    /// Walk to the node at `index`. Starts from whichever end is closer.
    fn node_at(&self, index: usize) -> Option<*mut Node<T>> {
        if index >= self.len {
            return None;
        }
        // SAFETY: `index < len`, so we never run off the end of the chain.
        unsafe {
            if index < self.len / 2 {
                let mut cur = self.head;
                for _ in 0..index {
                    cur = (*cur).next;
                }
                Some(cur)
            } else {
                let mut cur = self.tail;
                for _ in 0..(self.len - 1 - index) {
                    cur = (*cur).prev;
                }
                Some(cur)
            }
        }
    }

    /// Detach `node` from the chain, free it, and hand back its value.
    ///
    /// # Safety
    /// `node` must be a live node belonging to this list.
    unsafe fn unlink(&mut self, node: *mut Node<T>) -> T {
        // Reclaim ownership of the allocation. When `boxed` goes out of scope
        // at the end of this function the memory is freed — but we move
        // `value` out first, so only the empty shell is dropped.
        let boxed = unsafe { Box::from_raw(node) };
        let Node { value, prev, next } = *boxed;

        // Splice neighbours around the hole. SAFETY: prev/next, if non-null,
        // are live nodes of this list by the list invariants.
        unsafe {
            if prev.is_null() {
                self.head = next;
            } else {
                (*prev).next = next;
            }
            if next.is_null() {
                self.tail = prev;
            } else {
                (*next).prev = prev;
            }
        }
        self.len -= 1;
        value
    }
}

/// The destructor. Rust calls this automatically when a `LinkedList` goes
/// out of scope; we walk the chain and free every node.
impl<T> Drop for LinkedList<T> {
    fn drop(&mut self) {
        while self.pop_front().is_some() {}
    }
}

impl<T> Default for LinkedList<T> {
    fn default() -> Self {
        Self::new()
    }
}

// ----- standard trait impls -------------------------------------------------
//
// `#[derive]` can't be used on a struct of raw pointers (it would compare
// or copy the pointers, not the elements), so these are spelled out. They
// go through the safe iterator API, so no new `unsafe` here.

impl<T: Clone> Clone for LinkedList<T> {
    fn clone(&self) -> Self {
        let mut out = LinkedList::new();
        for item in self {
            out.push_back(item.clone());
        }
        out
    }
}

impl<T: PartialEq> PartialEq for LinkedList<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl<T: Eq> Eq for LinkedList<T> {}

impl<T: std::fmt::Debug> std::fmt::Debug for LinkedList<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<T> FromIterator<T> for LinkedList<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut out = LinkedList::new();
        for item in iter {
            out.push_back(item);
        }
        out
    }
}

// ----- iterators -----------------------------------------------------------

/// Shared-borrow iterator. The `PhantomData<&'a T>` ties the iterator's
/// lifetime to the list it came from, so the compiler will refuse to let the
/// list be mutated or dropped while an `Iter` is alive.
pub struct Iter<'a, T> {
    cur: *mut Node<T>,
    _marker: std::marker::PhantomData<&'a T>,
}

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<&'a T> {
        if self.cur.is_null() {
            return None;
        }
        // SAFETY: `cur` is a live node and the list is borrowed for `'a`.
        unsafe {
            let node = &*self.cur;
            self.cur = node.next;
            Some(&node.value)
        }
    }
}

/// Exclusive-borrow iterator.
pub struct IterMut<'a, T> {
    cur: *mut Node<T>,
    _marker: std::marker::PhantomData<&'a mut T>,
}

impl<'a, T> Iterator for IterMut<'a, T> {
    type Item = &'a mut T;

    fn next(&mut self) -> Option<&'a mut T> {
        if self.cur.is_null() {
            return None;
        }
        // SAFETY: `cur` is a live node and the list is exclusively borrowed
        // for `'a`. Each node is yielded exactly once, so no two `&mut`
        // returned by this iterator alias.
        unsafe {
            let node = &mut *self.cur;
            self.cur = node.next;
            Some(&mut node.value)
        }
    }
}

impl<'a, T> IntoIterator for &'a LinkedList<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;
    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut LinkedList<T> {
    type Item = &'a mut T;
    type IntoIter = IterMut<'a, T>;
    fn into_iter(self) -> IterMut<'a, T> {
        self.iter_mut()
    }
}

// A raw pointer is neither Send nor Sync by default, which would make the
// list unusable across threads even though it's perfectly fine to move it.
// We own every node outright, so the list is exactly as thread-safe as a
// `Vec<T>` would be.
unsafe impl<T: Send> Send for LinkedList<T> {}
unsafe impl<T: Sync> Sync for LinkedList<T> {}

// ----- tests ---------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_and_iterate() {
        let mut list = LinkedList::new();
        list.push_back(2);
        list.push_back(3);
        list.push_front(1);
        assert_eq!(list.len(), 3);
        assert_eq!(list.iter().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
    }

    #[test]
    fn pops_from_both_ends() {
        let mut list = LinkedList::new();
        for i in 0..5 {
            list.push_back(i);
        }
        assert_eq!(list.pop_front(), Some(0));
        assert_eq!(list.pop_back(), Some(4));
        assert_eq!(list.iter().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(list.pop_back(), Some(3));
        assert_eq!(list.pop_back(), Some(2));
        assert_eq!(list.pop_back(), Some(1));
        assert_eq!(list.pop_back(), None);
        assert!(list.is_empty());
        // pushing after draining must still work (head/tail were reset)
        list.push_back(9);
        assert_eq!(list.get(0), Some(&9));
    }

    #[test]
    fn remove_by_index_middle_front_back() {
        let mut list = LinkedList::new();
        for i in 0..5 {
            list.push_back(i);
        }
        assert_eq!(list.remove(2), Some(2));
        assert_eq!(list.remove(0), Some(0));
        assert_eq!(list.remove(2), Some(4)); // was the tail
        assert_eq!(list.remove(7), None);
        assert_eq!(list.iter().copied().collect::<Vec<_>>(), vec![1, 3]);
    }

    #[test]
    fn insert_at_positions() {
        let mut list = LinkedList::new();
        assert_eq!(list.insert(1, 0), Err(0)); // out of range on empty list
        assert_eq!(list.insert(0, 2), Ok(())); // [2]
        assert_eq!(list.insert(0, 0), Ok(())); // [0, 2]
        assert_eq!(list.insert(2, 3), Ok(())); // [0, 2, 3]  (at back)
        assert_eq!(list.insert(1, 1), Ok(())); // [0, 1, 2, 3] (middle)
        assert_eq!(list.iter().copied().collect::<Vec<_>>(), vec![0, 1, 2, 3]);
        assert_eq!(list.len(), 4);
        // backwards traversal must also be intact after a middle insert
        assert_eq!(list.pop_back(), Some(3));
        assert_eq!(list.pop_back(), Some(2));
        assert_eq!(list.pop_back(), Some(1));
        assert_eq!(list.pop_back(), Some(0));
        assert_eq!(list.pop_back(), None);
    }

    #[test]
    fn remove_where_and_get_mut() {
        let mut list = LinkedList::new();
        list.push_back("a".to_string());
        list.push_back("b".to_string());
        list.push_back("c".to_string());
        assert_eq!(list.remove_where(|s| s == "b"), Some("b".to_string()));
        assert_eq!(list.remove_where(|s| s == "zzz"), None);
        list.get_mut(1).unwrap().push('!');
        assert_eq!(list.get(1).map(String::as_str), Some("c!"));
    }

    #[test]
    fn clone_eq_debug_collect() {
        let a: LinkedList<i32> = (1..=3).collect();
        let b = a.clone();
        assert_eq!(a, b);
        assert_eq!(format!("{a:?}"), "[1, 2, 3]");
        let mut c = b.clone();
        c.push_back(4);
        assert_ne!(a, c);
    }

    #[test]
    fn drop_runs_element_destructors() {
        use std::rc::Rc;
        let probe = Rc::new(());
        {
            let mut list = LinkedList::new();
            for _ in 0..10 {
                list.push_back(Rc::clone(&probe));
            }
            assert_eq!(Rc::strong_count(&probe), 11);
        }
        // every node was freed and each Rc inside it dropped
        assert_eq!(Rc::strong_count(&probe), 1);
    }
}
