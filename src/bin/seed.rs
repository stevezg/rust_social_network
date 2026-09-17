//! Generate a populated data file for the social network.
//!
//! Defaults produce a small, browsable network (40 people, ~8 friends each,
//! a few posts and comments each). Assignment 8 part (5) wants 10,000
//! users with about 100 friends each:
//!
//!     cargo run --release --bin seed -- --users 10000 --friends 100 --out big.txt
//!
//! Every generated account has the password `pw`. Usernames look like
//! `tgarcia`, `tgarcia2`, …; real names may repeat, as in life.
//!
//! Randomness comes from a tiny xorshift generator rather than the `rand`
//! crate — keeping to the project's no-dependencies spirit, and making runs
//! reproducible via `--seed`.

use std::process::exit;
use std::time::Instant;

use social_network::{time, Comment, HashMap, User, UserList, WallPost};

const PASSWORD: &str = "pw";
const DAY: u64 = 86_400;

fn main() {
    let opts = match Options::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("{msg}\n\n{USAGE}");
            exit(2);
        }
    };

    if std::path::Path::new(&opts.out).exists() && !opts.force {
        eprintln!("{} already exists; pass --force to overwrite it.", opts.out);
        exit(1);
    }

    let started = Instant::now();
    let mut rng = Rng::new(opts.seed);
    let list = generate(&opts, &mut rng);
    let built = started.elapsed();

    if let Err(e) = list.write_to_file(&opts.out) {
        eprintln!("could not write {}: {e}", opts.out);
        exit(1);
    }

    let (posts, comments, edges) = list.iter().fold((0, 0, 0), |(p, c, e), u| {
        (
            p + u.wall().len(),
            c + u.wall().iter().map(|post| post.comment_count()).sum::<usize>(),
            e + u.friend_count(),
        )
    });
    println!(
        "Wrote {} users, {} friendships, {posts} posts, {comments} comments to {} \
         (built in {:.2?}, total {:.2?}).",
        list.len(),
        edges / 2,
        opts.out,
        built,
        started.elapsed()
    );
    let example = list.iter().max_by_key(|u| u.wall().len() + u.friend_count());
    if let Some(u) = example {
        println!(
            "Every account's password is {PASSWORD:?}. Try logging in as {:?} ({}).",
            u.username(),
            u.name()
        );
    }
}

// ---------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------

fn generate(opts: &Options, rng: &mut Rng) -> UserList {
    let (names, usernames) = identities(opts.users, rng);
    let now = time::now();

    // Build in a Vec and refer to people by index while wiring the graph;
    // `names` below is what goes into the data (usernames), since that's
    // how users reference each other.
    let mut users: Vec<User> = names
        .iter()
        .zip(&usernames)
        .map(|(n, u)| User::new(u.clone(), n.clone(), PASSWORD, rng.pick(UNIVERSITIES)))
        .collect();
    let names = usernames;

    // Friendships: an undirected graph, each node aiming for `friends`
    // edges. Capped attempts so tiny networks can't loop forever.
    let n = users.len();
    if n > 1 {
        for i in 0..n {
            let mut attempts = 0;
            while users[i].friend_count() < opts.friends && attempts < opts.friends * 4 {
                attempts += 1;
                let j = rng.below(n);
                if j == i || users[i].is_friend(&names[j]) {
                    continue;
                }
                users[i].add_friend(&names[j]);
                users[j].add_friend(&names[i]);
            }
        }

        // A few pending requests so that menu isn't empty either.
        for _ in 0..(n / 4).max(1) {
            let (a, b) = (rng.below(n), rng.below(n));
            if a != b && !users[a].is_friend(&names[b]) && !users[a].has_request_from(&names[b]) {
                users[b].add_request(&names[a]);
            }
        }
    }

    // Posts: on own wall or a friend's, back-dated within the last 90 days,
    // each with 0–3 comments from people allowed to comment (owner/friends).
    for i in 0..n {
        let friends: Vec<String> = users[i].friends().cloned().collect();
        let count = rng.range(opts.posts as u64 / 2, opts.posts as u64 * 3 / 2 + 1);
        for _ in 0..count {
            let owner_idx = if friends.is_empty() || rng.below(10) < 6 {
                i
            } else {
                index_of(&names, rng.pick_owned(&friends))
            };
            let ts = now - rng.range(0, 90 * DAY);
            let mut post = WallPost::at(&names[i], &names[owner_idx], rng.pick(POSTS), ts);

            let commenters: Vec<String> = users[owner_idx].friends().cloned().collect();
            for k in 0..rng.below(4) {
                let who = if commenters.is_empty() || rng.below(3) == 0 {
                    names[owner_idx].clone()
                } else {
                    rng.pick_owned(&commenters)
                };
                let cts = ts + (k as u64 + 1) * rng.range(60, 3 * DAY);
                post.add_comment(Comment::at(who, rng.pick(COMMENTS), cts.min(now)));
            }
            users[owner_idx].wall_mut().add_post(post);
        }
    }

    let mut list = UserList::new();
    for u in users {
        // names are unique by construction; add_user's own check is O(n)
        // so at 10k users this loop is quadratic but still well under a second
        if list.add_user(u).is_err() {
            unreachable!("names were deduplicated");
        }
    }
    list
}

fn index_of(names: &[String], name: String) -> usize {
    names.iter().position(|n| *n == name).expect("friend names come from `names`")
}

/// `count` (real name, username) pairs. Real names are drawn freely and
/// may repeat; usernames are first-initial + last-name, made unique with a
/// numeric suffix. Uniqueness is tracked with our own `HashMap`.
fn identities(count: usize, rng: &mut Rng) -> (Vec<String>, Vec<String>) {
    let mut names = Vec::with_capacity(count);
    let mut usernames = Vec::with_capacity(count);
    let mut taken: HashMap<String, ()> = HashMap::new();
    while names.len() < count {
        let first = rng.pick(FIRST_NAMES);
        let last = rng.pick(LAST_NAMES);
        let base: String = first
            .chars()
            .take(1)
            .chain(last.chars())
            .filter(char::is_ascii_alphanumeric)
            .flat_map(char::to_lowercase)
            .collect();
        let mut candidate = base.clone();
        let mut k = 2;
        while taken.contains_key(&candidate) {
            candidate = format!("{base}{k}");
            k += 1;
        }
        taken.insert(candidate.clone(), ());
        names.push(format!("{first} {last}"));
        usernames.push(candidate);
    }
    (names, usernames)
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

const USAGE: &str = "\
usage: seed [--users N] [--friends K] [--posts P] [--out FILE] [--seed S] [--force]
  --users N     number of accounts            (default 40)
  --friends K   target friends per account    (default 8)
  --posts P     average posts per account     (default 4)
  --out FILE    where to write                (default users.txt)
  --seed S      RNG seed for reproducibility  (default 1)
  --force       overwrite FILE if it exists";

struct Options {
    users: usize,
    friends: usize,
    posts: usize,
    out: String,
    seed: u64,
    force: bool,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut o = Options {
            users: 40,
            friends: 8,
            posts: 4,
            out: "users.txt".to_string(),
            seed: 1,
            force: false,
        };
        while let Some(flag) = args.next() {
            let mut value = |name: &str| {
                args.next()
                    .ok_or_else(|| format!("{name} needs a value"))
            };
            match flag.as_str() {
                "--users" => o.users = num(value("--users")?)?,
                "--friends" => o.friends = num(value("--friends")?)?,
                "--posts" => o.posts = num(value("--posts")?)?,
                "--seed" => o.seed = num(value("--seed")?)?,
                "--out" => o.out = value("--out")?,
                "--force" => o.force = true,
                "-h" | "--help" => return Err("".to_string()),
                other => return Err(format!("unknown option {other:?}")),
            }
        }
        if o.users == 0 {
            return Err("--users must be at least 1".to_string());
        }
        Ok(o)
    }
}

fn num<T: std::str::FromStr>(s: String) -> Result<T, String> {
    s.parse().map_err(|_| format!("not a number: {s:?}"))
}

// ---------------------------------------------------------------------------
// RNG
// ---------------------------------------------------------------------------

/// xorshift64*: tiny, fast, good enough for test data.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `[0, n)`.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// Uniform in `[lo, hi)` seconds; returns `lo` if the range is empty.
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        if hi <= lo {
            lo
        } else {
            lo + self.next() % (hi - lo)
        }
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    fn pick_owned(&mut self, items: &[String]) -> String {
        items[self.below(items.len())].clone()
    }
}

// ---------------------------------------------------------------------------
// Vocabulary
// ---------------------------------------------------------------------------

const FIRST_NAMES: &[&str] = &[
    "Alice", "Bob", "Carol", "Dave", "Eve", "Frank", "Grace", "Heidi", "Ivan", "Judy",
    "Mallory", "Niaj", "Olivia", "Peggy", "Quentin", "Rupert", "Sybil", "Trent", "Uma",
    "Victor", "Wendy", "Xavier", "Yolanda", "Zed", "Tommy", "Priya", "Wei", "Amara",
    "Diego", "Fatima", "Hiro", "Ingrid", "Kwame", "Leila", "Mateo", "Nadia", "Omar",
    "Rosa", "Sven", "Tariq", "Yuki", "Zara", "Aiden", "Bea", "Caleb", "Dana", "Eli",
    "Farah", "Gus", "Hana", "Isaac", "Jun", "Kira", "Luca", "Mona", "Noor", "Otto",
    "Pia", "Ravi", "Sol",
];

const LAST_NAMES: &[&str] = &[
    "Trojan", "Smith", "Garcia", "Nguyen", "Kim", "Patel", "Okafor", "Rossi", "Silva",
    "Ivanov", "Tanaka", "Müller", "Dubois", "Haddad", "Larsen", "Novak", "Osei",
    "Quinn", "Reyes", "Singh", "Torres", "Underwood", "Vance", "Walsh", "Xu",
    "Yamamoto", "Zhang", "Adler", "Brooks", "Castillo", "Dorsey", "Ellis", "Fischer",
    "Grant", "Hughes", "Iqbal", "Jensen", "Kowalski", "Lindqvist", "Moreau", "Nakamura",
    "Oyelaran", "Park", "Ramirez", "Sato", "Thompson", "Uddin", "Vogel", "Wright",
    "Young", "Zimmerman", "Abebe", "Bianchi", "Chen", "Delgado", "Eriksson", "Fontaine",
    "Gupta", "Hoffmann", "Ito",
];

const UNIVERSITIES: &[&str] = &[
    "USC", "UCLA", "Stanford", "Berkeley", "Caltech", "MIT", "CMU", "UW", "UT Austin",
    "Georgia Tech", "Michigan", "Cornell", "UIUC", "Waterloo", "Oxford", "ETH Zürich",
];

const POSTS: &[&str] = &[
    "Just finished my data structures homework. Linked lists forever.",
    "Anyone else think the midterm was harder than expected?",
    "Coffee count today: 4. Send help.",
    "Finally got my Makefile working. Small victories.",
    "Who's going to the game this weekend?",
    "Segfault at 2am. Classic.",
    "Reminder: the project checkpoint is due Friday!",
    "Best study spot on campus? Asking for a friend.",
    "I think I finally understand pointers. Maybe.",
    "Anyone want to form a study group for the final?",
    "The library was completely full today. Wild.",
    "Hot take: merge sort > quick sort.",
    "Happy birthday to me! 🎉",
    "Just discovered valgrind. Where has it been all my life?",
    "Lab today was actually fun for once.",
    "Anyone have notes from Tuesday's lecture?",
    "Pizza in the CS lounge, come quick.",
    "Officially done with recursion. It was recursion all along.",
    "Rainy day = perfect debugging weather.",
    "Three exams in two days. Wish me luck.",
    "New personal record: 0 compiler warnings.",
    "Does anyone actually understand templates?",
    "Weekend plans: sleep. That's it. That's the plan.",
    "Just submitted the assignment with 3 minutes to spare.",
];

const COMMENTS: &[&str] = &[
    "Same!!",
    "Haha, been there.",
    "Congrats!",
    "I'm in, count me in.",
    "Which room?",
    "Send me the notes?",
    "Nice one.",
    "This is so relatable.",
    "Good luck!",
    "Strong disagree, quick sort all the way.",
    "😂",
    "Wait, it's due Friday??",
    "Try turning it off and on again.",
    "Let's study together this weekend.",
    "Legend.",
    "lol",
];
