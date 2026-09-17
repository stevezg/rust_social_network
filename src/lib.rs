//! A tiny social network built on a hand-rolled doubly linked list.
//!
//! Layering, bottom to top:
//!
//! * [`linked_list::LinkedList`] — the generic container everything sits on.
//! * [`wall_post::WallPost`]     — one post.
//! * [`wall::Wall`]              — a `LinkedList<WallPost>`.
//! * [`user::User`]              — credentials + profile + a `Wall`.
//! * [`user_list::UserList`]     — a `LinkedList<User>` that can load/save itself to a file.
//!
//! The binary in `main.rs` is just a menu on top of `UserList`.

pub mod linked_list;
pub mod user;
pub mod user_list;
pub mod wall;
pub mod wall_post;

pub use linked_list::LinkedList;
pub use user::User;
pub use user_list::UserList;
pub use wall::Wall;
pub use wall_post::WallPost;
