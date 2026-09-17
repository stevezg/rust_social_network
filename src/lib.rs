//! A tiny social network built on a hand-rolled doubly linked list.
//!
//! Layering, bottom to top:
//!
//! * [`linked_list::LinkedList`] — the generic container everything sits on.
//! * [`list::List`]              — ordered, positional ADT over the linked list.
//! * [`bag::Bag`]                — unordered ADT over the linked list.
//! * [`wall_post::WallPost`]     — one post.
//! * [`wall::Wall`]              — a `List<WallPost>`.
//! * [`user::User`]              — credentials, profile, a `Wall`, and `Bag`s of friends and pending requests.
//! * [`user_list::UserList`]     — a `Bag<User>` that can load/save itself to a file, and that owns the
//!   friendship-graph operations (they touch two users at once).
//!
//! The binary in `main.rs` is just a menu on top of `UserList`.

pub mod bag;
pub mod linked_list;
pub mod list;
pub mod user;
pub mod user_list;
pub mod wall;
pub mod wall_post;

pub use bag::Bag;
pub use linked_list::LinkedList;
pub use list::List;
pub use user::User;
pub use user_list::UserList;
pub use wall::Wall;
pub use wall_post::WallPost;
