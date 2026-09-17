//! A user's wall: an ordered, positional collection of `WallPost`s.
//!
//! A wall *is* a List in the ADT sense — posts have a definite order and the
//! UI refers to them by position ("delete post 3") — so it sits on `List`
//! rather than directly on the linked list.

use std::fmt;

use crate::linked_list;
use crate::list::List;
use crate::wall_post::{next_line, ParseError, WallPost};

#[derive(Default)]
pub struct Wall {
    posts: List<WallPost>,
}

impl Wall {
    pub fn new() -> Self {
        Wall { posts: List::new() }
    }

    pub fn len(&self) -> usize {
        self.posts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.posts.is_empty()
    }

    /// Newest posts go at the front, like a real feed.
    pub fn add_post(&mut self, post: WallPost) {
        self.posts.push_front(post);
    }

    /// Remove the post at `index` (0 = newest). Returns it, or `None` if
    /// there is no such post.
    pub fn remove_post(&mut self, index: usize) -> Option<WallPost> {
        self.posts.remove(index)
    }

    pub fn post(&self, index: usize) -> Option<&WallPost> {
        self.posts.get(index)
    }

    /// Iterate newest to oldest. `&wall` also works directly in a `for`.
    pub fn iter(&self) -> linked_list::Iter<'_, WallPost> {
        self.posts.iter()
    }

    // --- (de)serialisation -------------------------------------------------

    /// Format:
    /// ```text
    /// POSTS <count>
    /// <author>
    /// <text>
    /// ...repeated <count> times, newest first
    /// ```
    pub fn to_formatted_string(&self) -> String {
        let mut out = format!("POSTS {}\n", self.posts.len());
        for post in &self.posts {
            out.push_str(&post.to_formatted_string());
        }
        out
    }

    pub fn from_formatted_string(s: &str) -> Result<Self, ParseError> {
        Self::parse(&mut s.lines())
    }

    pub(crate) fn parse<'a>(
        lines: &mut impl Iterator<Item = &'a str>,
    ) -> Result<Self, ParseError> {
        let header = next_line(lines, "POSTS header")?;
        let count: usize = header
            .strip_prefix("POSTS ")
            .and_then(|n| n.trim().parse().ok())
            .ok_or_else(|| ParseError(format!("bad wall header: {header:?}")))?;

        // The file stores newest-first, and `add_post` pushes to the front,
        // so we'd reverse the order if we used it here. `push_back` keeps
        // the on-disk order intact.
        let mut wall = Wall::new();
        for _ in 0..count {
            wall.posts.push_back(WallPost::parse(lines)?);
        }
        Ok(wall)
    }
}

impl<'a> IntoIterator for &'a Wall {
    type Item = &'a WallPost;
    type IntoIter = linked_list::Iter<'a, WallPost>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Human-readable listing, numbered so the UI can ask "which one?".
impl fmt::Display for Wall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.posts.is_empty() {
            return writeln!(f, "  (no posts yet)");
        }
        for (i, post) in self.posts.iter().enumerate() {
            writeln!(f, "  {:>3}. {}", i + 1, post)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Wall {
        let mut w = Wall::new();
        w.add_post(WallPost::new("me", "first"));
        w.add_post(WallPost::new("me", "second"));
        w.add_post(WallPost::new("me", "third"));
        w
    }

    #[test]
    fn newest_first() {
        let w = sample();
        let texts: Vec<_> = w.iter().map(|p| p.text()).collect();
        assert_eq!(texts, ["third", "second", "first"]);
    }

    #[test]
    fn round_trips_preserving_order() {
        let w = sample();
        let s = w.to_formatted_string();
        let back = Wall::from_formatted_string(&s).unwrap();
        assert_eq!(back.to_formatted_string(), s);
    }

    #[test]
    fn remove_post() {
        let mut w = sample();
        assert_eq!(w.remove_post(1).unwrap().text(), "second");
        assert_eq!(w.len(), 2);
        assert!(w.remove_post(5).is_none());
    }

    #[test]
    fn empty_round_trip() {
        let w = Wall::from_formatted_string("POSTS 0\n").unwrap();
        assert!(w.is_empty());
    }
}
