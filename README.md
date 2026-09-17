# social_network

A Rust port of the CS 104 social network project (Assignments 3, 6 and 8):
a tiny social network built on a hand-written doubly linked list (no
`std::collections`), with List and Bag ADTs and a merge sort on top; wall
posts with comments, a friendship graph with pending requests, posting on
friends' walls, and a text-based menu that persists to a file.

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

- browse your wall or a friend's wall, sorted by post time or by most
  recent activity; write posts, comment, delete posts (yours anywhere, or
  anyone's on your own wall) and delete your own comments
- search other users by name (case-insensitive substring) and send a
  friend request to one of the results
- review pending friend requests and accept, decline, or leave each one
- list your friends, view their walls, remove one
- change your university or password, view your profile, log out

Logging out saves everything to the data file, which is created on first
use.

## Seed data

`users.txt` ships with a generated network of ~40 people. **Every seeded
account's password is `pw`.** Good accounts to try:

| Name | Password | |
|---|---|---|
| `Trent Garcia` | `pw` | 8 posts, 10 friends |
| `Dave Grant` | `pw` | 7 posts, 15 friends |
| `Sven Dubois` | `pw` | 7 posts, 14 friends |

A brand-new account you create yourself starts with no friends and no
posts — search for people (option 3) and send requests, or log in as one
of the seeded users to see a full wall.

To regenerate, or to build the 10,000-user network Assignment 8 asks for:

```sh
cargo run --bin seed -- --force                       # small, default
cargo run --release --bin seed -- --users 10000 --friends 100 --out big.txt
cargo run --release -- big.txt                        # ~0.3 s to load
```

`seed --help` lists the options (`--users`, `--friends`, `--posts`,
`--seed`, `--out`, `--force`).

## Test and lint

```sh
cargo test              # 38 unit tests (containers, sort, parsing, permissions, file round-trip)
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
  sort.rs         merge sort over List, comparator passed as a closure (HW8 part 4)
  time.rs         epoch timestamps and a UTC formatter
  wall_post.rs    WallPost (author, wall owner, time, text, List<Comment>) and Comment
  wall.rs         Wall = List<WallPost>, addressed by id; WallOrder comparators
  user.rs         User: credentials, university, Wall, Bag<friend>, Bag<request>
  user_list.rs    UserList = Bag<User>; search; friend-graph and wall ops with permission checks; file I/O
  main.rs         text UI
  bin/seed.rs     data generator
```

Permission rules (enforced in `UserList`): you can read and write a wall
if it's yours or a friend's; you can delete a post you wrote or any post on
your own wall; you can delete only your own comments. Timestamps are shown
in UTC.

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
POSTS 1
POST 3 1758067200          ← id, seconds since epoch
bob                        ← author
alice                      ← whose wall
hey alice                  ← text
COMMENTS 1
alice                      ← comment author
1758070800                 ← comment time
hi bob                     ← comment text
```

Posts are stored newest-first; comments oldest-first. Files from the HW3
and HW6 versions still load (missing sections are treated as empty, and
two-line posts get synthetic timestamps); they are upgraded on the next
save.
