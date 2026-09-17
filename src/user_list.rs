//! The "database": every user, indexed by username in our hash table,
//! persisted to a plain text file.
//!
//! Two kinds of lookup, as the assignment prescribes:
//! * by **username** — exact, unique, O(1) through the `HashMap`;
//! * by **real name** — partial and case-insensitive, O(n) linear scan,
//!   returned as an iterator since several people may match.
//!
//! This is also where the friendship graph lives, because keeping it
//! symmetric means touching two `User`s in one operation, and only the
//! owner of both can do that safely. The graph algorithms (shortest path,
//! suggestions) live here for the same reason.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use crate::hash_map::{self, HashMap};
use crate::list::List;
use crate::queue::Queue;
use crate::user::User;
use crate::wall_post::{Comment, ParseError, PostId, WallPost};

#[derive(Default)]
pub struct UserList {
    /// username → User
    users: HashMap<String, User>,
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
            FriendError::NoSuchUser(n) => write!(f, "there is no user @{n}"),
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
            WallError::NoSuchUser(n) => write!(f, "there is no user @{n}"),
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

/// A friend suggestion: someone you're not friends with yet, and how many
/// friends you have in common.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub username: String,
    pub mutual_friends: usize,
}

impl UserList {
    pub fn new() -> Self {
        UserList {
            users: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.users.len()
    }

    pub fn is_empty(&self) -> bool {
        self.users.is_empty()
    }

    // --- basic CRUD ------------------------------------------------------

    /// Add a user. Usernames are unique; returns `Err(user)` giving the
    /// user back if the username is taken, so the caller can decide what
    /// to do with it.
    #[allow(clippy::result_large_err)]
    pub fn add_user(&mut self, user: User) -> Result<(), User> {
        if self.users.contains_key(user.username()) {
            return Err(user);
        }
        self.users.insert(user.username().to_string(), user);
        Ok(())
    }

    /// Delete by username, and scrub them from everyone else's friend and
    /// request lists so no dangling edges are left in the graph.
    pub fn delete_user(&mut self, username: &str) -> Option<User> {
        let removed = self.users.remove(username)?;
        for other in self.users.values_mut() {
            other.remove_friend(username);
            other.remove_request(username);
        }
        Some(removed)
    }

    /// Exact lookup by username. O(1).
    pub fn find_user(&self, username: &str) -> Option<&User> {
        self.users.get(username)
    }

    pub fn find_user_mut(&mut self, username: &str) -> Option<&mut User> {
        self.users.get_mut(username)
    }

    /// Log-in check. Returns the user only if both username and password
    /// match. Same `None` for "no such user" and "wrong password" so the
    /// caller can't tell them apart either.
    pub fn authenticate(&mut self, username: &str, password: &str) -> Option<&mut User> {
        self.find_user_mut(username)
            .filter(|u| u.check_password(password))
    }

    /// Iterate over every user, in hash-table order (i.e. no order).
    pub fn iter(&self) -> hash_map::Values<'_, String, User> {
        self.users.values()
    }

    /// Everyone whose real name is exactly `name`. Names aren't unique, so
    /// this is an iterator; it's a linear scan.
    pub fn find_by_name<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a User> + 'a {
        let name = name.to_string();
        self.iter().filter(move |u| u.name() == name)
    }

    /// Case-insensitive substring search over real names *and* usernames,
    /// skipping `exclude` (normally the person doing the searching).
    /// Linear scan — there's no index that helps with "contains".
    pub fn search<'a>(
        &'a self,
        query: &str,
        exclude: &'a str,
    ) -> impl Iterator<Item = &'a User> + 'a {
        let needle = query.to_lowercase();
        self.iter().filter(move |u| {
            u.username() != exclude
                && (u.name().to_lowercase().contains(&needle)
                    || u.username().contains(&needle))
        })
    }

    /// Resolve what a person typed into a username: an exact username
    /// wins; otherwise the unique exact real-name match; otherwise `None`
    /// (the caller can fall back to `search` and let them pick).
    pub fn resolve(&self, typed: &str) -> Option<&User> {
        let typed = typed.trim();
        let as_username = typed.trim_start_matches('@').to_lowercase();
        if let Some(u) = self.find_user(&as_username) {
            return Some(u);
        }
        let mut by_name = self.find_by_name(typed);
        match (by_name.next(), by_name.next()) {
            (Some(u), None) => Some(u),
            _ => None,
        }
    }

    // --- friendship graph ------------------------------------------------
    //
    // Each of these looks the two users up one at a time. Holding `&mut`
    // to both simultaneously would be a borrow-checker violation, and it
    // would also be exactly the aliasing hazard the checker exists to catch:
    // `from == to` would give two `&mut` to the same entry.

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
    pub fn accept_friend_request(&mut self, user: &str, requester: &str) -> Result<(), FriendError> {
        // Check the requester still exists before mutating anything, so a
        // failed accept leaves the request in place.
        if !self.users.contains_key(requester) {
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
    pub fn decline_friend_request(&mut self, user: &str, requester: &str) -> Result<(), FriendError> {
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

    // --- graph algorithms ------------------------------------------------

    /// Shortest chain of friendships from `from` to `to`, inclusive of
    /// both ends, as usernames. `None` if either user is missing or they
    /// are in different components. `from == to` gives a path of one.
    ///
    /// Breadth-first search: explore all users 1 hop away, then 2 hops,
    /// and so on, so the first time we reach `to` it is by a shortest
    /// route. `parent` doubles as the visited set and as the breadcrumb
    /// trail we follow backwards to reconstruct the path.
    pub fn shortest_path(&self, from: &str, to: &str) -> Option<List<String>> {
        if !self.users.contains_key(from) || !self.users.contains_key(to) {
            return None;
        }
        // username → the username we reached it from
        let mut parent: HashMap<String, String> = HashMap::new();
        parent.insert(from.to_string(), from.to_string());
        let mut queue = Queue::new();
        queue.enqueue(from.to_string());

        let mut found = from == to;
        while !found {
            let Some(current) = queue.dequeue() else { break }; // exhausted: unreachable
            let Some(user) = self.find_user(&current) else { continue };
            for friend in user.friends() {
                if parent.contains_key(friend.as_str()) {
                    continue; // already reached, and by a path no longer than this
                }
                parent.insert(friend.clone(), current.clone());
                if friend == to {
                    found = true;
                    break;
                }
                queue.enqueue(friend.clone());
            }
        }
        if !found {
            return None;
        }

        // Walk the breadcrumbs back from `to`, building the path front-first.
        let mut path = List::new();
        let mut cursor = to.to_string();
        loop {
            path.push_front(cursor.clone());
            if cursor == from {
                return Some(path);
            }
            cursor = parent.get(cursor.as_str())?.clone();
        }
    }

    /// Usernames friends with both `a` and `b`.
    pub fn mutual_friends(&self, a: &str, b: &str) -> List<String> {
        let (Some(ua), Some(ub)) = (self.find_user(a), self.find_user(b)) else {
            return List::new();
        };
        ua.friends().filter(|f| ub.is_friend(f)).cloned().collect()
    }

    /// "People you may know": friends-of-friends who aren't already
    /// friends, ranked by how many friends you share. At most `limit`.
    ///
    /// Count with the hash map (username → mutual count), then sort with
    /// our merge sort. Excludes people with a pending request in either
    /// direction, since those are already "in progress".
    pub fn suggest_friends(&self, username: &str, limit: usize) -> List<Suggestion> {
        let Some(me) = self.find_user(username) else {
            return List::new();
        };
        let mut counts: HashMap<String, usize> = HashMap::new();
        for friend in me.friends() {
            let Some(f) = self.find_user(friend) else { continue };
            for fof in f.friends() {
                if fof == username || me.is_friend(fof) || me.has_request_from(fof) {
                    continue;
                }
                if self.find_user(fof).is_some_and(|u| u.has_request_from(username)) {
                    continue;
                }
                *counts.entry_or_insert_with(fof.clone(), || 0) += 1;
            }
        }

        let mut ranked: List<Suggestion> = counts
            .iter()
            .map(|(u, &n)| Suggestion {
                username: u.clone(),
                mutual_friends: n,
            })
            .collect();
        ranked.sort_by(|a, b| {
            a.mutual_friends > b.mutual_friends
                || (a.mutual_friends == b.mutual_friends && a.username < b.username)
        });
        while ranked.len() > limit {
            ranked.remove(ranked.len() - 1);
        }
        ranked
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
        if !self.users.contains_key(owner) {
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
    pub fn delete_post(&mut self, actor: &str, owner: &str, id: PostId) -> Result<WallPost, WallError> {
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

    /// The whole database as one string: user blocks back to back, sorted
    /// by username so the file is deterministic (hash order isn't).
    pub fn to_formatted_string(&self) -> String {
        let mut users: List<&User> = self.iter().collect();
        users.sort_by(|a, b| a.username() < b.username());
        let mut out = String::new();
        for user in &users {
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
    type IntoIter = hash_map::Values<'a, String, User>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> UserList {
        let mut list = UserList::new();
        let mut a = User::new("alice", "Alice Adler", "pw1", "USC");
        a.add_post("hi from alice");
        assert!(list.add_user(a).is_ok());
        assert!(list.add_user(User::new("bob", "Bob Brooks", "pw2", "UCLA")).is_ok());
        assert!(list.add_user(User::new("tommy", "Tommy Trojan", "pw3", "USC")).is_ok());
        // a second Tommy Trojan — real names aren't unique any more
        assert!(list.add_user(User::new("ttrojan2", "Tommy Trojan", "pw4", "UCLA")).is_ok());
        list
    }

    fn befriend(list: &mut UserList, a: &str, b: &str) {
        list.send_friend_request(a, b).unwrap();
        list.accept_friend_request(b, a).unwrap();
    }

    fn names(l: &List<String>) -> Vec<&str> {
        l.iter().map(String::as_str).collect()
    }

    #[test]
    fn rejects_duplicate_usernames_but_not_names() {
        let mut list = sample();
        assert!(list.add_user(User::new("alice", "Someone Else", "x", "y")).is_err());
        assert!(list.add_user(User::new("alice2", "Alice Adler", "x", "y")).is_ok());
        assert_eq!(list.len(), 5);
    }

    #[test]
    fn find_delete_authenticate() {
        let mut list = sample();
        assert!(list.find_user("bob").is_some());
        assert!(list.authenticate("bob", "wrong").is_none());
        assert!(list.authenticate("bob", "pw2").is_some());
        assert!(list.authenticate("carol", "pw2").is_none());
        assert_eq!(list.delete_user("bob").unwrap().username(), "bob");
        assert!(list.delete_user("bob").is_none());
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn search_and_resolve() {
        let list = sample();
        let mut hits: Vec<_> = list.search("roja", "alice").map(User::username).collect();
        hits.sort();
        assert_eq!(hits, ["tommy", "ttrojan2"]);
        // matches usernames too
        assert_eq!(list.search("bo", "alice").map(User::username).collect::<Vec<_>>(), ["bob"]);
        assert_eq!(list.search("ali", "alice").count(), 0); // excludes self

        assert_eq!(list.find_by_name("Tommy Trojan").count(), 2);
        assert_eq!(list.resolve("@Bob").unwrap().username(), "bob"); // username, any case
        assert_eq!(list.resolve("Alice Adler").unwrap().username(), "alice"); // unique name
        assert!(list.resolve("Tommy Trojan").is_none()); // ambiguous name
        assert!(list.resolve("nobody").is_none());
    }

    #[test]
    fn friend_request_lifecycle() {
        let mut list = sample();
        assert_eq!(list.send_friend_request("alice", "alice"), Err(FriendError::SelfRequest));
        assert_eq!(list.send_friend_request("alice", "zed"), Err(FriendError::NoSuchUser("zed".into())));
        assert_eq!(list.send_friend_request("alice", "bob"), Ok(()));
        assert_eq!(list.send_friend_request("alice", "bob"), Err(FriendError::AlreadyRequested));
        assert_eq!(list.send_friend_request("bob", "alice"), Err(FriendError::TheyAskedFirst));
        assert_eq!(list.accept_friend_request("bob", "alice"), Ok(()));
        assert_eq!(list.accept_friend_request("bob", "alice"), Err(FriendError::NoSuchRequest));
        assert!(list.find_user("bob").unwrap().is_friend("alice"));
        assert!(list.find_user("alice").unwrap().is_friend("bob"));
        assert_eq!(list.send_friend_request("alice", "bob"), Err(FriendError::AlreadyFriends));
        assert_eq!(list.remove_friend("alice", "bob"), Ok(()));
        assert_eq!(list.remove_friend("alice", "bob"), Err(FriendError::NotFriends));
        assert!(!list.find_user("bob").unwrap().is_friend("alice"));
    }

    #[test]
    fn shortest_path() {
        let mut list = sample();
        for u in ["c", "d", "e", "f"] {
            list.add_user(User::new(u, u.to_uppercase(), "p", "u")).unwrap_or_else(|_| panic!());
        }
        // alice - bob - c - d - e ; alice - f - e (shorter to e via f)
        befriend(&mut list, "alice", "bob");
        befriend(&mut list, "bob", "c");
        befriend(&mut list, "c", "d");
        befriend(&mut list, "d", "e");
        befriend(&mut list, "alice", "f");
        befriend(&mut list, "f", "e");

        assert_eq!(names(&list.shortest_path("alice", "alice").unwrap()), ["alice"]);
        assert_eq!(names(&list.shortest_path("alice", "bob").unwrap()), ["alice", "bob"]);
        assert_eq!(names(&list.shortest_path("alice", "d").unwrap()), ["alice", "bob", "c", "d"]);
        assert_eq!(names(&list.shortest_path("alice", "e").unwrap()), ["alice", "f", "e"]);
        assert_eq!(names(&list.shortest_path("e", "alice").unwrap()), ["e", "f", "alice"]);
        assert!(list.shortest_path("alice", "tommy").is_none()); // isolated
        assert!(list.shortest_path("alice", "ghost").is_none());
    }

    #[test]
    fn suggestions_and_mutuals() {
        let mut list = sample();
        for u in ["c", "d"] {
            list.add_user(User::new(u, u.to_uppercase(), "p", "u")).unwrap_or_else(|_| panic!());
        }
        // alice's friends: bob, c. bob knows tommy & d; c knows tommy.
        befriend(&mut list, "alice", "bob");
        befriend(&mut list, "alice", "c");
        befriend(&mut list, "bob", "tommy");
        befriend(&mut list, "bob", "d");
        befriend(&mut list, "c", "tommy");

        let s = list.suggest_friends("alice", 10);
        let got: Vec<_> = s.iter().map(|x| (x.username.as_str(), x.mutual_friends)).collect();
        assert_eq!(got, [("tommy", 2), ("d", 1)]);
        assert_eq!(list.suggest_friends("alice", 1).len(), 1);

        assert_eq!(names(&list.mutual_friends("alice", "tommy")).len(), 2);
        assert!(list.mutual_friends("alice", "ttrojan2").is_empty());

        // a pending request removes someone from suggestions
        list.send_friend_request("alice", "tommy").unwrap();
        let got: Vec<_> = list.suggest_friends("alice", 10).iter().map(|x| x.username.clone()).collect();
        assert_eq!(got, ["d"]);
    }

    #[test]
    fn wall_permissions() {
        let mut list = sample();
        assert_eq!(list.post_on_wall("alice", "bob", "hi"), Err(WallError::NotFriends));
        befriend(&mut list, "alice", "bob");
        let id = list.post_on_wall("alice", "bob", "hi bob").unwrap();
        assert_eq!(list.add_comment("tommy", "bob", id, "x"), Err(WallError::NotFriends));
        list.add_comment("bob", "bob", id, "hey").unwrap();
        list.add_comment("alice", "bob", id, "yo").unwrap();
        assert_eq!(list.delete_comment("alice", "bob", id, 0), Err(WallError::NotYourComment));
        assert_eq!(list.delete_comment("bob", "bob", id, 0).unwrap().text(), "hey");
        befriend(&mut list, "bob", "tommy");
        assert_eq!(list.delete_post("tommy", "bob", id), Err(WallError::NotYourPost));
        assert_eq!(list.delete_post("bob", "bob", id).unwrap().text(), "hi bob");
        let id2 = list.post_on_wall("alice", "bob", "again").unwrap();
        assert!(list.delete_post("alice", "bob", id2).is_ok());
    }

    #[test]
    fn deleting_a_user_scrubs_the_graph() {
        let mut list = sample();
        befriend(&mut list, "alice", "bob");
        list.send_friend_request("alice", "tommy").unwrap();
        list.delete_user("alice");
        assert!(!list.find_user("bob").unwrap().is_friend("alice"));
        assert!(!list.find_user("tommy").unwrap().has_request_from("alice"));
    }

    #[test]
    fn round_trips_through_file_deterministically() {
        let mut list = sample();
        befriend(&mut list, "alice", "bob");
        list.send_friend_request("tommy", "alice").unwrap();

        let dir = std::env::temp_dir().join(format!("sn_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("users.txt");
        list.write_to_file(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("pw1"), "plaintext password on disk");

        let back = UserList::read_from_file(&path).unwrap();
        assert_eq!(back.to_formatted_string(), text);
        let alice = back.find_user("alice").unwrap();
        assert!(alice.check_password("pw1"));
        assert!(alice.is_friend("bob"));
        assert!(alice.has_request_from("tommy"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_file_is_empty_list() {
        assert!(UserList::read_from_file("/definitely/not/here.txt").unwrap().is_empty());
    }
}
