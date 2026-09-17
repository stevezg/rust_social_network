//! A single account: credentials, a profile field, and a wall.

use std::fmt;

use crate::wall::Wall;
use crate::wall_post::{next_line, ParseError, WallPost};

pub struct User {
    name: String,
    password: String,
    /// The "one more item of your choice".
    university: String,
    wall: Wall,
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

    // --- wall operations -------------------------------------------------

    /// Post on your own wall (nobody can post on anyone else's yet).
    pub fn add_post(&mut self, text: impl Into<String>) {
        let post = WallPost::new(self.name.clone(), text);
        self.wall.add_post(post);
    }

    pub fn delete_post(&mut self, index: usize) -> Option<WallPost> {
        self.wall.remove_post(index)
    }

    // --- (de)serialisation -----------------------------------------------

    /// Format:
    /// ```text
    /// USER
    /// <name>
    /// <password>
    /// <university>
    /// <wall, see Wall::to_formatted_string>
    /// ```
    pub fn to_formatted_string(&self) -> String {
        format!(
            "USER\n{}\n{}\n{}\n{}",
            self.name,
            self.password,
            self.university,
            self.wall.to_formatted_string()
        )
    }

    pub fn from_formatted_string(s: &str) -> Result<Self, ParseError> {
        Self::parse(&mut s.lines())
    }

    pub(crate) fn parse<'a>(
        lines: &mut impl Iterator<Item = &'a str>,
    ) -> Result<Self, ParseError> {
        let header = next_line(lines, "USER header")?;
        if header.trim() != "USER" {
            return Err(ParseError(format!("expected USER, got {header:?}")));
        }
        let name = next_line(lines, "user name")?;
        let password = next_line(lines, "password")?;
        let university = next_line(lines, "university")?;
        let wall = Wall::parse(lines)?;
        Ok(User {
            name: name.to_string(),
            password: password.to_string(),
            university: university.to_string(),
            wall,
        })
    }
}

/// "All of the user's information in a nice format" — including the
/// password, as the assignment (regrettably) asks for at this stage.
impl fmt::Display for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Name:       {}", self.name)?;
        writeln!(f, "Password:   {}", self.password)?;
        writeln!(f, "University: {}", self.university)?;
        writeln!(f, "Wall ({} posts):", self.wall.len())?;
        write!(f, "{}", self.wall)
    }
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
        let s = u.to_formatted_string();
        let back = User::from_formatted_string(&s).unwrap();
        assert_eq!(back.to_formatted_string(), s);
        assert_eq!(back.name(), "alice");
        assert!(back.check_password("hunter2"));
        assert!(!back.check_password("nope"));
        assert_eq!(back.wall().post(0).unwrap().text(), "world");
    }

    #[test]
    fn rejects_bad_header() {
        assert!(User::from_formatted_string("NOPE\nx\ny\nz\nPOSTS 0\n").is_err());
    }
}
