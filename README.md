# social_network

A Rust port of the CS 104 social network project (Assignments 3, 6, 8 and
11): a tiny social network built entirely on hand-written data structures
— doubly linked list, List, Bag, Queue, hash table, merge sort, SHA-1 —
with wall posts and comments, a friendship graph with requests, shortest
paths between people, friend suggestions, salted password hashing, and a
text-based menu that persists to a file.

## Prerequisites

Rust, installed via [rustup](https://rustup.rs):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"     # or open a new terminal
cargo --version
```

## Run it

```sh
cd ~/Documents/Code/learning/rust_social_network
cargo run                     # data is stored in ./users.txt
cargo run -- path/to/other.txt   # or pick a different data file
```

### Browser UI

The same `UserList` is also served by an Axum web binary. The HTML, CSS,
and JavaScript are compiled into the executable, so there is no Node or
frontend build step:

```sh
cargo run --bin web                              # ./users.txt on 127.0.0.1:3000
cargo run --bin web -- --data other.txt --port 4000
cargo run --bin web -- path/to/other.txt         # positional data file, like the CLI
```

Open [http://127.0.0.1:3000](http://127.0.0.1:3000). Log in with a
username and password, or create an account. The UI covers the same
actions as the text menu: walls and comments (with both sort orders),
search, friend requests, people you may know, degrees of separation, and
profile edits. Changes are written back to the data file after every
update. Sessions use an HTTP-only cookie.

`--bind ADDR` is also accepted if you need a different listen address.

Main menu: log in (with **username** and password), create a user, or
quit. Once logged in you can:

- browse your wall or a friend's wall, sorted by post time or by most
  recent activity; write posts, comment, delete posts (yours anywhere, or
  anyone's on your own wall) and delete your own comments
- search other users by name (case-insensitive substring) and send a
  friend request to one of the results
- review pending friend requests and accept, decline, or leave each one
- list your friends, view their walls, see mutual friends, remove one
- **People you may know** — friends-of-friends ranked by how many friends
  you share, with one-key friend requests
- **Degrees of separation** — type a username or name and get the shortest
  chain of friendships from you to them (or learn you're not connected)
- change your university or password, view your profile, log out

Logging out saves everything to the data file, which is created on first
use.

## Seed data

`users.txt` ships with a generated network of ~40 people. **Every seeded
account's password is `pw`.** Good accounts to try:

| Username | Password | |
|---|---|---|
| `trent.garcia` | `pw` | 8 posts, 11 friends |
| `dave.grant` | `pw` | 7 posts, 16 friends |
| `sven.dubois` | `pw` | 7 posts, 15 friends |

(Freshly generated seeds use shorter handles like `tgarcia`; the seeder
prints a good one to try.)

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
cargo test              # 52 library unit tests, plus web/API tests for the `web` binary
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
  queue.rs        FIFO queue, used by breadth-first search
  hash_map.rs     hash table (separate chaining, FNV-1a), the Dictionary ADT (HW11 part 4)
  sort.rs         merge sort over List, comparator passed as a closure (HW8 part 4)
  sha1.rs         SHA-1 from the spec                  (HW11 part 3)
  password.rs     salted SHA-1 password storage and verification
  time.rs         epoch timestamps and a UTC formatter
  wall_post.rs    WallPost (author, wall owner, time, text, List<Comment>) and Comment
  wall.rs         Wall = List<WallPost>, addressed by id; WallOrder comparators
  user.rs         User: username (unique key), name, password hash, university, Wall, Bag<friend>, Bag<request>
  user_list.rs    UserList = HashMap<username, User>; search; friend graph; BFS shortest path;
                  suggestions; wall ops with permission checks; file I/O
  main.rs         text UI
  bin/seed.rs     data generator
  bin/web.rs      Axum JSON API + embedded browser UI
  web_ui/         HTML/CSS/JS served from the `web` binary
```

Permission rules (enforced in `UserList`): you can read and write a wall
if it's yours or a friend's; you can delete a post you wrote or any post on
your own wall; you can delete only your own comments. Timestamps are shown
in UTC.

Passwords are never stored or displayed: the file holds `salt:sha1(salt:password)`
and login re-hashes the attempt and compares. (SHA-1 is what the assignment
asks for; a real system would use a slow hash such as argon2 — see
`src/password.rs`.)

Friendships are an undirected graph stored as adjacency lists: each `User`
holds a `Bag` of friend names, and `UserList` is responsible for keeping
the two directions in sync (it's the only type that can reach both users).
Pending requests are directed — only the recipient holds one.

## Data file format

Plain text, one field per line, user blocks back to back:

```
USER v2
alice                      ← username (unique key)
Alice Adler                ← display name
5f1c…:9a3b…                ← salt:sha1 — never the password
USC
FRIENDS 1
bob                        ← usernames throughout
REQUESTS 1
tommy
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

Users are written sorted by username so the file is deterministic. Posts
are stored newest-first; comments oldest-first.

Files from every earlier version still load and are upgraded on the next
save: a plain `USER` header means a pre-username record, whose username is
derived from the real name (`Tommy Trojan` → `tommy.trojan`), whose
plaintext password is hashed, and whose name-based references are rewritten
to usernames. Missing sections are treated as empty and two-line posts get
synthetic timestamps.
