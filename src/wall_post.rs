//! A single post on a user's wall.

use std::fmt;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallPost {
    /// What the post says. Kept to a single line so the file format stays
    /// trivially line-oriented.
    text: String,
    /// Who wrote it. Right now this is always the wall's owner, but the
    /// assignment hints that that will change.
    author: String,
}

impl WallPost {
    pub fn new(author: impl Into<String>, text: impl Into<String>) -> Self {
        WallPost {
            text: sanitize(text.into()),
            author: sanitize(author.into()),
        }
    }

    // --- accessors ("functions to read and change the private fields") ---

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn author(&self) -> &str {
        &self.author
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = sanitize(text.into());
    }

    pub fn set_author(&mut self, author: impl Into<String>) {
        self.author = sanitize(author.into());
    }

    // --- (de)serialisation -------------------------------------------------

    /// Two lines: author, then text.
    pub fn to_formatted_string(&self) -> String {
        format!("{}\n{}\n", self.author, self.text)
    }

    pub fn from_formatted_string(s: &str) -> Result<Self, ParseError> {
        Self::parse(&mut s.lines())
    }

    /// Consume exactly one post's worth of lines from `lines`. Used by
    /// `Wall` so a whole file can be parsed in a single pass.
    pub(crate) fn parse<'a>(
        lines: &mut impl Iterator<Item = &'a str>,
    ) -> Result<Self, ParseError> {
        let author = next_line(lines, "post author")?;
        let text = next_line(lines, "post text")?;
        Ok(WallPost::new(author, text))
    }
}

/// "Return the entire wall post as a string in a nicely formatted way."
/// Implementing `Display` is the Rust idiom for that: it gives us
/// `to_string()` for free and lets `println!("{post}")` work.
impl fmt::Display for WallPost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.author, self.text)
    }
}

/// Newlines would break the one-field-per-line file format, so squash them.
fn sanitize(s: String) -> String {
    if s.contains(['\n', '\r']) {
        s.replace(['\n', '\r'], " ")
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let post = WallPost::new("alice", "hello world");
        let s = post.to_formatted_string();
        assert_eq!(WallPost::from_formatted_string(&s).unwrap(), post);
    }

    #[test]
    fn display_is_readable() {
        assert_eq!(WallPost::new("bob", "hi").to_string(), "[bob] hi");
    }

    #[test]
    fn strips_newlines() {
        assert_eq!(WallPost::new("a", "x\ny").text(), "x y");
    }
}
