//! One-off helper: `cargo run --example befriend -- <file> <username> <friend-username>...`
//! Makes <username> friends with each friend, and has each friend leave a
//! post on their wall so it isn't empty.
use social_network::UserList;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (path, user, friends) = (&args[0], &args[1], &args[2..]);
    let mut list = UserList::read_from_file(path).expect("load");
    for f in friends {
        list.send_friend_request(f, user).expect("request");
        list.accept_friend_request(user, f).expect("accept");
        let name = list.find_user(user).expect("user exists").name().to_string();
        list.post_on_wall(f, user, format!("Welcome to the network, {name}!")).expect("post");
    }
    list.write_to_file(path).expect("save");
    println!("{user} now has {} friends.", list.find_user(user).unwrap().friend_count());
}
