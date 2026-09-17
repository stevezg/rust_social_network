//! A single account: credentials, a profile field, a wall, and the two
//! bags that make up the social graph — friends and pending requests.
//!
//! Friends are stored by *name* (the primary key in `UserList`), so this is
//! an adjacency list over an undirected graph. `User` alone can't keep the
//! graph symmetric — that takes access to both endpoints — so the methods
//! here are deliberately one-sided primitives; `UserList` composes them into
//! the symmetric operations.

use std::fmt;
use std::iter::Peekable;

use crate::bag::Bag;
use crate::linked_list;
use crate::wall::Wall;
use crate::wall_post::{next_line, ParseError, PostId, WallPost};

pub struct User {
    name: String,
    password: String,
    /// The "one more item of your choice".
    university: String,
    wall: Wall,
    /// Names of confirmed friends. Undirected: if A lists B, B lists A.
    friends: Bag<String>,
    /// Names of users who have asked to be friends and are awaiting an
    /// answer. Directed: only the recipient holds the request.
    pending_requests: Bag<String>,
}

impl User {
    pub fn new(
        name: impl Into<String>,
        password: impl Into<String>,
        university: impl Into<String>,
    ) -> Self {
        User {
            name: clean(name.into()),
            password: clean(password.into()),
            university: clean(university.into()),
            wall: Wall::new(),
            friends: Bag::new(),
            pending_requests: Bag::new(),
        }
    }

    // --- accessors -------------------------------------------------------

    /// The name is the primary key in `UserList`, so there is deliberately
    /// no `set_name`.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn university(&self) -> &str {
        &self.university
    }

    pub fn set_university(&mut self, university: impl Into<String>) {
        self.university = clean(university.into());
    }

    pub fn set_password(&mut self, password: impl Into<String>) {
        self.password = clean(password.into());
    }

    /// Never hand the password out; just answer yes/no.
    pub fn check_password(&self, attempt: &str) -> bool {
        self.password == attempt
    }

    pub fn wall(&self) -> &Wall {
        &self.wall
    }

    /// Direct, unchecked access to the wall. The permission rules (who may
    /// post or delete what) live in `UserList`, which is what the UI goes
    /// through; this is for bulk construction such as the seeder.
    pub fn wall_mut(&mut self) -> &mut Wall {
        &mut self.wall
    }

    /// Post on your own wall.
    pub fn add_post(&mut self, text: impl Into<String>) -> PostId {
        let post = WallPost::new(self.name.clone(), self.name.clone(), text);
        self.wall.add_post(post)
    }

    // --- friends -----------------------------------------------------------
    //
    // These are one-sided primitives (see module docs). `UserList` composes
    // them into symmetric operations and is what the UI should use; they are
    // public so that bulk construction (the seeder) can wire up a graph
    // without paying for a lookup per edge.

    pub fn friends(&self) -> linked_list::Iter<'_, String> {
        self.friends.iter()
    }

    pub fn friend_count(&self) -> usize {
        self.friends.len()
    }

    pub fn is_friend(&self, name: &str) -> bool {
        self.friends.any(|f| f == name)
    }

    /// Record `name` as a friend. Idempotent. One-sided — see above.
    pub fn add_friend(&mut self, name: &str) {
        if !self.is_friend(name) {
            self.friends.add(name.to_string());
        }
    }

    /// Forget `name` as a friend. Returns whether they were one.
    pub(crate) fn remove_friend(&mut self, name: &str) -> bool {
        self.friends.remove_where(|f| f == name).is_some()
    }

    // --- pending friend requests -----------------------------------------

    pub fn pending_requests(&self) -> linked_list::Iter<'_, String> {
        self.pending_requests.iter()
    }

    pub fn pending_count(&self) -> usize {
        self.pending_requests.len()
    }

    pub fn has_request_from(&self, name: &str) -> bool {
        self.pending_requests.any(|r| r == name)
    }

    /// Record an incoming request from `name`. Idempotent.
    pub fn add_request(&mut self, name: &str) {
        if !self.has_request_from(name) {
            self.pending_requests.add(name.to_string());
        }
    }

    /// Drop the request from `name`. Returns whether there was one.
    pub(crate) fn remove_request(&mut self, name: &str) -> bool {
        self.pending_requests.remove_where(|r| r == name).is_some()
    }

    // --- (de)serialisation -----------------------------------------------

    /// Format:
    /// ```text
    /// USER
    /// <name>
    /// <password>
    /// <university>
    /// FRIENDS <n>
    /// <friend name> ×n
    /// REQUESTS <n>
    /// <requester name> ×n
    /// <wall, see Wall::to_formatted_string>
    /// ```
    ///
    /// The `FRIENDS` and `REQUESTS` sections were added in HW6; files
    /// written by the HW3 version omit them, and `parse` accepts that.
    pub fn to_formatted_string(&self) -> String {
        let mut out = format!(
            "USER\n{}\n{}\n{}\n",
            self.name, self.password, self.university
        );
        write_names(&mut out, "FRIENDS", &self.friends);
        write_names(&mut out, "REQUESTS", &self.pending_requests);
        out.push_str(&self.wall.to_formatted_string());
        out
    }

    pub fn from_formatted_string(s: &str) -> Result<Self, ParseError> {
        Self::parse(&mut s.lines().peekable())
    }

    pub(crate) fn parse<'a>(
        lines: &mut Peekable<impl Iterator<Item = &'a str>>,
    ) -> Result<Self, ParseError> {
        let header = next_line(lines, "USER header")?;
        if header.trim() != "USER" {
            return Err(ParseError(format!("expected USER, got {header:?}")));
        }
        let name = next_line(lines, "user name")?;
        let password = next_line(lines, "password")?;
        let university = next_line(lines, "university")?;
        let friends = read_names(lines, "FRIENDS")?;
        let pending_requests = read_names(lines, "REQUESTS")?;
        let wall = Wall::parse(lines, name)?;
        Ok(User {
            name: name.to_string(),
            password: password.to_string(),
            university: university.to_string(),
            wall,
            friends,
            pending_requests,
        })
    }
}

/// Append `TAG <n>` followed by one name per line.
fn write_names(out: &mut String, tag: &str, names: &Bag<String>) {
    out.push_str(&format!("{tag} {}\n", names.len()));
    for n in names {
        out.push_str(n);
        out.push('\n');
    }
}

/// Inverse of `write_names`. If the section is absent (an HW3-era file),
/// consumes nothing and returns an empty bag.
fn read_names<'a>(
    lines: &mut Peekable<impl Iterator<Item = &'a str>>,
    tag: &str,
) -> Result<Bag<String>, ParseError> {
    match lines.peek() {
        Some(line) if line.starts_with(tag) => {}
        _ => return Ok(Bag::new()),
    }
    let header = next_line(lines, &format!("{tag} header"))?;
    let count: usize = header
        .strip_prefix(tag)
        .and_then(|rest| rest.trim().parse().ok())
        .ok_or_else(|| ParseError(format!("bad {tag} header: {header:?}")))?;
    let mut bag = Bag::new();
    for _ in 0..count {
        bag.add(next_line(lines, &format!("{tag} entry"))?.to_string());
    }
    Ok(bag)
}

/// "All of the user's information in a nice format" — including the
/// password, as the assignment (regrettably) asks for at this stage.
impl fmt::Display for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Name:       {}", self.name)?;
        writeln!(f, "Password:   {}", self.password)?;
        writeln!(f, "University: {}", self.university)?;
        writeln!(f, "Friends:    {}", join(&self.friends))?;
        writeln!(f, "Requests:   {}", join(&self.pending_requests))?;
        writeln!(f, "Wall ({} posts):", self.wall.len())?;
        write!(f, "{}", self.wall)
    }
}

fn join(names: &Bag<String>) -> String {
    if names.is_empty() {
        return "(none)".to_string();
    }
    let mut out = String::new();
    for (i, n) in names.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(n);
    }
    out
}

/// Fields live one-per-line in the data file, so they can't contain
/// newlines; also trim the whitespace users inevitably type.
fn clean(s: String) -> String {
    s.replace(['\n', '\r'], " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut u = User::new("alice", "hunter2", "USC");
        u.add_post("hello");
        u.add_post("world");
        u.add_friend("bob");
        u.add_friend("carol");
        u.add_request("dave");
        let s = u.to_formatted_string();
        let back = User::from_formatted_string(&s).unwrap();
        assert_eq!(back.to_formatted_string(), s);
        assert_eq!(back.name(), "alice");
        assert!(back.check_password("hunter2"));
        assert!(!back.check_password("nope"));
        assert_eq!(back.wall().post(2).unwrap().text(), "world");
        assert_eq!(back.wall().post(2).unwrap().owner(), "alice");
        assert!(back.is_friend("bob") && back.is_friend("carol"));
        assert!(back.has_request_from("dave"));
        assert_eq!(back.friend_count(), 2);
    }

    #[test]
    fn friend_primitives_are_idempotent() {
        let mut u = User::new("a", "p", "u");
        u.add_friend("b");
        u.add_friend("b");
        assert_eq!(u.friend_count(), 1);
        assert!(u.remove_friend("b"));
        assert!(!u.remove_friend("b"));
        u.add_request("c");
        u.add_request("c");
        assert_eq!(u.pending_count(), 1);
        assert!(u.remove_request("c"));
        assert!(!u.remove_request("c"));
    }

    #[test]
    fn reads_hw3_format_without_friend_sections() {
        let old = "USER\nalice\nhunter2\nUSC\nPOSTS 1\nalice\nhello\n";
        let u = User::from_formatted_string(old).unwrap();
        assert_eq!(u.name(), "alice");
        assert_eq!(u.friend_count(), 0);
        assert_eq!(u.pending_count(), 0);
        assert_eq!(u.wall().iter().next().unwrap().text(), "hello");
    }

    #[test]
    fn rejects_bad_header() {
        assert!(User::from_formatted_string("NOPE\nx\ny\nz\n").is_err());
        assert!(User::from_formatted_string("USER\nx\ny\nz\nFRIENDS zz\n").is_err());
    }
}
