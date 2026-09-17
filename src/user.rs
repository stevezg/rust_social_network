//! A single account: identity, credentials, profile, wall, and the two bags
//! that make up the social graph — friends and pending requests.
//!
//! Identity is the **username**: unique, chosen at sign-up, never changed,
//! and the key `UserList` indexes by. The real `name` is display-only and
//! may be shared by several people. Every reference to another user in
//! this struct (friends, requests, post authors) is a username.
//!
//! Friends are stored by username, so this is an adjacency list over an
//! undirected graph. `User` alone can't keep the graph symmetric — that
//! takes access to both endpoints — so the methods here are one-sided
//! primitives; `UserList` composes them into the symmetric operations.

use std::fmt;
use std::iter::Peekable;

use crate::bag::Bag;
use crate::linked_list;
use crate::password;
use crate::wall::Wall;
use crate::wall_post::{next_line, ParseError, PostId, WallPost};

pub struct User {
    username: String,
    name: String,
    /// `salt:sha1hex` — see `password.rs`. Never the password itself.
    password_hash: String,
    /// The "one more item of your choice".
    university: String,
    wall: Wall,
    /// Usernames of confirmed friends. Undirected: if A lists B, B lists A.
    friends: Bag<String>,
    /// Usernames of people who have asked to be friends and are awaiting an
    /// answer. Directed: only the recipient holds the request.
    pending_requests: Bag<String>,
}

impl User {
    /// Create an account. The password is hashed immediately and the
    /// plaintext is dropped.
    pub fn new(
        username: impl Into<String>,
        name: impl Into<String>,
        password: &str,
        university: impl Into<String>,
    ) -> Self {
        User {
            username: normalize_username(&username.into()),
            name: clean(name.into()),
            password_hash: password::hash(password),
            university: clean(university.into()),
            wall: Wall::new(),
            friends: Bag::new(),
            pending_requests: Bag::new(),
        }
    }

    // --- accessors -------------------------------------------------------

    /// The primary key. Deliberately no setter.
    pub fn username(&self) -> &str {
        &self.username
    }

    /// Display name. Not unique.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = clean(name.into());
    }

    pub fn university(&self) -> &str {
        &self.university
    }

    pub fn set_university(&mut self, university: impl Into<String>) {
        self.university = clean(university.into());
    }

    pub fn set_password(&mut self, password: &str) {
        self.password_hash = password::hash(password);
    }

    /// Hash the attempt and compare. The plaintext is never stored, so
    /// this is the only question about a password we can answer.
    pub fn check_password(&self, attempt: &str) -> bool {
        password::verify(&self.password_hash, attempt)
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
        let post = WallPost::new(self.username.clone(), self.username.clone(), text);
        self.wall.add_post(post)
    }

    // --- friends -----------------------------------------------------------
    //
    // One-sided primitives (see module docs). `UserList` composes them into
    // symmetric operations and is what the UI should use; they are public
    // so bulk construction (the seeder) can wire up a graph cheaply.

    pub fn friends(&self) -> linked_list::Iter<'_, String> {
        self.friends.iter()
    }

    pub fn friend_count(&self) -> usize {
        self.friends.len()
    }

    pub fn is_friend(&self, username: &str) -> bool {
        self.friends.any(|f| f == username)
    }

    /// Record `username` as a friend. Idempotent. One-sided — see above.
    pub fn add_friend(&mut self, username: &str) {
        if !self.is_friend(username) {
            self.friends.add(username.to_string());
        }
    }

    /// Forget `username` as a friend. Returns whether they were one.
    pub(crate) fn remove_friend(&mut self, username: &str) -> bool {
        self.friends.remove_where(|f| f == username).is_some()
    }

    // --- pending friend requests -----------------------------------------

    pub fn pending_requests(&self) -> linked_list::Iter<'_, String> {
        self.pending_requests.iter()
    }

    pub fn pending_count(&self) -> usize {
        self.pending_requests.len()
    }

    pub fn has_request_from(&self, username: &str) -> bool {
        self.pending_requests.any(|r| r == username)
    }

    /// Record an incoming request from `username`. Idempotent.
    pub fn add_request(&mut self, username: &str) {
        if !self.has_request_from(username) {
            self.pending_requests.add(username.to_string());
        }
    }

    /// Drop the request from `username`. Returns whether there was one.
    pub(crate) fn remove_request(&mut self, username: &str) -> bool {
        self.pending_requests.remove_where(|r| r == username).is_some()
    }

    // --- (de)serialisation -----------------------------------------------

    /// Format (version 2, introduced with usernames):
    /// ```text
    /// USER v2
    /// <username>
    /// <name>
    /// <salt>:<sha1 hex>
    /// <university>
    /// FRIENDS <n>   / <username> ×n
    /// REQUESTS <n>  / <username> ×n
    /// <wall, see Wall::to_formatted_string>
    /// ```
    ///
    /// Files written before usernames existed (`USER` header, plaintext
    /// password, everyone referred to by real name) are upgraded on load:
    /// see `upgrade_legacy`.
    pub fn to_formatted_string(&self) -> String {
        let mut out = format!(
            "USER v2\n{}\n{}\n{}\n{}\n",
            self.username, self.name, self.password_hash, self.university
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
        let header = next_line(lines, "USER header")?.trim();
        let legacy = match header {
            "USER v2" => false,
            "USER" => true,
            other => return Err(ParseError(format!("expected USER header, got {other:?}"))),
        };

        let username = if legacy {
            String::new() // derived from the name below
        } else {
            next_line(lines, "username")?.to_string()
        };
        let name = next_line(lines, "name")?.to_string();
        let password_field = next_line(lines, "password")?.to_string();
        let university = next_line(lines, "university")?.to_string();
        let friends = read_names(lines, "FRIENDS")?;
        let pending_requests = read_names(lines, "REQUESTS")?;

        let mut user = User {
            username,
            name,
            password_hash: password_field,
            university,
            wall: Wall::new(), // filled in below; the owner name differs by version
            friends,
            pending_requests,
        };

        if legacy {
            user.username = legacy_username(&user.name);
            user.wall = Wall::parse(lines, &user.username)?;
            user.upgrade_legacy();
        } else {
            user.wall = Wall::parse(lines, &user.username)?;
        }
        Ok(user)
    }

    /// Bring a pre-username record up to date:
    /// * the plaintext password becomes a salted hash;
    /// * every real-name reference (friends, requests, post authors and
    ///   owners, commenters) becomes the username that `legacy_username`
    ///   derives from that name — the same derivation the referenced user's
    ///   own record goes through, so the references still line up.
    fn upgrade_legacy(&mut self) {
        if !password::looks_hashed(&self.password_hash) {
            let plaintext = std::mem::take(&mut self.password_hash);
            self.password_hash = password::hash(&plaintext);
        }
        let map = |bag: &mut Bag<String>| {
            for n in bag.iter_mut() {
                *n = legacy_username(n);
            }
        };
        map(&mut self.friends);
        map(&mut self.pending_requests);
        for post in self.wall.iter_mut() {
            post.rename_all(&legacy_username);
        }
    }
}

/// Usernames are stored lowercase with no whitespace, so "Steve" and
/// "steve" can't both exist and a stray trailing space can't lock someone
/// out.
pub fn normalize_username(raw: &str) -> String {
    raw.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join("")
}

/// Is `s` an acceptable username? Letters, digits, `.`, `_`, `-`; 1–32
/// chars. Mostly so the file format and the `@handle` display stay tidy.
pub fn valid_username(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Deterministic username for a pre-username record: "Tommy Trojan" →
/// "tommy.trojan". Real names were unique back then, so this is injective
/// over any legacy file.
pub fn legacy_username(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for word in name.split_whitespace() {
        if !out.is_empty() {
            out.push('.');
        }
        out.extend(
            word.chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'))
                .flat_map(char::to_lowercase),
        );
    }
    if out.is_empty() { "user".to_string() } else { out }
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

/// Profile card. The password is not shown — there is nothing to show;
/// only its hash exists, and we don't print that either.
impl fmt::Display for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Username:   @{}", self.username)?;
        writeln!(f, "Name:       {}", self.name)?;
        writeln!(f, "University: {}", self.university)?;
        writeln!(f, "Friends:    {}", join(&self.friends))?;
        writeln!(f, "Requests:   {}", join(&self.pending_requests))?;
        writeln!(f, "Wall:       {} post(s)", self.wall.len())
    }
}

fn join(names: &Bag<String>) -> String {
    if names.is_empty() {
        return "(none)".to_string();
    }
    names.iter().map(|n| format!("@{n}")).collect::<Vec<_>>().join(", ")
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
    fn round_trips_without_leaking_password() {
        let mut u = User::new("alice", "Alice Adler", "hunter2", "USC");
        u.add_post("hello");
        u.add_post("world");
        u.add_friend("bob");
        u.add_request("dave");
        let s = u.to_formatted_string();
        assert!(!s.contains("hunter2"), "plaintext password in file:\n{s}");
        assert!(!u.to_string().contains("hunter2"));

        let back = User::from_formatted_string(&s).unwrap();
        assert_eq!(back.to_formatted_string(), s);
        assert_eq!(back.username(), "alice");
        assert_eq!(back.name(), "Alice Adler");
        assert!(back.check_password("hunter2"));
        assert!(!back.check_password("nope"));
        assert!(back.is_friend("bob"));
        assert!(back.has_request_from("dave"));
        let newest = back.wall().iter().next().unwrap();
        assert_eq!((newest.text(), newest.author(), newest.owner()), ("world", "alice", "alice"));
    }

    #[test]
    fn usernames_are_normalized_and_validated() {
        assert_eq!(User::new("  Steve ", "S", "p", "u").username(), "steve");
        assert_eq!(normalize_username("Tommy Trojan"), "tommytrojan");
        assert!(valid_username("tommy.trojan_99"));
        assert!(!valid_username(""));
        assert!(!valid_username("has space"));
        assert!(!valid_username("émile"));
    }

    #[test]
    fn upgrades_hw8_file() {
        // Real-name identities, plaintext password, name-keyed references.
        let old = "USER\nTommy Trojan\npw\nUSC\nFRIENDS 1\nAlice Adler\nREQUESTS 1\nBob Brooks\n\
                   POSTS 1\nPOST 1 1000\nAlice Adler\nTommy Trojan\nhi tommy\nCOMMENTS 1\nTommy Trojan\n1001\nhi!\n";
        let u = User::from_formatted_string(old).unwrap();
        assert_eq!(u.username(), "tommy.trojan");
        assert_eq!(u.name(), "Tommy Trojan");
        assert!(u.check_password("pw"));
        assert!(u.is_friend("alice.adler"));
        assert!(u.has_request_from("bob.brooks"));
        let post = u.wall().iter().next().unwrap();
        assert_eq!((post.author(), post.owner()), ("alice.adler", "tommy.trojan"));
        assert_eq!(post.comments().next().unwrap().author(), "tommy.trojan");
        // and it re-serialises in the new format
        assert!(u.to_formatted_string().starts_with("USER v2\ntommy.trojan\n"));
    }

    #[test]
    fn upgrades_hw3_file() {
        let old = "USER\nsteve\nsecret\nUSC\nPOSTS 1\nsteve\nhello\n";
        let u = User::from_formatted_string(old).unwrap();
        assert_eq!(u.username(), "steve");
        assert!(u.check_password("secret"));
        assert_eq!(u.wall().iter().next().unwrap().owner(), "steve");
    }

    #[test]
    fn friend_primitives_are_idempotent() {
        let mut u = User::new("a", "A", "p", "u");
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
    fn rejects_bad_header() {
        assert!(User::from_formatted_string("NOPE\nx\ny\nz\n").is_err());
        assert!(User::from_formatted_string("USER v2\nx\nX\nh\nz\nFRIENDS zz\n").is_err());
    }
}
