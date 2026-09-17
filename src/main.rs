//! Text-based front end for the social network.
//!
//! Usage: `social_network [data-file]` (defaults to `users.txt`).

use std::io::{self, BufRead, Write};

use social_network::{User, UserList};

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
// Menus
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
    user_menu(input, user);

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

fn user_menu(input: &mut Input, user: &mut User) {
    loop {
        println!();
        println!("--- {} ---", user.name());
        println!("  1. Show my wall");
        println!("  2. Write a new post");
        println!("  3. Delete a post");
        println!("  4. Change my university");
        println!("  5. Change my password");
        println!("  6. Show my profile");
        println!("  7. Log out");

        match input.choice("Choice: ", 1..=7) {
            Some(1) => {
                println!("Wall ({} posts):", user.wall().len());
                print!("{}", user.wall());
            }
            Some(2) => {
                if let Some(text) = input.nonempty("Post: ") {
                    user.add_post(text);
                    println!("Posted.");
                }
            }
            Some(3) => delete_post(input, user),
            Some(4) => {
                if let Some(u) = input.nonempty("New university: ") {
                    user.set_university(u);
                    println!("Updated.");
                }
            }
            Some(5) => change_password(input, user),
            Some(6) => print!("{user}"),
            Some(7) | None => return,
            Some(_) => unreachable!("choice() validated the range"),
        }
    }
}

fn delete_post(input: &mut Input, user: &mut User) {
    let count = user.wall().len();
    if count == 0 {
        println!("You have no posts to delete.");
        return;
    }
    // Show the numbered list so the user can pick by number; 0 backs out.
    print!("{}", user.wall());
    let Some(n) = input.choice("Post number to delete (0 to cancel): ", 0..=count) else {
        return;
    };
    if n == 0 {
        return;
    }
    match user.delete_post(n - 1) {
        Some(post) => println!("Deleted: {post}"),
        None => println!("No such post."),
    }
}

fn change_password(input: &mut Input, user: &mut User) {
    let Some(current) = input.nonempty("Current password: ") else { return };
    if !user.check_password(&current) {
        println!("Incorrect password.");
        return;
    }
    let Some(new) = input.nonempty("New password: ") else { return };
    let Some(again) = input.nonempty("Repeat new password: ") else { return };
    if new != again {
        println!("Passwords did not match; not changed.");
        return;
    }
    user.set_password(new);
    println!("Password changed.");
}

fn save(users: &UserList, path: &str) {
    match users.write_to_file(path) {
        Ok(()) => println!("Saved to {path}."),
        Err(e) => eprintln!("WARNING: could not save to {path}: {e}"),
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
