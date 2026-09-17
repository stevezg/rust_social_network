//! The "database": every user, stored in our linked list, persisted to a
//! plain text file.

use std::fs;
use std::io;
use std::path::Path;

use crate::linked_list::LinkedList;
use crate::user::User;
use crate::wall_post::ParseError;

#[derive(Default)]
pub struct UserList {
    users: LinkedList<User>,
}

/// Everything that can go wrong loading the file: either the OS couldn't
/// read it, or its contents didn't parse.
#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    Parse(ParseError),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "could not read file: {e}"),
            LoadError::Parse(e) => write!(f, "{e}"),
        }
    }
}

impl From<io::Error> for LoadError {
    fn from(e: io::Error) -> Self {
        LoadError::Io(e)
    }
}

impl From<ParseError> for LoadError {
    fn from(e: ParseError) -> Self {
        LoadError::Parse(e)
    }
}

impl UserList {
    pub fn new() -> Self {
        UserList {
            users: LinkedList::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.users.len()
    }

    pub fn is_empty(&self) -> bool {
        self.users.is_empty()
    }

    /// Add a user. Names are unique; returns `Err(user)` giving the user
    /// back if the name is already taken, so the caller can decide what to
    /// do with it.
    pub fn add_user(&mut self, user: User) -> Result<(), User> {
        if self.find_user(user.name()).is_some() {
            return Err(user);
        }
        self.users.push_back(user);
        Ok(())
    }

    /// Delete by name. Returns the removed user, or `None` if not found.
    pub fn delete_user(&mut self, name: &str) -> Option<User> {
        self.users.remove_where(|u| u.name() == name)
    }

    pub fn find_user(&self, name: &str) -> Option<&User> {
        self.users.iter().find(|u| u.name() == name)
    }

    pub fn find_user_mut(&mut self, name: &str) -> Option<&mut User> {
        self.users.iter_mut().find(|u| u.name() == name)
    }

    /// Log-in check. Returns the user only if both name and password match.
    pub fn authenticate(&mut self, name: &str, password: &str) -> Option<&mut User> {
        self.find_user_mut(name).filter(|u| u.check_password(password))
    }

    pub fn users(&self) -> impl Iterator<Item = &User> {
        self.users.iter()
    }

    // --- persistence -----------------------------------------------------

    /// The whole database as one string: user blocks back to back.
    pub fn to_formatted_string(&self) -> String {
        let mut out = String::new();
        for user in &self.users {
            out.push_str(&user.to_formatted_string());
        }
        out
    }

    pub fn from_formatted_string(s: &str) -> Result<Self, ParseError> {
        let mut lines = s.lines().peekable();
        let mut list = UserList::new();
        // Tolerate blank lines between (or after) user blocks.
        while let Some(line) = lines.peek() {
            if line.trim().is_empty() {
                lines.next();
                continue;
            }
            let user = User::parse(&mut lines)?;
            // Silently drop duplicates from a tampered file rather than
            // refuse to load anything.
            let _ = list.add_user(user);
        }
        Ok(list)
    }

    pub fn write_to_file(&self, path: impl AsRef<Path>) -> io::Result<()> {
        fs::write(path, self.to_formatted_string())
    }

    /// Load from `path`. A missing file is not an error — it just means
    /// nobody has signed up yet.
    pub fn read_from_file(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        match fs::read_to_string(path) {
            Ok(contents) => Ok(Self::from_formatted_string(&contents)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(UserList::new()),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> UserList {
        let mut list = UserList::new();
        let mut a = User::new("alice", "pw1", "USC");
        a.add_post("hi from alice");
        assert!(list.add_user(a).is_ok());
        assert!(list.add_user(User::new("bob", "pw2", "UCLA")).is_ok());
        list
    }

    #[test]
    fn rejects_duplicate_names() {
        let mut list = sample();
        assert!(list.add_user(User::new("alice", "x", "y")).is_err());
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn find_delete_authenticate() {
        let mut list = sample();
        assert!(list.find_user("bob").is_some());
        assert!(list.authenticate("bob", "wrong").is_none());
        assert!(list.authenticate("bob", "pw2").is_some());
        assert!(list.authenticate("carol", "pw2").is_none());
        assert_eq!(list.delete_user("bob").unwrap().name(), "bob");
        assert!(list.delete_user("bob").is_none());
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn round_trips_through_file() {
        let list = sample();
        let dir = std::env::temp_dir().join(format!("sn_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("users.txt");

        list.write_to_file(&path).unwrap();
        let back = UserList::read_from_file(&path).unwrap();
        assert_eq!(back.to_formatted_string(), list.to_formatted_string());
        assert_eq!(
            back.find_user("alice").unwrap().wall().post(0).unwrap().text(),
            "hi from alice"
        );

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_file_is_empty_list() {
        let list = UserList::read_from_file("/definitely/not/here.txt").unwrap();
        assert!(list.is_empty());
    }
}
