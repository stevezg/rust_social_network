//! A hash table with separate chaining — the "Dictionary" ADT.
//!
//! Layout: an array of buckets, each bucket a `LinkedList` of `(key,
//! value)` pairs. To find a key, hash it to pick a bucket, then walk that
//! bucket's (short) list. When the table gets more than 3/4 full we double
//! the bucket count and re-insert everything, so buckets stay short and
//! lookups stay O(1) on average.
//!
//! Hashing reuses `std::hash::Hash`, which is only a contract for "here is
//! how to feed my bytes to a hasher". The hashing *algorithm* is ours:
//! FNV-1a, a few lines long and good enough for a class project. (std's
//! default, SipHash, is slower but resists attackers who craft colliding
//! keys on purpose.)

use std::borrow::Borrow;
use std::hash::{Hash, Hasher};

use crate::linked_list::{self, LinkedList};

const INITIAL_BUCKETS: usize = 16;
/// Grow when `len > buckets * MAX_LOAD_NUM / MAX_LOAD_DEN` (i.e. 0.75).
const MAX_LOAD_NUM: usize = 3;
const MAX_LOAD_DEN: usize = 4;

pub struct HashMap<K, V> {
    buckets: Vec<LinkedList<(K, V)>>,
    len: usize,
}

// ----- the hash function ---------------------------------------------------

/// FNV-1a, 64-bit: for each byte, XOR it in, then multiply by a prime.
struct Fnv1a(u64);

impl Fnv1a {
    fn new() -> Self {
        Fnv1a(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for Fnv1a {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

fn hash_of<Q: Hash + ?Sized>(key: &Q) -> u64 {
    let mut h = Fnv1a::new();
    key.hash(&mut h);
    h.finish()
}

// ----- the map ---------------------------------------------------------------

impl<K: Hash + Eq, V> HashMap<K, V> {
    pub fn new() -> Self {
        HashMap {
            buckets: (0..INITIAL_BUCKETS).map(|_| LinkedList::new()).collect(),
            len: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Which bucket a key lives in. `Q` may be a borrowed form of `K`
    /// (e.g. `str` for `String`) so callers needn't allocate to look up.
    fn bucket_index<Q>(&self, key: &Q) -> usize
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        (hash_of(key) % self.buckets.len() as u64) as usize
    }

    /// Insert or overwrite. Returns the previous value for this key, if any.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        if let Some(slot) = self.get_mut(&key) {
            return Some(std::mem::replace(slot, value));
        }
        if (self.len + 1) * MAX_LOAD_DEN > self.buckets.len() * MAX_LOAD_NUM {
            self.grow();
        }
        let i = self.bucket_index(&key);
        self.buckets[i].push_front((key, value));
        self.len += 1;
        None
    }

    pub fn get<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let i = self.bucket_index(key);
        self.buckets[i]
            .iter()
            .find(|(k, _)| k.borrow() == key)
            .map(|(_, v)| v)
    }

    pub fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let i = self.bucket_index(key);
        self.buckets[i]
            .iter_mut()
            .find(|(k, _)| k.borrow() == key)
            .map(|(_, v)| v)
    }

    pub fn contains_key<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get(key).is_some()
    }

    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let i = self.bucket_index(key);
        let removed = self.buckets[i].remove_where(|(k, _)| k.borrow() == key)?;
        self.len -= 1;
        Some(removed.1)
    }

    /// Double the bucket array and redistribute every entry.
    fn grow(&mut self) {
        let new_count = self.buckets.len() * 2;
        let old = std::mem::replace(
            &mut self.buckets,
            (0..new_count).map(|_| LinkedList::new()).collect(),
        );
        for mut bucket in old {
            while let Some((k, v)) = bucket.pop_front() {
                let i = (hash_of(&k) % new_count as u64) as usize;
                self.buckets[i].push_front((k, v));
            }
        }
    }

    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter {
            buckets: self.buckets.iter(),
            current: None,
        }
    }

    pub fn iter_mut(&mut self) -> IterMut<'_, K, V> {
        IterMut {
            buckets: self.buckets.iter_mut(),
            current: None,
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> Values<'_, K, V> {
        Values { inner: self.iter() }
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.iter_mut().map(|(_, v)| v)
    }
}

/// Only available for `Clone` keys: the key is needed both to insert and
/// for the follow-up lookup that produces the `&mut V`.
impl<K: Hash + Eq + Clone, V> HashMap<K, V> {
    /// Fetch-or-insert — the std "entry API" in miniature. Handy for
    /// counting: `*m.entry_or_insert_with(k, || 0) += 1`.
    pub fn entry_or_insert_with<F: FnOnce() -> V>(&mut self, key: K, default: F) -> &mut V {
        if !self.contains_key(&key) {
            self.insert(key.clone(), default());
        }
        self.get_mut(&key).expect("just inserted")
    }
}

impl<K: Hash + Eq, V> Default for HashMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Hash + Eq, V> FromIterator<(K, V)> for HashMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut m = HashMap::new();
        for (k, v) in iter {
            m.insert(k, v);
        }
        m
    }
}

impl<K: Hash + Eq + std::fmt::Debug, V: std::fmt::Debug> std::fmt::Debug for HashMap<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

// ----- iterators -----------------------------------------------------------
//
// Walk bucket by bucket; within a bucket, walk the list. `current` is the
// in-progress bucket iterator, refilled from `buckets` when it runs dry.

pub struct Iter<'a, K, V> {
    buckets: std::slice::Iter<'a, LinkedList<(K, V)>>,
    current: Option<linked_list::Iter<'a, (K, V)>>,
}

impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((k, v)) = self.current.as_mut().and_then(Iterator::next) {
                return Some((k, v));
            }
            self.current = Some(self.buckets.next()?.iter());
        }
    }
}

/// Just the values. A named type (rather than `impl Iterator`) so other
/// modules can name it in their own signatures.
pub struct Values<'a, K, V> {
    inner: Iter<'a, K, V>,
}

impl<'a, K, V> Iterator for Values<'a, K, V> {
    type Item = &'a V;

    fn next(&mut self) -> Option<&'a V> {
        self.inner.next().map(|(_, v)| v)
    }
}

pub struct IterMut<'a, K, V> {
    buckets: std::slice::IterMut<'a, LinkedList<(K, V)>>,
    current: Option<linked_list::IterMut<'a, (K, V)>>,
}

impl<'a, K, V> Iterator for IterMut<'a, K, V> {
    type Item = (&'a K, &'a mut V);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((k, v)) = self.current.as_mut().and_then(Iterator::next) {
                return Some((&*k, v));
            }
            self.current = Some(self.buckets.next()?.iter_mut());
        }
    }
}

impl<'a, K: Hash + Eq, V> IntoIterator for &'a HashMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_get_overwrite_remove() {
        let mut m = HashMap::new();
        assert_eq!(m.insert("a".to_string(), 1), None);
        assert_eq!(m.insert("b".to_string(), 2), None);
        assert_eq!(m.insert("a".to_string(), 10), Some(1)); // overwrite
        assert_eq!(m.len(), 2);
        assert_eq!(m.get("a"), Some(&10)); // lookup by &str, no allocation
        assert_eq!(m.get("zzz"), None);
        *m.get_mut("b").unwrap() += 40;
        assert_eq!(m.get("b"), Some(&42));
        assert_eq!(m.remove("a"), Some(10));
        assert_eq!(m.remove("a"), None);
        assert!(!m.contains_key("a"));
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn grows_and_keeps_everything() {
        let mut m = HashMap::new();
        for i in 0..10_000u32 {
            m.insert(i, i * i);
        }
        assert_eq!(m.len(), 10_000);
        assert!(m.buckets.len() >= 10_000 * MAX_LOAD_DEN / MAX_LOAD_NUM);
        for i in 0..10_000u32 {
            assert_eq!(m.get(&i), Some(&(i * i)));
        }
        // buckets stay short: no bucket should be wildly overloaded
        let longest = m.buckets.iter().map(LinkedList::len).max().unwrap();
        assert!(longest < 12, "longest bucket was {longest}");
    }

    #[test]
    fn iteration_visits_each_entry_once() {
        let mut m = HashMap::new();
        for i in 0..100 {
            m.insert(i, ());
        }
        let mut seen: Vec<_> = m.keys().copied().collect();
        seen.sort();
        assert_eq!(seen, (0..100).collect::<Vec<_>>());
        for (_, v) in m.iter_mut() {
            *v = ();
        }
    }

    #[test]
    fn entry_or_insert_with_counts() {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for w in ["a", "b", "a", "c", "a"] {
            *counts.entry_or_insert_with(w.to_string(), || 0) += 1;
        }
        assert_eq!(counts.get("a"), Some(&3));
        assert_eq!(counts.get("b"), Some(&1));
    }
}
