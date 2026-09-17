//! A single post on a user's wall, and the comments hanging off it.

use std::fmt;
use std::iter::Peekable;

use crate::list::List;
use crate::time::{self, Timestamp};

/// Error type shared by all the `from_formatted_string`-style parsers.
/// The assignment says we don't need to handle malformed data yet, but
/// returning a `Result` costs nothing and keeps `main` from ever panicking.
#[derive(Debug)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "parse error: {}", self.0)
    }
}

impl std::error::Error for ParseError {}

/// Pull the next line out of a line iterator, or fail with a message
/// saying what we were hoping to find.
pub(crate) fn next_line<'a>(
    lines: &mut impl Iterator<Item = &'a str>,
    what: &str,
) -> Result<&'a str, ParseError> {
    lines
        .next()
        .ok_or_else(|| ParseError(format!("unexpected end of input, expected {what}")))
}

/// Parse `TAG <n>` and return `n`.
pub(crate) fn counted_header(line: &str, tag: &str) -> Result<usize, ParseError> {
    line.strip_prefix(tag)
        .and_then(|rest| rest.trim().parse().ok())
        .ok_or_else(|| ParseError(format!("bad {tag} header: {line:?}")))
}

/// Newlines would break the one-field-per-line file format, so squash them.
fn sanitize(s: String) -> String {
    if s.contains(['\n', '\r']) {
        s.replace(['\n', '\r'], " ")
    } else {
        s
    }
}

// ---------------------------------------------------------------------------
// Comment
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    author: String,
    timestamp: Timestamp,
    text: String,
}

impl Comment {
    pub fn new(author: impl Into<String>, text: impl Into<String>) -> Self {
        Self::at(author, text, time::now())
    }

    /// Construct with an explicit time (loading from disk, seeding, tests).
    pub fn at(author: impl Into<String>, text: impl Into<String>, timestamp: Timestamp) -> Self {
        Comment {
            author: sanitize(author.into()),
            timestamp,
            text: sanitize(text.into()),
        }
    }

    pub fn author(&self) -> &str {
        &self.author
    }

    pub fn timestamp(&self) -> Timestamp {
        self.timestamp
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn set_author(&mut self, author: impl Into<String>) {
        self.author = sanitize(author.into());
    }

    /// Three lines: author, timestamp, text.
    fn write_to(&self, out: &mut String) {
        out.push_str(&format!("{}\n{}\n{}\n", self.author, self.timestamp, self.text));
    }

    fn parse<'a>(lines: &mut impl Iterator<Item = &'a str>) -> Result<Self, ParseError> {
        let author = next_line(lines, "comment author")?;
        let ts_line = next_line(lines, "comment timestamp")?;
        let timestamp = ts_line
            .trim()
            .parse()
            .map_err(|_| ParseError(format!("bad comment timestamp: {ts_line:?}")))?;
        let text = next_line(lines, "comment text")?;
        Ok(Comment::at(author, text, timestamp))
    }
}

impl fmt::Display for Comment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} · {}: {}", self.author, time::format(self.timestamp), self.text)
    }
}

// ---------------------------------------------------------------------------
// WallPost
// ---------------------------------------------------------------------------

/// Identifies a post within one wall. Assigned by `Wall::add_post`, stable
/// across saves, never reused. The UI shows posts in whatever order the
/// user asked for, so "delete post 3" has to be translated to an id.
pub type PostId = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallPost {
    id: PostId,
    /// Who wrote it.
    author: String,
    /// Whose wall it's on. Equal to `author` for a post on your own wall.
    owner: String,
    /// When it was made.
    timestamp: Timestamp,
    /// What it says. Single line, so the file format stays line-oriented.
    text: String,
    /// Kept sorted oldest → newest; `add_comment` inserts in position.
    comments: List<Comment>,
}

impl WallPost {
    /// A post made right now. The id is a placeholder until the post is
    /// added to a `Wall`.
    pub fn new(author: impl Into<String>, owner: impl Into<String>, text: impl Into<String>) -> Self {
        Self::at(author, owner, text, time::now())
    }

    /// Construct with an explicit time (loading from disk, seeding, tests).
    pub fn at(
        author: impl Into<String>,
        owner: impl Into<String>,
        text: impl Into<String>,
        timestamp: Timestamp,
    ) -> Self {
        WallPost {
            id: 0,
            author: sanitize(author.into()),
            owner: sanitize(owner.into()),
            timestamp,
            text: sanitize(text.into()),
            comments: List::new(),
        }
    }

    // --- accessors -------------------------------------------------------

    pub fn id(&self) -> PostId {
        self.id
    }

    pub(crate) fn set_id(&mut self, id: PostId) {
        self.id = id;
    }

    pub fn author(&self) -> &str {
        &self.author
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn timestamp(&self) -> Timestamp {
        self.timestamp
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = sanitize(text.into());
    }

    /// Rewrite every name in this post through `f`. Used once, when
    /// upgrading a pre-username data file.
    pub(crate) fn rename_all(&mut self, f: &impl Fn(&str) -> String) {
        self.author = f(&self.author);
        self.owner = f(&self.owner);
        for c in &mut self.comments {
            c.set_author(f(&c.author));
        }
    }

    /// When something last happened to this post: its creation, or the
    /// newest comment. Drives the "sort by activity" order.
    pub fn last_activity(&self) -> Timestamp {
        // comments are sorted ascending, so the last one is the newest
        let last = self.comments.len().checked_sub(1);
        last.and_then(|i| self.comments.get(i))
            .map_or(self.timestamp, |c| c.timestamp.max(self.timestamp))
    }

    // --- comments --------------------------------------------------------

    pub fn comments(&self) -> impl Iterator<Item = &Comment> {
        self.comments.iter()
    }

    pub fn comment(&self, index: usize) -> Option<&Comment> {
        self.comments.get(index)
    }

    pub fn comment_count(&self) -> usize {
        self.comments.len()
    }

    /// Insert keeping comments ordered by time (ties go after existing
    /// comments, so same-second comments read in the order they were made).
    pub fn add_comment(&mut self, comment: Comment) {
        let pos = self
            .comments
            .iter()
            .position(|c| c.timestamp > comment.timestamp)
            .unwrap_or(self.comments.len());
        self.comments
            .insert(pos, comment)
            .unwrap_or_else(|_| unreachable!("pos <= len by construction"));
    }

    /// Remove the comment at `index` (in displayed/time order).
    pub fn remove_comment(&mut self, index: usize) -> Option<Comment> {
        self.comments.remove(index)
    }

    // --- (de)serialisation -----------------------------------------------

    /// Format:
    /// ```text
    /// POST <id> <timestamp>
    /// <author>
    /// <owner>
    /// <text>
    /// COMMENTS <n>
    /// <author> / <timestamp> / <text>   ×n, one per line each
    /// ```
    pub fn to_formatted_string(&self) -> String {
        let mut out = format!(
            "POST {} {}\n{}\n{}\n{}\nCOMMENTS {}\n",
            self.id,
            self.timestamp,
            self.author,
            self.owner,
            self.text,
            self.comments.len()
        );
        for c in &self.comments {
            c.write_to(&mut out);
        }
        out
    }

    pub fn from_formatted_string(s: &str) -> Result<Self, ParseError> {
        Self::parse(&mut s.lines().peekable(), "")
    }

    /// Consume one post's worth of lines. `wall_owner` is only needed for
    /// the legacy two-line format (HW3/HW6 files), which had no owner.
    pub(crate) fn parse<'a>(
        lines: &mut Peekable<impl Iterator<Item = &'a str>>,
        wall_owner: &str,
    ) -> Result<Self, ParseError> {
        let is_new_format = lines.peek().is_some_and(|l| l.starts_with("POST "));
        if !is_new_format {
            // Legacy: author, text. No timestamp was recorded; the wall
            // fixes up ordering when it loads these.
            let author = next_line(lines, "post author")?;
            let text = next_line(lines, "post text")?;
            return Ok(WallPost::at(author, wall_owner, text, 0));
        }

        let header = next_line(lines, "POST header")?;
        let mut parts = header["POST ".len()..].split_whitespace();
        let id = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| ParseError(format!("bad post id in {header:?}")))?;
        let timestamp = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| ParseError(format!("bad post timestamp in {header:?}")))?;
        let author = next_line(lines, "post author")?;
        let owner = next_line(lines, "post owner")?;
        let text = next_line(lines, "post text")?;
        let n = counted_header(next_line(lines, "COMMENTS header")?, "COMMENTS")?;

        let mut post = WallPost::at(author, owner, text, timestamp);
        post.id = id;
        for _ in 0..n {
            // push_back, not add_comment: the file is already in order,
            // and this keeps a hand-edited file's order rather than
            // second-guessing it.
            post.comments.push_back(Comment::parse(lines)?);
        }
        Ok(post)
    }
}

/// One-line header. The UI prints text and comments itself so it can
/// indent and number them.
impl fmt::Display for WallPost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.author == self.owner {
            write!(f, "{} · {}", self.author, time::format(self.timestamp))
        } else {
            write!(
                f,
                "{} → {}'s wall · {}",
                self.author,
                self.owner,
                time::format(self.timestamp)
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_with_comments() {
        let mut post = WallPost::at("alice", "bob", "hello world", 1000);
        post.set_id(7);
        post.add_comment(Comment::at("bob", "hi!", 1010));
        post.add_comment(Comment::at("carol", "hey", 1005));
        let s = post.to_formatted_string();
        let back = WallPost::from_formatted_string(&s).unwrap();
        assert_eq!(back, post);
        assert_eq!(back.id(), 7);
        assert_eq!(back.owner(), "bob");
    }

    #[test]
    fn comments_stay_sorted_and_stable() {
        let mut post = WallPost::at("a", "a", "x", 100);
        post.add_comment(Comment::at("b", "second", 200));
        post.add_comment(Comment::at("c", "first", 150));
        post.add_comment(Comment::at("d", "third", 200)); // tie → after "second"
        let texts: Vec<_> = post.comments().map(Comment::text).collect();
        assert_eq!(texts, ["first", "second", "third"]);
        assert_eq!(post.last_activity(), 200);
        post.remove_comment(2);
        post.remove_comment(1);
        post.remove_comment(0);
        assert_eq!(post.last_activity(), 100);
    }

    #[test]
    fn parses_legacy_two_line_format() {
        let p = WallPost::parse(&mut "alice\nhello\n".lines().peekable(), "alice").unwrap();
        assert_eq!(p.author(), "alice");
        assert_eq!(p.owner(), "alice");
        assert_eq!(p.text(), "hello");
        assert_eq!(p.comment_count(), 0);
    }

    #[test]
    fn display() {
        assert_eq!(WallPost::at("a", "a", "x", 0).to_string(), "a · 1970-01-01 00:00");
        assert_eq!(WallPost::at("a", "b", "x", 0).to_string(), "a → b's wall · 1970-01-01 00:00");
    }
}
