//! Text-based front end for the social network.
//!
//! Usage: `social_network [data-file]` (defaults to `users.txt`).

use std::io::{self, BufRead, Write};

use social_network::{List, PostId, User, UserList, WallOrder};

const DEFAULT_DATA_FILE: &str = "users.txt";

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| DEFAULT_DATA_FILE.to_string());

    let mut users = match UserList::read_from_file(&path) {
        Ok(list) => list,
        Err(e) => {
            eprintln!("Failed to load {path}: {e}");
            std::process::exit(1);
        }
    };
    println!("Loaded {} user(s) from {path}.", users.len());

    let mut input = Input::new();
    main_menu(&mut input, &mut users, &path);
    println!("Goodbye.");
}

// ---------------------------------------------------------------------------
// Top-level menus
// ---------------------------------------------------------------------------

fn main_menu(input: &mut Input, users: &mut UserList, path: &str) {
    loop {
        println!();
        println!("=== Social Network ===");
        println!("  1. Log in");
        println!("  2. Create a new user");
        println!("  3. Quit");

        match input.choice("Choice: ", 1..=3) {
            Some(1) => log_in(input, users, path),
            Some(2) => create_user(input, users, path),
            Some(3) | None => return, // None = EOF on stdin
            Some(_) => unreachable!("choice() validated the range"),
        }
    }
}

fn log_in(input: &mut Input, users: &mut UserList, path: &str) {
    let Some(name) = input.nonempty("Name: ") else { return };
    let Some(password) = input.nonempty("Password: ") else { return };

    // Deliberately the same message for "no such user" and "wrong
    // password" so the login prompt doesn't leak which names exist.
    let Some(user) = users.authenticate(&name, &password) else {
        println!("Invalid name or password.");
        return;
    };

    println!("Welcome, {}!", user.name());
    let pending = user.pending_count();
    if pending > 0 {
        println!("You have {pending} pending friend request(s).");
    }

    // The session is keyed by name rather than holding a `&mut User`,
    // because friend operations need the whole list (see `Session`).
    Session { input, users, me: name }.run();

    // "When a user logs out, all the changes should be stored in the file."
    save(users, path);
}

fn create_user(input: &mut Input, users: &mut UserList, path: &str) {
    let Some(name) = input.nonempty("Choose a user name: ") else { return };
    if users.find_user(&name).is_some() {
        println!("Sorry, the name {name:?} is already taken.");
        return;
    }
    let Some(password) = input.nonempty("Choose a password: ") else { return };
    let Some(university) = input.nonempty("University: ") else { return };

    match users.add_user(User::new(name, password, university)) {
        Ok(()) => {
            println!("User created.");
            save(users, path);
        }
        // Can't happen: we checked the name above and nothing ran in
        // between. Handle it anyway rather than unwrap.
        Err(rejected) => println!("Could not create {:?}: name taken.", rejected.name()),
    }
}

fn save(users: &UserList, path: &str) {
    match users.write_to_file(path) {
        Ok(()) => println!("Saved to {path}."),
        Err(e) => eprintln!("WARNING: could not save to {path}: {e}"),
    }
}

// ---------------------------------------------------------------------------
// Logged-in session
// ---------------------------------------------------------------------------

/// Everything a logged-in user can do. Holds the whole `UserList` plus the
/// user's name; `self.me()` re-finds the `User` on demand. That lookup is
/// O(n), which is fine at this scale and buys us the ability to mutate two
/// users in one operation (friend requests) without fighting the borrow
/// checker.
struct Session<'a> {
    input: &'a mut Input,
    users: &'a mut UserList,
    me: String,
}

impl Session<'_> {
    fn me(&self) -> &User {
        self.users
            .find_user(&self.me)
            .expect("logged-in user cannot vanish mid-session")
    }

    fn me_mut(&mut self) -> &mut User {
        self.users
            .find_user_mut(&self.me)
            .expect("logged-in user cannot vanish mid-session")
    }

    fn run(&mut self) {
        loop {
            println!();
            println!("--- {} ---", self.me);
            println!("  1. My wall ({} posts)", self.me().wall().len());
            println!("  2. My friends ({}) — view walls, remove", self.me().friend_count());
            println!("  3. Search for users / send a friend request");
            println!("  4. Pending friend requests ({})", self.me().pending_count());
            println!("  5. Change my university");
            println!("  6. Change my password");
            println!("  7. Show my profile");
            println!("  8. Log out");

            match self.input.choice("Choice: ", 1..=8) {
                Some(1) => {
                    let me = self.me.clone();
                    self.view_wall(&me);
                }
                Some(2) => self.my_friends(),
                Some(3) => self.search_users(),
                Some(4) => self.pending_requests(),
                Some(5) => self.change_university(),
                Some(6) => self.change_password(),
                Some(7) => print!("{}", self.me()),
                Some(8) | None => return,
                Some(_) => unreachable!("choice() validated the range"),
            }
        }
    }

    // --- walls -----------------------------------------------------------

    /// Browse `owner`'s wall (your own or a friend's): read posts with their
    /// comments, write, comment, delete, and switch sort order. Every
    /// mutation goes through `UserList`, which enforces who may do what.
    fn view_wall(&mut self, owner: &str) {
        if let Err(e) = self.users.can_access_wall(&self.me, owner) {
            println!("Can't view that wall: {e}.");
            return;
        }
        let mut order = WallOrder::ByPostTime;
        loop {
            // Take a snapshot of post ids in display order. The user picks
            // by number; we translate to an id so the choice is unambiguous
            // no matter how the wall is sorted.
            let ids = self.print_wall(owner, order);

            println!();
            println!("  1. Write a post");
            println!("  2. Comment on a post");
            println!("  3. Delete a post");
            println!("  4. Delete a comment");
            println!("  5. Sort order (currently: {})", order.label());
            println!("  6. Back");
            match self.input.choice("Choice: ", 1..=6) {
                Some(1) => {
                    if let Some(text) = self.input.nonempty("Post: ") {
                        match self.users.post_on_wall(&self.me, owner, text) {
                            Ok(_) => println!("Posted."),
                            Err(e) => println!("Could not post: {e}."),
                        }
                    }
                }
                Some(2) => {
                    let Some(id) = self.pick_post(&ids, "Comment on post") else { continue };
                    if let Some(text) = self.input.nonempty("Comment: ") {
                        match self.users.add_comment(&self.me, owner, id, text) {
                            Ok(()) => println!("Comment added."),
                            Err(e) => println!("Could not comment: {e}."),
                        }
                    }
                }
                Some(3) => {
                    let Some(id) = self.pick_post(&ids, "Delete post") else { continue };
                    match self.users.delete_post(&self.me, owner, id) {
                        Ok(post) => println!("Deleted: {post}: {}", post.text()),
                        Err(e) => println!("Could not delete: {e}."),
                    }
                }
                Some(4) => {
                    let Some(id) = self.pick_post(&ids, "Delete a comment on post") else {
                        continue;
                    };
                    let n_comments = self
                        .users
                        .find_user(owner)
                        .and_then(|u| u.wall().post(id))
                        .map_or(0, |p| p.comment_count());
                    if n_comments == 0 {
                        println!("That post has no comments.");
                        continue;
                    }
                    let Some(c) = self
                        .input
                        .choice("Comment number (0 to cancel): ", 0..=n_comments)
                    else {
                        return;
                    };
                    if c == 0 {
                        continue;
                    }
                    match self.users.delete_comment(&self.me, owner, id, c - 1) {
                        Ok(comment) => println!("Deleted comment: {comment}"),
                        Err(e) => println!("Could not delete: {e}."),
                    }
                }
                Some(5) => {
                    println!("Sort by:");
                    for (i, o) in WallOrder::ALL.iter().enumerate() {
                        println!("  {}. {}", i + 1, o.label());
                    }
                    let Some(n) = self.input.choice("Choice: ", 1..=WallOrder::ALL.len()) else {
                        return;
                    };
                    order = WallOrder::ALL[n - 1];
                }
                Some(6) | None => return,
                Some(_) => unreachable!("choice() validated the range"),
            }
        }
    }

    /// Print `owner`'s wall in `order`; return the post ids in that order.
    fn print_wall(&self, owner: &str, order: WallOrder) -> List<PostId> {
        let mut ids = List::new();
        println!();
        let Some(user) = self.users.find_user(owner) else {
            println!("(user {owner:?} no longer exists)");
            return ids;
        };
        let wall = user.wall();
        let whose = if owner == self.me { "My".to_string() } else { format!("{owner}'s") };
        println!("=== {whose} wall — {} post(s), {} ===", wall.len(), order.label());
        if wall.is_empty() {
            println!("  (no posts yet)");
            return ids;
        }
        for (i, post) in wall.sorted(order).iter().enumerate() {
            ids.push_back(post.id());
            println!("{:>3}. {post}", i + 1);
            println!("     {}", post.text());
            for (j, c) in post.comments().enumerate() {
                println!("       {:>2}) {c}", j + 1);
            }
        }
        ids
    }

    /// Ask for a post number from the last printed listing; `None` if the
    /// user cancels, hits EOF, or the wall is empty.
    fn pick_post(&mut self, ids: &List<PostId>, verb: &str) -> Option<PostId> {
        if ids.is_empty() {
            println!("There are no posts.");
            return None;
        }
        let n = self
            .input
            .choice(&format!("{verb} number (0 to cancel): "), 0..=ids.len())?;
        if n == 0 {
            return None;
        }
        ids.get(n - 1).copied()
    }

    // --- friends ---------------------------------------------------------

    fn search_users(&mut self) {
        let Some(query) = self.input.nonempty("Search for name containing: ") else {
            return;
        };

        // Snapshot the matching names into our own List so the user can
        // pick by number. (Names, not `&User`s, so the borrow of `users`
        // ends here and we're free to mutate it below.)
        let hits: List<String> = self
            .users
            .search(&query, &self.me)
            .map(|u| u.name().to_string())
            .collect();

        if hits.is_empty() {
            println!("No users match {query:?}.");
            return;
        }
        println!("Found {} user(s):", hits.len());
        for (i, name) in hits.iter().enumerate() {
            let status = self.relationship(name);
            println!("  {:>3}. {name}{status}", i + 1);
        }

        let Some(n) = self
            .input
            .choice("Send a friend request to (0 to cancel): ", 0..=hits.len())
        else {
            return;
        };
        if n == 0 {
            return;
        }
        let target = hits.get(n - 1).expect("choice() validated the range");
        match self.users.send_friend_request(&self.me, target) {
            Ok(()) => println!("Friend request sent to {target}."),
            Err(e) => println!("Could not send request: {e}."),
        }
    }

    /// A short tag for search results so the user isn't left guessing.
    fn relationship(&self, other: &str) -> &'static str {
        let me = self.me();
        if me.is_friend(other) {
            "  (friend)"
        } else if me.has_request_from(other) {
            "  (has sent you a request)"
        } else if self
            .users
            .find_user(other)
            .is_some_and(|u| u.has_request_from(&self.me))
        {
            "  (request sent)"
        } else {
            ""
        }
    }

    fn pending_requests(&mut self) {
        loop {
            let requests: List<String> = self.me().pending_requests().cloned().collect();
            if requests.is_empty() {
                println!("No pending friend requests.");
                return;
            }

            println!("Pending friend requests:");
            for (i, name) in requests.iter().enumerate() {
                println!("  {:>3}. {name}", i + 1);
            }
            let Some(n) = self
                .input
                .choice("Which request? (0 to go back): ", 0..=requests.len())
            else {
                return;
            };
            if n == 0 {
                return;
            }
            let requester = requests.get(n - 1).expect("validated").clone();

            println!("  1. Accept");
            println!("  2. Decline");
            println!("  3. Leave it for now");
            match self.input.choice("Choice: ", 1..=3) {
                Some(1) => match self.users.accept_friend_request(&self.me, &requester) {
                    Ok(()) => println!("You and {requester} are now friends."),
                    Err(e) => println!("Could not accept: {e}."),
                },
                Some(2) => match self.users.decline_friend_request(&self.me, &requester) {
                    Ok(()) => println!("Declined {requester}'s request."),
                    Err(e) => println!("Could not decline: {e}."),
                },
                Some(3) => {}
                None => return,
                Some(_) => unreachable!("choice() validated the range"),
            }
        }
    }

    fn my_friends(&mut self) {
        loop {
            let friends: List<String> = self.me().friends().cloned().collect();
            if friends.is_empty() {
                println!("You have no friends yet. Try searching for some!");
                return;
            }

            println!("Your friends:");
            for (i, name) in friends.iter().enumerate() {
                let posts = self.users.find_user(name).map_or(0, |u| u.wall().len());
                println!("  {:>3}. {name}  ({posts} posts)", i + 1);
            }
            let Some(n) = self
                .input
                .choice("Pick a friend (0 to go back): ", 0..=friends.len())
            else {
                return;
            };
            if n == 0 {
                return;
            }
            let name = friends.get(n - 1).expect("validated").clone();

            println!("  1. View {name}'s wall");
            println!("  2. Remove {name} as a friend");
            println!("  3. Back");
            match self.input.choice("Choice: ", 1..=3) {
                Some(1) => self.view_wall(&name),
                Some(2) => {
                    let Some(confirm) = self.input.line(&format!("Really remove {name}? (y/N): "))
                    else {
                        return;
                    };
                    if !confirm.trim().eq_ignore_ascii_case("y") {
                        println!("Not removed.");
                        continue;
                    }
                    match self.users.remove_friend(&self.me, &name) {
                        Ok(()) => println!("Removed {name} from your friends."),
                        Err(e) => println!("Could not remove: {e}."),
                    }
                }
                Some(3) => {}
                None => return,
                Some(_) => unreachable!("choice() validated the range"),
            }
        }
    }

    // --- profile ---------------------------------------------------------

    fn change_university(&mut self) {
        if let Some(u) = self.input.nonempty("New university: ") {
            self.me_mut().set_university(u);
            println!("Updated.");
        }
    }

    fn change_password(&mut self) {
        let Some(current) = self.input.nonempty("Current password: ") else { return };
        if !self.me().check_password(&current) {
            println!("Incorrect password.");
            return;
        }
        let Some(new) = self.input.nonempty("New password: ") else { return };
        let Some(again) = self.input.nonempty("Repeat new password: ") else { return };
        if new != again {
            println!("Passwords did not match; not changed.");
            return;
        }
        self.me_mut().set_password(new);
        println!("Password changed.");
    }
}

// ---------------------------------------------------------------------------
// Input handling
// ---------------------------------------------------------------------------

/// Thin wrapper over stdin that never panics on bad input. Every method
/// returns `None` only on end-of-file, which callers treat as "quit".
struct Input {
    stdin: io::StdinLock<'static>,
}

impl Input {
    fn new() -> Self {
        Input {
            stdin: io::stdin().lock(),
        }
    }

    /// Print `prompt`, read one line, strip the newline.
    fn line(&mut self, prompt: &str) -> Option<String> {
        print!("{prompt}");
        // If flushing fails there's nothing sensible to do; keep going.
        let _ = io::stdout().flush();

        let mut buf = String::new();
        match self.stdin.read_line(&mut buf) {
            Ok(0) => {
                println!(); // tidy up the terminal after ^D
                None
            }
            Ok(_) => Some(buf.trim_end_matches(['\n', '\r']).to_string()),
            Err(_) => None,
        }
    }

    /// Like `line`, but re-prompts until the answer isn't blank.
    fn nonempty(&mut self, prompt: &str) -> Option<String> {
        loop {
            let s = self.line(prompt)?;
            let s = s.trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
            println!("Please enter something.");
        }
    }

    /// Re-prompts until the user types an integer within `range`.
    fn choice(&mut self, prompt: &str, range: std::ops::RangeInclusive<usize>) -> Option<usize> {
        loop {
            let s = self.line(prompt)?;
            match s.trim().parse::<usize>() {
                Ok(n) if range.contains(&n) => return Some(n),
                _ => println!(
                    "Please enter a number from {} to {}.",
                    range.start(),
                    range.end()
                ),
            }
        }
    }
}
