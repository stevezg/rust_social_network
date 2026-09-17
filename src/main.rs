//! Text-based front end for the social network.
//!
//! Usage: `social_network [data-file]` (defaults to `users.txt`).

use std::io::{self, BufRead, Write};

use social_network::{List, User, UserList};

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
            println!("  1. Show my wall");
            println!("  2. Write a new post");
            println!("  3. Delete a post");
            println!("  4. Search for users / send a friend request");
            println!("  5. Pending friend requests ({})", self.me().pending_count());
            println!("  6. My friends ({})", self.me().friend_count());
            println!("  7. Change my university");
            println!("  8. Change my password");
            println!("  9. Show my profile");
            println!(" 10. Log out");

            match self.input.choice("Choice: ", 1..=10) {
                Some(1) => self.show_wall(),
                Some(2) => self.write_post(),
                Some(3) => self.delete_post(),
                Some(4) => self.search_users(),
                Some(5) => self.pending_requests(),
                Some(6) => self.my_friends(),
                Some(7) => self.change_university(),
                Some(8) => self.change_password(),
                Some(9) => print!("{}", self.me()),
                Some(10) | None => return,
                Some(_) => unreachable!("choice() validated the range"),
            }
        }
    }

    // --- wall ------------------------------------------------------------

    fn show_wall(&self) {
        let wall = self.me().wall();
        println!("Wall ({} posts):", wall.len());
        print!("{wall}");
    }

    fn write_post(&mut self) {
        if let Some(text) = self.input.nonempty("Post: ") {
            self.me_mut().add_post(text);
            println!("Posted.");
        }
    }

    fn delete_post(&mut self) {
        let count = self.me().wall().len();
        if count == 0 {
            println!("You have no posts to delete.");
            return;
        }
        // The wall is a List, so "post number N" maps straight onto a
        // positional remove. Show the numbered list; 0 backs out.
        print!("{}", self.me().wall());
        let Some(n) = self
            .input
            .choice("Post number to delete (0 to cancel): ", 0..=count)
        else {
            return;
        };
        if n == 0 {
            return;
        }
        match self.me_mut().delete_post(n - 1) {
            Some(post) => println!("Deleted: {post}"),
            None => println!("No such post."),
        }
    }

    // --- friends ---------------------------------------------------------

    fn search_users(&mut self) {
        let Some(query) = self.input.nonempty("Search for name containing: ") else {
            return;
        };

        // Snapshot the matching names into our own List so the user can
        // pick by number. (Names, not `&User`s, so the borrow of `users`
        // ends here and we're free to mutate it below.)
        let mut hits: List<String> = List::new();
        for u in self.users.search(&query, &self.me) {
            hits.push_back(u.name().to_string());
        }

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
            let mut requests: List<String> = List::new();
            for name in self.me().pending_requests() {
                requests.push_back(name.clone());
            }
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
        let mut friends: List<String> = List::new();
        for name in self.me().friends() {
            friends.push_back(name.clone());
        }
        if friends.is_empty() {
            println!("You have no friends yet. Try searching for some!");
            return;
        }

        println!("Your friends:");
        for (i, name) in friends.iter().enumerate() {
            println!("  {:>3}. {name}", i + 1);
        }
        let Some(n) = self
            .input
            .choice("Remove a friend? (number, or 0 to go back): ", 0..=friends.len())
        else {
            return;
        };
        if n == 0 {
            return;
        }
        let name = friends.get(n - 1).expect("validated");
        let Some(confirm) = self.input.line(&format!("Remove {name} as a friend? (y/N): ")) else {
            return;
        };
        if !confirm.trim().eq_ignore_ascii_case("y") {
            println!("Not removed.");
            return;
        }
        match self.users.remove_friend(&self.me, name) {
            Ok(()) => println!("Removed {name} from your friends."),
            Err(e) => println!("Could not remove: {e}."),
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
