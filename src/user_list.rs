//! The "database": every user, stored in a `Bag` (order is meaningless),
//! persisted to a plain text file.
//!
//! This is also where the friendship graph lives, because keeping it
//! symmetric means touching two `User`s in one operation, and only the
//! owner of both can do that safely.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use crate::bag::Bag;
use crate::linked_list;
use crate::user::User;
use crate::wall_post::{Comment, ParseError, PostId, WallPost};

#[derive(Default)]
pub struct UserList {
    users: Bag<User>,
}

/// Everything that can go wrong loading the file: either the OS couldn't
/// read it, or its contents didn't parse.
#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    Parse(ParseError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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

/// Why a friendship operation was refused. Each maps to one sentence in
/// the UI; see `Display` below.
#[derive(Debug, PartialEq, Eq)]
pub enum FriendError {
    NoSuchUser(String),
    SelfRequest,
    AlreadyFriends,
    AlreadyRequested,
    /// They already asked *you*; accept that instead of sending a new one.
    TheyAskedFirst,
    NoSuchRequest,
    NotFriends,
}

impl fmt::Display for FriendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FriendError::NoSuchUser(n) => write!(f, "there is no user named {n:?}"),
            FriendError::SelfRequest => write!(f, "you can't friend yourself"),
            FriendError::AlreadyFriends => write!(f, "you are already friends"),
            FriendError::AlreadyRequested => write!(f, "you already sent them a request"),
            FriendError::TheyAskedFirst => {
                write!(f, "they already sent you a request — accept it from the requests menu")
            }
            FriendError::NoSuchRequest => write!(f, "no pending request from that user"),
            FriendError::NotFriends => write!(f, "you are not friends with that user"),
        }
    }
}

impl std::error::Error for FriendError {}

/// Why a wall operation was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum WallError {
    NoSuchUser(String),
    /// Only friends (and the owner) may write on or view a wall.
    NotFriends,
    NoSuchPost,
    NoSuchComment,
    /// You may delete a post only if you wrote it or it's on your wall.
    NotYourPost,
    /// You may delete only your own comments.
    NotYourComment,
}

impl fmt::Display for WallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WallError::NoSuchUser(n) => write!(f, "there is no user named {n:?}"),
            WallError::NotFriends => write!(f, "you can only do that on a friend's wall"),
            WallError::NoSuchPost => write!(f, "that post no longer exists"),
            WallError::NoSuchComment => write!(f, "that comment no longer exists"),
            WallError::NotYourPost => {
                write!(f, "you can only delete posts you wrote or posts on your own wall")
            }
            WallError::NotYourComment => write!(f, "you can only delete your own comments"),
        }
    }
}

impl std::error::Error for WallError {}

impl UserList {
    pub fn new() -> Self {
        UserList { users: Bag::new() }
    }

    pub fn len(&self) -> usize {
        self.users.len()
    }

    pub fn is_empty(&self) -> bool {
        self.users.is_empty()
    }

    // --- basic CRUD ------------------------------------------------------

    /// Add a user. Names are unique; returns `Err(user)` giving the user
    /// back if the name is already taken, so the caller can decide what to
    /// do with it. (Clippy would rather we boxed the `Err`; the value is
    /// only ever moved once, so the copy it worries about never happens.)
    #[allow(clippy::result_large_err)]
    pub fn add_user(&mut self, user: User) -> Result<(), User> {
        if self.find_user(user.name()).is_some() {
            return Err(user);
        }
        self.users.add(user);
        Ok(())
    }

    /// Delete by name, and scrub them from everyone else's friend and
    /// request lists so no dangling edges are left in the graph.
    /// Returns the removed user, or `None` if not found.
    pub fn delete_user(&mut self, name: &str) -> Option<User> {
        let removed = self.users.remove_where(|u| u.name() == name)?;
        for other in &mut self.users {
            other.remove_friend(name);
            other.remove_request(name);
        }
        Some(removed)
    }

    pub fn find_user(&self, name: &str) -> Option<&User> {
        self.users.find(|u| u.name() == name)
    }

    pub fn find_user_mut(&mut self, name: &str) -> Option<&mut User> {
        self.users.find_mut(|u| u.name() == name)
    }

    /// Log-in check. Returns the user only if both name and password match.
    pub fn authenticate(&mut self, name: &str, password: &str) -> Option<&mut User> {
        self.find_user_mut(name).filter(|u| u.check_password(password))
    }

    /// Iterate over every user, in no particular order.
    pub fn iter(&self) -> linked_list::Iter<'_, User> {
        self.users.iter()
    }

    /// Case-insensitive substring search over names, skipping `exclude`
    /// (normally the person doing the searching).
    pub fn search<'a>(
        &'a self,
        query: &str,
        exclude: &'a str,
    ) -> impl Iterator<Item = &'a User> + 'a {
        let needle = query.to_lowercase();
        self.iter().filter(move |u| {
            u.name() != exclude && u.name().to_lowercase().contains(&needle)
        })
    }

    // --- friendship graph ------------------------------------------------
    //
    // Each of these looks the two users up one at a time. Holding `&mut`
    // to both simultaneously would be a borrow-checker violation, and it
    // would also be exactly the aliasing hazard the checker exists to catch:
    // `from == to` would give two `&mut` to the same node.

    /// `from` asks `to` to be friends.
    pub fn send_friend_request(&mut self, from: &str, to: &str) -> Result<(), FriendError> {
        if from == to {
            return Err(FriendError::SelfRequest);
        }
        let sender = self
            .find_user(from)
            .ok_or_else(|| FriendError::NoSuchUser(from.to_string()))?;
        if sender.is_friend(to) {
            return Err(FriendError::AlreadyFriends);
        }
        if sender.has_request_from(to) {
            return Err(FriendError::TheyAskedFirst);
        }
        let recipient = self
            .find_user_mut(to)
            .ok_or_else(|| FriendError::NoSuchUser(to.to_string()))?;
        if recipient.has_request_from(from) {
            return Err(FriendError::AlreadyRequested);
        }
        recipient.add_request(from);
        Ok(())
    }

    /// `user` accepts the pending request from `requester`: the request is
    /// consumed and the edge is added in both directions.
    pub fn accept_friend_request(
        &mut self,
        user: &str,
        requester: &str,
    ) -> Result<(), FriendError> {
        // Check the requester still exists before mutating anything, so a
        // failed accept leaves the request in place.
        if self.find_user(requester).is_none() {
            return Err(FriendError::NoSuchUser(requester.to_string()));
        }
        let me = self
            .find_user_mut(user)
            .ok_or_else(|| FriendError::NoSuchUser(user.to_string()))?;
        if !me.remove_request(requester) {
            return Err(FriendError::NoSuchRequest);
        }
        me.add_friend(requester);
        self.find_user_mut(requester)
            .expect("existence checked above")
            .add_friend(user);
        Ok(())
    }

    /// `user` declines the pending request from `requester`.
    pub fn decline_friend_request(
        &mut self,
        user: &str,
        requester: &str,
    ) -> Result<(), FriendError> {
        let me = self
            .find_user_mut(user)
            .ok_or_else(|| FriendError::NoSuchUser(user.to_string()))?;
        if me.remove_request(requester) {
            Ok(())
        } else {
            Err(FriendError::NoSuchRequest)
        }
    }

    /// Remove the edge between `a` and `b` in both directions.
    pub fn remove_friend(&mut self, a: &str, b: &str) -> Result<(), FriendError> {
        let first = self
            .find_user_mut(a)
            .ok_or_else(|| FriendError::NoSuchUser(a.to_string()))?;
        if !first.remove_friend(b) {
            return Err(FriendError::NotFriends);
        }
        // `b` may legitimately be gone (deleted user) — nothing to undo.
        if let Some(second) = self.find_user_mut(b) {
            second.remove_friend(a);
        }
        Ok(())
    }

    // --- walls -----------------------------------------------------------
    //
    // All wall writes go through here so the permission rules are in one
    // place: you may read/write a wall if it is yours or a friend's; you
    // may delete a post you wrote or one on your wall; you may delete only
    // your own comments.

    /// May `actor` see and write on `owner`'s wall?
    pub fn can_access_wall(&self, actor: &str, owner: &str) -> Result<(), WallError> {
        if actor == owner {
            return Ok(());
        }
        let me = self
            .find_user(actor)
            .ok_or_else(|| WallError::NoSuchUser(actor.to_string()))?;
        if self.find_user(owner).is_none() {
            return Err(WallError::NoSuchUser(owner.to_string()));
        }
        if me.is_friend(owner) {
            Ok(())
        } else {
            Err(WallError::NotFriends)
        }
    }

    /// `actor` writes `text` on `owner`'s wall. Returns the new post's id.
    pub fn post_on_wall(
        &mut self,
        actor: &str,
        owner: &str,
        text: impl Into<String>,
    ) -> Result<PostId, WallError> {
        self.can_access_wall(actor, owner)?;
        let post = WallPost::new(actor, owner, text);
        let wall_owner = self
            .find_user_mut(owner)
            .ok_or_else(|| WallError::NoSuchUser(owner.to_string()))?;
        Ok(wall_owner.wall_mut().add_post(post))
    }

    /// `actor` deletes post `id` from `owner`'s wall.
    pub fn delete_post(
        &mut self,
        actor: &str,
        owner: &str,
        id: PostId,
    ) -> Result<WallPost, WallError> {
        self.can_access_wall(actor, owner)?;
        let wall_owner = self
            .find_user_mut(owner)
            .ok_or_else(|| WallError::NoSuchUser(owner.to_string()))?;
        let post = wall_owner.wall().post(id).ok_or(WallError::NoSuchPost)?;
        if post.author() != actor && owner != actor {
            return Err(WallError::NotYourPost);
        }
        wall_owner
            .wall_mut()
            .remove_post(id)
            .ok_or(WallError::NoSuchPost)
    }

    /// `actor` comments on post `id` on `owner`'s wall.
    pub fn add_comment(
        &mut self,
        actor: &str,
        owner: &str,
        id: PostId,
        text: impl Into<String>,
    ) -> Result<(), WallError> {
        self.can_access_wall(actor, owner)?;
        let wall_owner = self
            .find_user_mut(owner)
            .ok_or_else(|| WallError::NoSuchUser(owner.to_string()))?;
        let post = wall_owner.wall_mut().post_mut(id).ok_or(WallError::NoSuchPost)?;
        post.add_comment(Comment::new(actor, text));
        Ok(())
    }

    /// `actor` deletes the `index`-th comment on post `id` on `owner`'s wall.
    pub fn delete_comment(
        &mut self,
        actor: &str,
        owner: &str,
        id: PostId,
        index: usize,
    ) -> Result<Comment, WallError> {
        self.can_access_wall(actor, owner)?;
        let wall_owner = self
            .find_user_mut(owner)
            .ok_or_else(|| WallError::NoSuchUser(owner.to_string()))?;
        let post = wall_owner.wall_mut().post_mut(id).ok_or(WallError::NoSuchPost)?;
        let comment = post.comment(index).ok_or(WallError::NoSuchComment)?;
        if comment.author() != actor {
            return Err(WallError::NotYourComment);
        }
        post.remove_comment(index).ok_or(WallError::NoSuchComment)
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

impl<'a> IntoIterator for &'a UserList {
    type Item = &'a User;
    type IntoIter = linked_list::Iter<'a, User>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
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
        assert!(list.add_user(User::new("Tommy Trojan", "pw3", "USC")).is_ok());
        list
    }

    #[test]
    fn rejects_duplicate_names() {
        let mut list = sample();
        assert!(list.add_user(User::new("alice", "x", "y")).is_err());
        assert_eq!(list.len(), 3);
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
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn search_is_case_insensitive_and_excludes_self() {
        let list = sample();
        let hits: Vec<_> = list.search("roja", "alice").map(User::name).collect();
        assert_eq!(hits, ["Tommy Trojan"]);
        let hits: Vec<_> = list.search("B", "alice").map(User::name).collect();
        assert_eq!(hits, ["bob"]);
        // "alice" matches herself but is excluded
        assert_eq!(list.search("ali", "alice").count(), 0);
        assert_eq!(list.search("", "alice").count(), 2);
    }

    #[test]
    fn friend_request_lifecycle() {
        let mut list = sample();
        assert_eq!(list.send_friend_request("alice", "alice"), Err(FriendError::SelfRequest));
        assert_eq!(
            list.send_friend_request("alice", "zed"),
            Err(FriendError::NoSuchUser("zed".into()))
        );
        assert_eq!(list.send_friend_request("alice", "bob"), Ok(()));
        assert_eq!(list.send_friend_request("alice", "bob"), Err(FriendError::AlreadyRequested));
        assert_eq!(list.send_friend_request("bob", "alice"), Err(FriendError::TheyAskedFirst));
        assert!(list.find_user("bob").unwrap().has_request_from("alice"));

        assert_eq!(list.accept_friend_request("bob", "nobody"), Err(FriendError::NoSuchUser("nobody".into())));
        assert_eq!(list.accept_friend_request("bob", "alice"), Ok(()));
        assert_eq!(list.accept_friend_request("bob", "alice"), Err(FriendError::NoSuchRequest));
        // symmetric
        assert!(list.find_user("bob").unwrap().is_friend("alice"));
        assert!(list.find_user("alice").unwrap().is_friend("bob"));
        assert!(!list.find_user("bob").unwrap().has_request_from("alice"));
        assert_eq!(list.send_friend_request("alice", "bob"), Err(FriendError::AlreadyFriends));

        assert_eq!(list.remove_friend("alice", "bob"), Ok(()));
        assert_eq!(list.remove_friend("alice", "bob"), Err(FriendError::NotFriends));
        assert!(!list.find_user("bob").unwrap().is_friend("alice"));
    }

    #[test]
    fn decline_request() {
        let mut list = sample();
        list.send_friend_request("alice", "bob").unwrap();
        assert_eq!(list.decline_friend_request("bob", "alice"), Ok(()));
        assert_eq!(list.decline_friend_request("bob", "alice"), Err(FriendError::NoSuchRequest));
        assert!(!list.find_user("bob").unwrap().is_friend("alice"));
    }

    #[test]
    fn deleting_a_user_scrubs_the_graph() {
        let mut list = sample();
        list.send_friend_request("alice", "bob").unwrap();
        list.accept_friend_request("bob", "alice").unwrap();
        list.send_friend_request("alice", "Tommy Trojan").unwrap();
        list.delete_user("alice");
        assert!(!list.find_user("bob").unwrap().is_friend("alice"));
        assert!(!list.find_user("Tommy Trojan").unwrap().has_request_from("alice"));
    }

    fn befriend(list: &mut UserList, a: &str, b: &str) {
        list.send_friend_request(a, b).unwrap();
        list.accept_friend_request(b, a).unwrap();
    }

    #[test]
    fn wall_permissions() {
        let mut list = sample();
        // strangers can't post
        assert_eq!(list.post_on_wall("alice", "bob", "hi"), Err(WallError::NotFriends));
        assert_eq!(
            list.post_on_wall("alice", "ghost", "hi"),
            Err(WallError::NoSuchUser("ghost".into()))
        );
        befriend(&mut list, "alice", "bob");

        // alice posts on bob's wall; both can see it there
        let id = list.post_on_wall("alice", "bob", "hi bob").unwrap();
        let post = list.find_user("bob").unwrap().wall().post(id).unwrap();
        assert_eq!((post.author(), post.owner()), ("alice", "bob"));

        // Tommy is nobody's friend: can't comment or delete
        assert_eq!(list.add_comment("Tommy Trojan", "bob", id, "x"), Err(WallError::NotFriends));
        assert_eq!(list.delete_post("Tommy Trojan", "bob", id), Err(WallError::NotFriends));

        // bob (owner) and alice (author) comment; each may delete only their own
        list.add_comment("bob", "bob", id, "hey").unwrap();
        list.add_comment("alice", "bob", id, "yo").unwrap();
        assert_eq!(list.delete_comment("alice", "bob", id, 0), Err(WallError::NotYourComment));
        assert_eq!(list.delete_comment("bob", "bob", id, 0).unwrap().text(), "hey");
        assert_eq!(list.delete_comment("bob", "bob", id, 0), Err(WallError::NotYourComment));
        assert_eq!(list.delete_comment("bob", "bob", id, 9), Err(WallError::NoSuchComment));

        // a third friend of bob can neither delete alice's post ...
        befriend(&mut list, "bob", "Tommy Trojan");
        assert_eq!(list.delete_post("Tommy Trojan", "bob", id), Err(WallError::NotYourPost));
        // ... but the owner can delete a friend's post
        assert_eq!(list.delete_post("bob", "bob", id).unwrap().text(), "hi bob");
        assert_eq!(list.delete_post("bob", "bob", id), Err(WallError::NoSuchPost));

        // and the author can delete their own post on a friend's wall
        let id2 = list.post_on_wall("alice", "bob", "again").unwrap();
        assert!(list.delete_post("alice", "bob", id2).is_ok());
    }

    #[test]
    fn round_trips_through_file() {
        let mut list = sample();
        list.send_friend_request("alice", "bob").unwrap();
        list.accept_friend_request("bob", "alice").unwrap();
        list.send_friend_request("Tommy Trojan", "alice").unwrap();

        let dir = std::env::temp_dir().join(format!("sn_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("users.txt");

        list.write_to_file(&path).unwrap();
        let back = UserList::read_from_file(&path).unwrap();
        assert_eq!(back.to_formatted_string(), list.to_formatted_string());
        let alice = back.find_user("alice").unwrap();
        assert_eq!(alice.wall().iter().next().unwrap().text(), "hi from alice");
        assert!(alice.is_friend("bob"));
        assert!(alice.has_request_from("Tommy Trojan"));

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_file_is_empty_list() {
        let list = UserList::read_from_file("/definitely/not/here.txt").unwrap();
        assert!(list.is_empty());
    }
}
