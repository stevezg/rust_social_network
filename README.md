# social_network

A Rust port of CS 104 Assignment 3: a tiny social network built on a
hand-written doubly linked list (no `std::collections`), with wall posts,
users, a user database, and a text-based menu that persists to a file.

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

Main menu: log in, create a user, or quit. Once logged in you can view your
wall, write a post, delete a post (by number), change your university or
password, or log out. Logging out saves everything to the data file, which
is created on first use.

## Test and lint

```sh
cargo test              # 18 unit tests (linked list, parsing, file round-trip)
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
  linked_list.rs  generic doubly linked list  (assignment part 2)
  wall_post.rs    WallPost                    (part 3)
  wall.rs         Wall = LinkedList<WallPost> (part 4)
  user.rs         User: name, password, university, Wall  (part 5)
  user_list.rs    UserList = LinkedList<User>, file I/O   (part 6)
  main.rs         text UI                     (part 7)
```

## Data file format

Plain text, one field per line, user blocks back to back:

```
USER
alice
hunter2
USC
POSTS 2
alice
second post
alice
first post
```

Posts are stored newest-first.
