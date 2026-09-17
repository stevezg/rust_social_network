# social_network

A Rust port of the CS 104 social network project (Assignments 3 and 6): a
tiny social network built on a hand-written doubly linked list (no
`std::collections`), with List and Bag ADTs on top, wall posts, users, a
friendship graph with pending requests, and a text-based menu that
persists to a file.

## Prerequisites

Rust, installed via [rustup](https://rustup.rs):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"     # or open a new terminal
cargo --version
```

## Run it

```sh
cd ~/Documents/Code/learning/social_network
cargo run                     # data is stored in ./users.txt
cargo run -- path/to/other.txt   # or pick a different data file
```

Main menu: log in, create a user, or quit. Once logged in you can:

- view your wall, write a post, delete a post (by number)
- search other users by name (case-insensitive substring) and send a
  friend request to one of the results
- review pending friend requests and accept, decline, or leave each one
- list your friends and remove one
- change your university or password, view your profile, log out

Logging out saves everything to the data file, which is created on first
use.

## Test and lint

```sh
cargo test              # 26 unit tests (containers, parsing, friend graph, file round-trip)
cargo clippy --all-targets
```

Optional, to check the `unsafe` code in the linked list under Miri
(requires nightly and a fair bit of memory):

```sh
rustup toolchain install nightly -c miri
cargo +nightly miri test linked_list
```

## Layout

```
src/
  lib.rs          module tree and re-exports
  linked_list.rs  generic doubly linked list (raw pointers, the only `unsafe`)
  list.rs         List ADT: ordered, positional        (HW6 part 2)
  bag.rs          Bag ADT: unordered                   (HW6 part 2)
  wall_post.rs    WallPost
  wall.rs         Wall = List<WallPost>
  user.rs         User: credentials, university, Wall, Bag<friend>, Bag<request>
  user_list.rs    UserList = Bag<User>; search; friend-graph ops; file I/O
  main.rs         text UI
```

Friendships are an undirected graph stored as adjacency lists: each `User`
holds a `Bag` of friend names, and `UserList` is responsible for keeping
the two directions in sync (it's the only type that can reach both users).
Pending requests are directed — only the recipient holds one.

## Data file format

Plain text, one field per line, user blocks back to back:

```
USER
alice
hunter2
USC
FRIENDS 1
bob
REQUESTS 1
Tommy Trojan
POSTS 2
alice
second post
alice
first post
```

Posts are stored newest-first. Files from the HW3 version (without the
`FRIENDS`/`REQUESTS` sections) still load; they are upgraded to the new
format on the next save.
