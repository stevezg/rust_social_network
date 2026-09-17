//! A tiny social network built on a hand-rolled doubly linked list.
//!
//! Layering, bottom to top:
//!
//! * [`linked_list::LinkedList`] — the generic container everything sits on.
//! * [`list::List`]              — ordered, positional ADT over the linked list.
//! * [`bag::Bag`]                — unordered ADT over the linked list.
//! * [`sort::merge_sort`]        — hand-written stable merge sort over `List`.
//! * [`wall_post::WallPost`]     — one post: author, wall owner, time, and a `List` of `Comment`s.
//! * [`wall::Wall`]              — a `List<WallPost>` addressed by id, viewable in several orders.
//! * [`user::User`]              — credentials, profile, a `Wall`, and `Bag`s of friends and pending requests.
//! * [`user_list::UserList`]     — a `Bag<User>` that can load/save itself to a file, and that owns the
//!   friendship-graph operations (they touch two users at once).
//!
//! The binary in `main.rs` is just a menu on top of `UserList`.

pub mod bag;
pub mod hash_map;
pub mod linked_list;
pub mod list;
pub mod password;
pub mod queue;
pub mod sha1;
pub mod sort;
pub mod time;
pub mod user;
pub mod user_list;
pub mod wall;
pub mod wall_post;

pub use bag::Bag;
pub use hash_map::HashMap;
pub use linked_list::LinkedList;
pub use list::List;
pub use queue::Queue;
pub use user::User;
pub use user_list::UserList;
pub use user_list::{FriendError, Suggestion, WallError};
pub use wall::{Wall, WallOrder};
pub use wall_post::{Comment, PostId, WallPost};
