//! A user's wall: an ordered collection of `WallPost`s.
//!
//! Stored newest-first by creation time. Posts are addressed by `PostId`
//! rather than position because the UI can show them in several orders.

use std::fmt;
use std::iter::Peekable;

use crate::linked_list;
use crate::list::List;
use crate::sort::merge_sort;
use crate::time;
use crate::wall_post::{counted_header, next_line, ParseError, PostId, WallPost};

/// The orders a wall can be viewed in. This is the "Comparator object"
/// style from the assignment: one type, several orderings, chosen at
/// runtime. `is_before` is what gets handed to the sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallOrder {
    /// Most recently *created* first.
    ByPostTime,
    /// Most recent *activity* (creation or newest comment) first.
    ByActivity,
}

impl WallOrder {
    pub const ALL: [WallOrder; 2] = [WallOrder::ByPostTime, WallOrder::ByActivity];

    pub fn is_before(self, a: &WallPost, b: &WallPost) -> bool {
        match self {
            WallOrder::ByPostTime => a.timestamp() > b.timestamp(),
            WallOrder::ByActivity => a.last_activity() > b.last_activity(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WallOrder::ByPostTime => "newest posts first",
            WallOrder::ByActivity => "most recent activity first",
        }
    }
}

#[derive(Default)]
pub struct Wall {
    posts: List<WallPost>,
    next_id: PostId,
}

impl Wall {
    pub fn new() -> Self {
        Wall {
            posts: List::new(),
            next_id: 1,
        }
    }

    pub fn len(&self) -> usize {
        self.posts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.posts.is_empty()
    }

    /// Add a post, assigning it a fresh id (returned). Inserted by
    /// timestamp so the stored order is always newest-first even when a
    /// post is back-dated (as the seeder does).
    pub fn add_post(&mut self, mut post: WallPost) -> PostId {
        let id = self.next_id;
        self.next_id += 1;
        post.set_id(id);
        let pos = self
            .posts
            .iter()
            .position(|p| p.timestamp() <= post.timestamp())
            .unwrap_or(self.posts.len());
        self.posts
            .insert(pos, post)
            .unwrap_or_else(|_| unreachable!("pos <= len by construction"));
        id
    }

    pub fn remove_post(&mut self, id: PostId) -> Option<WallPost> {
        let pos = self.posts.iter().position(|p| p.id() == id)?;
        self.posts.remove(pos)
    }

    pub fn post(&self, id: PostId) -> Option<&WallPost> {
        self.posts.iter().find(|p| p.id() == id)
    }

    pub fn post_mut(&mut self, id: PostId) -> Option<&mut WallPost> {
        self.posts.iter_mut().find(|p| p.id() == id)
    }

    /// Iterate in stored (newest-first) order.
    pub fn iter(&self) -> linked_list::Iter<'_, WallPost> {
        self.posts.iter()
    }

    pub(crate) fn iter_mut(&mut self) -> linked_list::IterMut<'_, WallPost> {
        self.posts.iter_mut()
    }

    /// A view of the posts in the requested order. Borrows rather than
    /// clones; the returned list is just a sorted set of references.
    pub fn sorted(&self, order: WallOrder) -> List<&WallPost> {
        let refs: List<&WallPost> = self.posts.iter().collect();
        merge_sort(refs, &|a: &&WallPost, b: &&WallPost| order.is_before(a, b))
    }

    // --- (de)serialisation -------------------------------------------------

    /// `POSTS <count>` followed by each post (see `WallPost`).
    pub fn to_formatted_string(&self) -> String {
        let mut out = format!("POSTS {}\n", self.posts.len());
        for post in &self.posts {
            out.push_str(&post.to_formatted_string());
        }
        out
    }

    pub fn from_formatted_string(s: &str, owner: &str) -> Result<Self, ParseError> {
        Self::parse(&mut s.lines().peekable(), owner)
    }

    pub(crate) fn parse<'a>(
        lines: &mut Peekable<impl Iterator<Item = &'a str>>,
        owner: &str,
    ) -> Result<Self, ParseError> {
        let count = counted_header(next_line(lines, "POSTS header")?, "POSTS")?;

        let mut wall = Wall::new();
        let mut legacy = List::new();
        for _ in 0..count {
            let post = WallPost::parse(lines, owner)?;
            if post.id() == 0 {
                legacy.push_back(post); // pre-HW8 post, no id or time
            } else {
                wall.next_id = wall.next_id.max(post.id() + 1);
                // push_back keeps the file's order; add_post would re-sort.
                wall.posts.push_back(post);
            }
        }

        // Legacy posts were stored newest-first without timestamps. Give
        // them synthetic, descending times so their order survives.
        let base = time::now();
        for (i, mut post) in legacy.iter().cloned().enumerate() {
            post = WallPost::at(post.author(), post.owner(), post.text(), base - i as u64);
            wall.add_post(post);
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

/// Compact listing, newest first, headers only.
impl fmt::Display for Wall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.posts.is_empty() {
            return writeln!(f, "  (no posts yet)");
        }
        for (i, post) in self.posts.iter().enumerate() {
            writeln!(f, "  {:>3}. {post}: {}", i + 1, post.text())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wall_post::Comment;

    fn sample() -> Wall {
        let mut w = Wall::new();
        w.add_post(WallPost::at("me", "me", "first", 100));
        w.add_post(WallPost::at("me", "me", "third", 300));
        w.add_post(WallPost::at("me", "me", "second", 200));
        w
    }

    fn texts<'a>(posts: &List<&'a WallPost>) -> Vec<&'a str> {
        posts.iter().map(|p| p.text()).collect()
    }

    #[test]
    fn stored_newest_first_with_unique_ids() {
        let w = sample();
        let order: Vec<_> = w.iter().map(|p| p.text()).collect();
        assert_eq!(order, ["third", "second", "first"]);
        let ids: Vec<_> = w.iter().map(|p| p.id()).collect();
        assert_eq!(ids, [2, 3, 1]);
    }

    #[test]
    fn sort_orders() {
        let mut w = sample();
        // comment on the oldest post, making it the most active
        let first_id = w.iter().find(|p| p.text() == "first").unwrap().id();
        w.post_mut(first_id).unwrap().add_comment(Comment::at("x", "!", 999));

        let by_time = w.sorted(WallOrder::ByPostTime);
        assert_eq!(texts(&by_time), ["third", "second", "first"]);
        let by_activity = w.sorted(WallOrder::ByActivity);
        assert_eq!(texts(&by_activity), ["first", "third", "second"]);
    }

    #[test]
    fn remove_by_id() {
        let mut w = sample();
        assert_eq!(w.remove_post(3).unwrap().text(), "second");
        assert!(w.remove_post(3).is_none());
        assert_eq!(w.len(), 2);
        // ids are never reused
        assert_eq!(w.add_post(WallPost::at("me", "me", "fourth", 400)), 4);
    }

    #[test]
    fn round_trips_preserving_ids_and_comments() {
        let mut w = sample();
        w.post_mut(1).unwrap().add_comment(Comment::at("bob", "nice", 150));
        let s = w.to_formatted_string();
        let back = Wall::from_formatted_string(&s, "me").unwrap();
        assert_eq!(back.to_formatted_string(), s);
        assert_eq!(back.post(1).unwrap().comment_count(), 1);
        // next id continues after the max loaded id
        let mut back = back;
        assert_eq!(back.add_post(WallPost::at("me", "me", "new", 500)), 4);
    }

    #[test]
    fn loads_legacy_wall() {
        let legacy = "POSTS 2\nme\nnewer\nme\nolder\n";
        let w = Wall::from_formatted_string(legacy, "me").unwrap();
        let order: Vec<_> = w.iter().map(|p| p.text()).collect();
        assert_eq!(order, ["newer", "older"]);
        assert!(w.iter().all(|p| p.id() > 0 && p.owner() == "me"));
    }

    #[test]
    fn empty_round_trip() {
        let w = Wall::from_formatted_string("POSTS 0\n", "x").unwrap();
        assert!(w.is_empty());
    }
}
