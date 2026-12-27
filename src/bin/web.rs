//! Browser front end for the social network.
//!
//! Serves a JSON API and a single-page UI embedded in the binary, so
//! `cargo run --bin web` needs no Node toolchain or extra asset server.
//!
//! Usage:
//!     web [data-file]
//!     web [--data FILE] [--port PORT] [--bind ADDR]
//!
//! Defaults: `./users.txt` and `127.0.0.1:3000`.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use social_network::user::{normalize_username, valid_username};
use social_network::{FriendError, User, UserList, WallError, WallOrder, time};

const DEFAULT_DATA_FILE: &str = "users.txt";
const DEFAULT_BIND: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 3000;
const SESSION_COOKIE: &str = "sn_session";
const SUGGESTION_LIMIT: usize = 12;
const INDEX_HTML: &str = include_str!("../web_ui/index.html");
const APP_CSS: &str = include_str!("../web_ui/app.css");
const APP_JS: &str = include_str!("../web_ui/app.js");

const USAGE: &str = "\
usage: web [data-file] [--data FILE] [--port PORT] [--bind ADDR]
  data-file     path to the user database     (default users.txt)
  --data FILE   same as the positional path
  --port PORT   TCP port                      (default 3000)
  --bind ADDR   bind address                  (default 127.0.0.1)
  -h, --help    show this help";

#[derive(Clone)]
struct AppState {
    inner: Arc<Inner>,
}

struct Inner {
    users: Mutex<UserList>,
    sessions: Mutex<HashMap<String, String>>,
    data_path: PathBuf,
}

#[tokio::main]
async fn main() {
    let opts = match Options::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(msg) => {
            if msg.is_empty() {
                println!("{USAGE}");
                return;
            }
            eprintln!("{msg}\n\n{USAGE}");
            std::process::exit(2);
        }
    };

    let users = match UserList::read_from_file(&opts.data) {
        Ok(list) => list,
        Err(e) => {
            eprintln!("Failed to load {}: {e}", opts.data);
            std::process::exit(1);
        }
    };
    println!("Loaded {} user(s) from {}.", users.len(), opts.data);

    let state = AppState::new(users, PathBuf::from(&opts.data));
    let app = router(state);

    let addr: SocketAddr = format!("{}:{}", opts.bind, opts.port)
        .parse()
        .unwrap_or_else(|_| {
            eprintln!("invalid bind address {}:{}", opts.bind, opts.port);
            std::process::exit(2);
        });
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|e| {
            eprintln!("could not bind {addr}: {e}");
            std::process::exit(1);
        });
    println!("Web UI listening on http://{addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/app.css", get(app_css))
        .route("/app.js", get(app_js))
        .route("/api/health", get(health))
        .route("/api/register", post(register))
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/me", get(me).patch(update_me))
        .route("/api/users/{username}", get(user_card))
        .route("/api/wall/{owner}", get(get_wall))
        .route("/api/wall/{owner}/posts", post(create_post))
        .route("/api/wall/{owner}/posts/{id}", delete(remove_post))
        .route(
            "/api/wall/{owner}/posts/{id}/comments",
            post(create_comment),
        )
        .route(
            "/api/wall/{owner}/posts/{id}/comments/{index}",
            delete(remove_comment),
        )
        .route("/api/search", get(search_users))
        .route("/api/friends", get(list_friends))
        .route("/api/friends/{username}", delete(unfriend))
        .route("/api/friends/{username}/mutual", get(mutual_friends))
        .route("/api/requests", get(list_requests).post(send_request))
        .route("/api/requests/{username}/accept", post(accept_request))
        .route("/api/requests/{username}/decline", post(decline_request))
        .route("/api/suggestions", get(suggestions))
        .route("/api/path", get(shortest_path))
        .with_state(state)
}

impl AppState {
    fn new(users: UserList, data_path: PathBuf) -> Self {
        AppState {
            inner: Arc::new(Inner {
                users: Mutex::new(users),
                sessions: Mutex::new(HashMap::new()),
                data_path,
            }),
        }
    }

    fn lock_users(&self) -> MutexGuard<'_, UserList> {
        self.inner
            .users
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_sessions(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn persist_locked(&self, users: &UserList) -> Result<(), ApiError> {
        write_atomic(&self.inner.data_path, users).map_err(|e| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("could not save {}: {e}", self.inner.data_path.display()),
            )
        })
    }

    fn username_for(&self, headers: &HeaderMap) -> Option<String> {
        let token = cookie_value(headers, SESSION_COOKIE)?;
        self.lock_sessions().get(&token).cloned()
    }

    fn require_user(&self, headers: &HeaderMap) -> Result<String, ApiError> {
        let username = self
            .username_for(headers)
            .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "please log in"))?;
        if self.lock_users().find_user(&username).is_none() {
            return Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "session is no longer valid",
            ));
        }
        Ok(username)
    }

    fn start_session(&self, username: &str) -> String {
        let token = new_token();
        self.lock_sessions()
            .insert(token.clone(), username.to_string());
        token
    }

    fn end_session(&self, headers: &HeaderMap) {
        if let Some(token) = cookie_value(headers, SESSION_COOKIE) {
            self.lock_sessions().remove(&token);
        }
    }
}

// ---------------------------------------------------------------------------
// Static assets
// ---------------------------------------------------------------------------

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn app_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], APP_CSS)
}

async fn app_js() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        APP_JS,
    )
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { ok: true })
}

// ---------------------------------------------------------------------------
// Auth & profile
// ---------------------------------------------------------------------------

async fn register(
    State(state): State<AppState>,
    Json(body): Json<RegisterBody>,
) -> Result<Response, ApiError> {
    let username = normalize_username(&body.username);
    if !valid_username(&username) {
        return Err(ApiError::bad_request(
            "Usernames are 1–32 characters: letters, digits, '.', '_' or '-'.",
        ));
    }
    let name = body.name.trim();
    let password = body.password.trim();
    let university = body.university.trim();
    if name.is_empty() || password.is_empty() || university.is_empty() {
        return Err(ApiError::bad_request(
            "Name, password, and university are required.",
        ));
    }

    let profile = {
        let mut users = state.lock_users();
        if users.find_user(&username).is_some() {
            return Err(ApiError::bad_request(format!(
                "Sorry, @{username} is already taken."
            )));
        }
        users
            .add_user(User::new(&username, name, password, university))
            .map_err(|rejected| {
                ApiError::bad_request(format!("Could not create @{}: taken.", rejected.username()))
            })?;
        state.persist_locked(&users)?;
        profile_of(&users, &username)?
    };

    let token = state.start_session(&username);
    Ok(with_session_cookie(Json(profile).into_response(), &token))
}

async fn login(
    State(state): State<AppState>,
    Json(body): Json<LoginBody>,
) -> Result<Response, ApiError> {
    let username = normalize_username(&body.username);
    let password = body.password;
    let profile = {
        let mut users = state.lock_users();
        if users.authenticate(&username, &password).is_none() {
            return Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "Invalid username or password.",
            ));
        }
        profile_of(&users, &username)?
    };
    let token = state.start_session(&username);
    Ok(with_session_cookie(Json(profile).into_response(), &token))
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    state.end_session(&headers);
    let mut response = Json(OkResponse { ok: true }).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static("sn_session=; HttpOnly; Path=/; SameSite=Lax; Max-Age=0"),
    );
    response
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Profile>, ApiError> {
    let username = state.require_user(&headers)?;
    let users = state.lock_users();
    Ok(Json(profile_of(&users, &username)?))
}

async fn update_me(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UpdateMeBody>,
) -> Result<Json<Profile>, ApiError> {
    let username = state.require_user(&headers)?;
    let mut users = state.lock_users();

    if let Some(university) = body.university.as_deref() {
        let university = university.trim();
        if university.is_empty() {
            return Err(ApiError::bad_request("University cannot be empty."));
        }
        let user = users
            .find_user_mut(&username)
            .ok_or_else(|| ApiError::unauthorized("session is no longer valid"))?;
        user.set_university(university);
    }

    if let Some(new_password) = body.new_password.as_deref() {
        let new_password = new_password.trim();
        if new_password.is_empty() {
            return Err(ApiError::bad_request("New password cannot be empty."));
        }
        let current = body.current_password.as_deref().unwrap_or("");
        let user = users
            .find_user(&username)
            .ok_or_else(|| ApiError::unauthorized("session is no longer valid"))?;
        if !user.check_password(current) {
            return Err(ApiError::bad_request("Incorrect password."));
        }
        users
            .find_user_mut(&username)
            .expect("checked above")
            .set_password(new_password);
    }

    state.persist_locked(&users)?;
    Ok(Json(profile_of(&users, &username)?))
}

async fn user_card(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(username): AxumPath<String>,
) -> Result<Json<PublicUser>, ApiError> {
    let _me = state.require_user(&headers)?;
    let users = state.lock_users();
    let user = users
        .find_user(&username)
        .ok_or_else(|| ApiError::not_found(format!("there is no user @{username}")))?;
    Ok(Json(PublicUser::from_user(user)))
}

// ---------------------------------------------------------------------------
// Walls
// ---------------------------------------------------------------------------

async fn get_wall(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(owner): AxumPath<String>,
    Query(query): Query<WallQuery>,
) -> Result<Json<WallResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let users = state.lock_users();
    wall_response(&users, &me, &owner, parse_order(query.order.as_deref()))
}

async fn create_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(owner): AxumPath<String>,
    Json(body): Json<TextBody>,
) -> Result<Json<WallResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let text = require_text(&body.text, "Post")?;
    let mut users = state.lock_users();
    users
        .post_on_wall(&me, &owner, text)
        .map_err(ApiError::from_wall)?;
    state.persist_locked(&users)?;
    wall_response(&users, &me, &owner, WallOrder::ByPostTime)
}

async fn remove_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((owner, id)): AxumPath<(String, u64)>,
) -> Result<Json<WallResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let mut users = state.lock_users();
    users
        .delete_post(&me, &owner, id)
        .map_err(ApiError::from_wall)?;
    state.persist_locked(&users)?;
    wall_response(&users, &me, &owner, WallOrder::ByPostTime)
}

async fn create_comment(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((owner, id)): AxumPath<(String, u64)>,
    Json(body): Json<TextBody>,
) -> Result<Json<WallResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let text = require_text(&body.text, "Comment")?;
    let mut users = state.lock_users();
    users
        .add_comment(&me, &owner, id, text)
        .map_err(ApiError::from_wall)?;
    state.persist_locked(&users)?;
    wall_response(&users, &me, &owner, WallOrder::ByActivity)
}

async fn remove_comment(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((owner, id, index)): AxumPath<(String, u64, usize)>,
) -> Result<Json<WallResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let mut users = state.lock_users();
    users
        .delete_comment(&me, &owner, id, index)
        .map_err(ApiError::from_wall)?;
    state.persist_locked(&users)?;
    wall_response(&users, &me, &owner, WallOrder::ByActivity)
}

// ---------------------------------------------------------------------------
// Friends, search, graph
// ---------------------------------------------------------------------------

async fn search_users(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let q = query.q.unwrap_or_default();
    let users = state.lock_users();
    let mut hits: Vec<SearchHit> = users
        .search(q.trim(), &me)
        .map(|u| SearchHit {
            user: PublicUser::from_user(u),
            relation: relation_of(&users, &me, u.username()),
        })
        .collect();
    hits.sort_by(|a, b| a.user.username.cmp(&b.user.username));
    Ok(Json(SearchResponse { query: q, hits }))
}

async fn list_friends(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<FriendsResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let users = state.lock_users();
    let user = users
        .find_user(&me)
        .ok_or_else(|| ApiError::unauthorized("session is no longer valid"))?;
    let mut friends: Vec<FriendCard> = user
        .friends()
        .filter_map(|username| {
            users.find_user(username).map(|friend| FriendCard {
                user: PublicUser::from_user(friend),
                post_count: friend.wall().len(),
                mutual_count: users.mutual_friends(&me, username).len(),
            })
        })
        .collect();
    friends.sort_by(|a, b| a.user.username.cmp(&b.user.username));
    Ok(Json(FriendsResponse { friends }))
}

async fn mutual_friends(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(username): AxumPath<String>,
) -> Result<Json<MutualResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let users = state.lock_users();
    if users.find_user(&username).is_none() {
        return Err(ApiError::not_found(format!("there is no user @{username}")));
    }
    let mut mutual: Vec<PublicUser> = users
        .mutual_friends(&me, &username)
        .iter()
        .filter_map(|name| users.find_user(name).map(PublicUser::from_user))
        .collect();
    mutual.sort_by(|a, b| a.username.cmp(&b.username));
    Ok(Json(MutualResponse { username, mutual }))
}

async fn unfriend(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(username): AxumPath<String>,
) -> Result<Json<FriendsResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    {
        let mut users = state.lock_users();
        users
            .remove_friend(&me, &username)
            .map_err(ApiError::from_friend)?;
        state.persist_locked(&users)?;
    }
    list_friends(State(state), headers).await
}

async fn list_requests(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<RequestsResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let users = state.lock_users();
    let user = users
        .find_user(&me)
        .ok_or_else(|| ApiError::unauthorized("session is no longer valid"))?;
    let mut incoming: Vec<RequestCard> = user
        .pending_requests()
        .filter_map(|username| {
            users.find_user(username).map(|from| RequestCard {
                user: PublicUser::from_user(from),
                mutual_count: users.mutual_friends(&me, username).len(),
            })
        })
        .collect();
    incoming.sort_by(|a, b| a.user.username.cmp(&b.user.username));
    Ok(Json(RequestsResponse { incoming }))
}

async fn send_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<TargetBody>,
) -> Result<Json<OkResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let target = normalize_username(&body.username);
    let mut users = state.lock_users();
    users
        .send_friend_request(&me, &target)
        .map_err(ApiError::from_friend)?;
    state.persist_locked(&users)?;
    Ok(Json(OkResponse { ok: true }))
}

async fn accept_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(username): AxumPath<String>,
) -> Result<Json<RequestsResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    {
        let mut users = state.lock_users();
        users
            .accept_friend_request(&me, &username)
            .map_err(ApiError::from_friend)?;
        state.persist_locked(&users)?;
    }
    list_requests(State(state), headers).await
}

async fn decline_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(username): AxumPath<String>,
) -> Result<Json<RequestsResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    {
        let mut users = state.lock_users();
        users
            .decline_friend_request(&me, &username)
            .map_err(ApiError::from_friend)?;
        state.persist_locked(&users)?;
    }
    list_requests(State(state), headers).await
}

async fn suggestions(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<SuggestionsResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let users = state.lock_users();
    let suggestions = users
        .suggest_friends(&me, SUGGESTION_LIMIT)
        .iter()
        .filter_map(|s| {
            users.find_user(&s.username).map(|user| SuggestionCard {
                user: PublicUser::from_user(user),
                mutual_friends: s.mutual_friends,
                mutual: users
                    .mutual_friends(&me, &s.username)
                    .iter()
                    .filter_map(|name| users.find_user(name).map(PublicUser::from_user))
                    .collect(),
            })
        })
        .collect();
    Ok(Json(SuggestionsResponse { suggestions }))
}

async fn shortest_path(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Result<Json<PathResponse>, ApiError> {
    let me = state.require_user(&headers)?;
    let typed = query.q.unwrap_or_default();
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(ApiError::bad_request("Type a username or name."));
    }

    let users = state.lock_users();
    let target = match users.resolve(typed) {
        Some(user) => user.username().to_string(),
        None => {
            let mut hits: Vec<PublicUser> =
                users.search(typed, "").map(PublicUser::from_user).collect();
            hits.sort_by(|a, b| a.username.cmp(&b.username));
            if hits.is_empty() {
                return Err(ApiError::not_found(format!("Nobody matches {typed:?}.")));
            }
            if hits.len() == 1 {
                hits[0].username.clone()
            } else {
                return Ok(Json(PathResponse::ambiguous(typed, hits)));
            }
        }
    };

    let target_user = users
        .find_user(&target)
        .ok_or_else(|| ApiError::not_found(format!("there is no user @{target}")))?;
    if target == me {
        return Ok(Json(PathResponse::found(
            typed,
            PublicUser::from_user(target_user),
            0,
            vec![PublicUser::from_user(target_user)],
        )));
    }

    match users.shortest_path(&me, &target) {
        None => Ok(Json(PathResponse::disconnected(
            typed,
            PublicUser::from_user(target_user),
        ))),
        Some(path) => {
            let hops: Vec<PublicUser> = path
                .iter()
                .filter_map(|username| users.find_user(username).map(PublicUser::from_user))
                .collect();
            let degrees = hops.len().saturating_sub(1);
            Ok(Json(PathResponse::found(
                typed,
                PublicUser::from_user(target_user),
                degrees,
                hops,
            )))
        }
    }
}

// ---------------------------------------------------------------------------
// View helpers
// ---------------------------------------------------------------------------

fn profile_of(users: &UserList, username: &str) -> Result<Profile, ApiError> {
    let user = users
        .find_user(username)
        .ok_or_else(|| ApiError::unauthorized("session is no longer valid"))?;
    let mut friends: Vec<String> = user.friends().cloned().collect();
    friends.sort();
    let mut pending: Vec<String> = user.pending_requests().cloned().collect();
    pending.sort();
    Ok(Profile {
        username: user.username().to_string(),
        name: user.name().to_string(),
        university: user.university().to_string(),
        friend_count: user.friend_count(),
        pending_count: user.pending_count(),
        post_count: user.wall().len(),
        friends,
        pending,
    })
}

fn wall_response(
    users: &UserList,
    actor: &str,
    owner: &str,
    order: WallOrder,
) -> Result<Json<WallResponse>, ApiError> {
    users
        .can_access_wall(actor, owner)
        .map_err(ApiError::from_wall)?;
    let user = users
        .find_user(owner)
        .ok_or_else(|| ApiError::from_wall(WallError::NoSuchUser(owner.to_string())))?;
    let posts = user
        .wall()
        .sorted(order)
        .iter()
        .map(|post| {
            let comments = post
                .comments()
                .enumerate()
                .map(|(index, comment)| CommentDto {
                    index,
                    author: comment.author().to_string(),
                    author_name: display_name(users, comment.author()),
                    timestamp: comment.timestamp(),
                    time_label: time::format(comment.timestamp()),
                    text: comment.text().to_string(),
                    can_delete: comment.author() == actor,
                })
                .collect();
            PostDto {
                id: post.id(),
                author: post.author().to_string(),
                author_name: display_name(users, post.author()),
                owner: post.owner().to_string(),
                owner_name: display_name(users, post.owner()),
                timestamp: post.timestamp(),
                time_label: time::format(post.timestamp()),
                last_activity: post.last_activity(),
                text: post.text().to_string(),
                can_delete: post.author() == actor || owner == actor,
                comments,
            }
        })
        .collect();
    Ok(Json(WallResponse {
        owner: PublicUser::from_user(user),
        order: order_key(order).to_string(),
        order_label: order.label().to_string(),
        posts,
    }))
}

fn display_name(users: &UserList, username: &str) -> String {
    users
        .find_user(username)
        .map(|u| u.name().to_string())
        .unwrap_or_else(|| format!("@{username}"))
}

fn relation_of(users: &UserList, me: &str, other: &str) -> String {
    let Some(user) = users.find_user(me) else {
        return "none".to_string();
    };
    if user.is_friend(other) {
        "friend".to_string()
    } else if user.has_request_from(other) {
        "incoming".to_string()
    } else if users
        .find_user(other)
        .is_some_and(|u| u.has_request_from(me))
    {
        "outgoing".to_string()
    } else {
        "none".to_string()
    }
}

fn parse_order(raw: Option<&str>) -> WallOrder {
    match raw.unwrap_or("post_time") {
        "activity" | "by_activity" => WallOrder::ByActivity,
        _ => WallOrder::ByPostTime,
    }
}

fn order_key(order: WallOrder) -> &'static str {
    match order {
        WallOrder::ByPostTime => "post_time",
        WallOrder::ByActivity => "activity",
    }
}

fn require_text(text: &str, what: &str) -> Result<String, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        Err(ApiError::bad_request(format!("{what} cannot be empty.")))
    } else {
        Ok(text.to_string())
    }
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie.split(';') {
        let part = part.trim();
        if let Some(value) = part
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('='))
        {
            return Some(value.to_string());
        }
    }
    None
}

fn with_session_cookie(mut response: Response, token: &str) -> Response {
    let cookie = format!("{SESSION_COOKIE}={token}; HttpOnly; Path=/; SameSite=Lax");
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

fn new_token() -> String {
    let mut bytes = [0u8; 32];
    if File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_err()
    {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        bytes[..16].copy_from_slice(&nanos.to_le_bytes());
        bytes[16..24].copy_from_slice(&(std::process::id() as u64).to_le_bytes());
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn write_atomic(path: &Path, users: &UserList) -> std::io::Result<()> {
    let tmp = path.with_extension("txt.tmp");
    users.write_to_file(&tmp)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Errors & payloads
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        ApiError {
            status,
            message: message.into(),
        }
    }

    fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, message)
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }

    fn from_friend(err: FriendError) -> Self {
        let status = match err {
            FriendError::NoSuchUser(_) => StatusCode::NOT_FOUND,
            FriendError::NoSuchRequest | FriendError::NotFriends => StatusCode::NOT_FOUND,
            _ => StatusCode::BAD_REQUEST,
        };
        Self::new(status, err.to_string())
    }

    fn from_wall(err: WallError) -> Self {
        let status = match err {
            WallError::NoSuchUser(_) | WallError::NoSuchPost | WallError::NoSuchComment => {
                StatusCode::NOT_FOUND
            }
            WallError::NotFriends | WallError::NotYourPost | WallError::NotYourComment => {
                StatusCode::FORBIDDEN
            }
        };
        Self::new(status, err.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ErrorBody {
                error: self.message,
            }),
        )
            .into_response()
    }
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Serialize)]
struct HealthResponse {
    ok: bool,
}

#[derive(Serialize)]
struct OkResponse {
    ok: bool,
}

#[derive(Deserialize)]
struct LoginBody {
    username: String,
    password: String,
}

#[derive(Deserialize)]
struct RegisterBody {
    username: String,
    name: String,
    password: String,
    university: String,
}

#[derive(Deserialize)]
struct UpdateMeBody {
    university: Option<String>,
    current_password: Option<String>,
    new_password: Option<String>,
}

#[derive(Deserialize)]
struct TextBody {
    text: String,
}

#[derive(Deserialize)]
struct TargetBody {
    username: String,
}

#[derive(Deserialize)]
struct WallQuery {
    order: Option<String>,
}

#[derive(Deserialize)]
struct SearchQuery {
    q: Option<String>,
}

#[derive(Serialize)]
struct Profile {
    username: String,
    name: String,
    university: String,
    friend_count: usize,
    pending_count: usize,
    post_count: usize,
    friends: Vec<String>,
    pending: Vec<String>,
}

#[derive(Serialize, Clone)]
struct PublicUser {
    username: String,
    name: String,
    university: String,
    friend_count: usize,
    post_count: usize,
}

impl PublicUser {
    fn from_user(user: &User) -> Self {
        PublicUser {
            username: user.username().to_string(),
            name: user.name().to_string(),
            university: user.university().to_string(),
            friend_count: user.friend_count(),
            post_count: user.wall().len(),
        }
    }
}

#[derive(Serialize)]
struct WallResponse {
    owner: PublicUser,
    order: String,
    order_label: String,
    posts: Vec<PostDto>,
}

#[derive(Serialize)]
struct PostDto {
    id: u64,
    author: String,
    author_name: String,
    owner: String,
    owner_name: String,
    timestamp: u64,
    time_label: String,
    last_activity: u64,
    text: String,
    can_delete: bool,
    comments: Vec<CommentDto>,
}

#[derive(Serialize)]
struct CommentDto {
    index: usize,
    author: String,
    author_name: String,
    timestamp: u64,
    time_label: String,
    text: String,
    can_delete: bool,
}

#[derive(Serialize)]
struct SearchHit {
    user: PublicUser,
    relation: String,
}

#[derive(Serialize)]
struct SearchResponse {
    query: String,
    hits: Vec<SearchHit>,
}

#[derive(Serialize)]
struct FriendCard {
    user: PublicUser,
    post_count: usize,
    mutual_count: usize,
}

#[derive(Serialize)]
struct FriendsResponse {
    friends: Vec<FriendCard>,
}

#[derive(Serialize)]
struct MutualResponse {
    username: String,
    mutual: Vec<PublicUser>,
}

#[derive(Serialize)]
struct RequestCard {
    user: PublicUser,
    mutual_count: usize,
}

#[derive(Serialize)]
struct RequestsResponse {
    incoming: Vec<RequestCard>,
}

#[derive(Serialize)]
struct SuggestionCard {
    user: PublicUser,
    mutual_friends: usize,
    mutual: Vec<PublicUser>,
}

#[derive(Serialize)]
struct SuggestionsResponse {
    suggestions: Vec<SuggestionCard>,
}

#[derive(Serialize)]
struct PathResponse {
    query: String,
    status: String,
    target: Option<PublicUser>,
    degrees: Option<usize>,
    path: Vec<PublicUser>,
    matches: Vec<PublicUser>,
    message: String,
}

impl PathResponse {
    fn found(query: &str, target: PublicUser, degrees: usize, path: Vec<PublicUser>) -> Self {
        let message = if degrees == 0 {
            "That's you — zero degrees.".to_string()
        } else {
            format!(
                "{} is {degrees} degree{} away.",
                target.name,
                if degrees == 1 { "" } else { "s" }
            )
        };
        PathResponse {
            query: query.to_string(),
            status: "connected".to_string(),
            target: Some(target),
            degrees: Some(degrees),
            path,
            matches: Vec::new(),
            message,
        }
    }

    fn disconnected(query: &str, target: PublicUser) -> Self {
        let message = format!(
            "You and {} are not connected — no chain of friends links you.",
            target.name
        );
        PathResponse {
            query: query.to_string(),
            status: "disconnected".to_string(),
            target: Some(target),
            degrees: None,
            path: Vec::new(),
            matches: Vec::new(),
            message,
        }
    }

    fn ambiguous(query: &str, matches: Vec<PublicUser>) -> Self {
        PathResponse {
            query: query.to_string(),
            status: "ambiguous".to_string(),
            target: None,
            degrees: None,
            path: Vec::new(),
            matches,
            message: "Several people match that name. Pick one.".to_string(),
        }
    }
}

// ---------------------------------------------------------------------------
// CLI options
// ---------------------------------------------------------------------------

struct Options {
    data: String,
    bind: String,
    port: u16,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut opts = Options {
            data: DEFAULT_DATA_FILE.to_string(),
            bind: DEFAULT_BIND.to_string(),
            port: DEFAULT_PORT,
        };
        let mut positional: Option<String> = None;
        while let Some(arg) = args.next() {
            if arg == "-h" || arg == "--help" {
                return Err(String::new());
            }
            if let Some(value) = arg.strip_prefix("--data=") {
                opts.data = value.to_string();
                continue;
            }
            if let Some(value) = arg.strip_prefix("--port=") {
                opts.port = parse_port(value)?;
                continue;
            }
            if let Some(value) = arg.strip_prefix("--bind=") {
                opts.bind = value.to_string();
                continue;
            }
            match arg.as_str() {
                "--data" => {
                    opts.data = args
                        .next()
                        .ok_or_else(|| "--data needs a value".to_string())?;
                }
                "--port" => {
                    let value = args
                        .next()
                        .ok_or_else(|| "--port needs a value".to_string())?;
                    opts.port = parse_port(&value)?;
                }
                "--bind" => {
                    opts.bind = args
                        .next()
                        .ok_or_else(|| "--bind needs a value".to_string())?;
                }
                other if other.starts_with('-') => {
                    return Err(format!("unknown option {other:?}"));
                }
                other => {
                    if positional.is_some() {
                        return Err(format!("unexpected extra argument {other:?}"));
                    }
                    positional = Some(other.to_string());
                }
            }
        }
        if let Some(path) = positional {
            opts.data = path;
        }
        Ok(opts)
    }
}

fn parse_port(value: &str) -> Result<u16, String> {
    value.parse().map_err(|_| format!("invalid port {value:?}"))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn sample_state() -> (AppState, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("sn_web_{}_{}", std::process::id(), new_token()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("users.txt");

        let mut list = UserList::new();
        assert!(
            list.add_user(User::new("alice", "Alice Adler", "pw1", "USC"))
                .is_ok()
        );
        assert!(
            list.add_user(User::new("bob", "Bob Brooks", "pw2", "UCLA"))
                .is_ok()
        );
        assert!(
            list.add_user(User::new("carol", "Carol Chen", "pw3", "MIT"))
                .is_ok()
        );
        assert!(
            list.add_user(User::new("dave", "Dave Grant", "pw", "USC"))
                .is_ok()
        );
        list.write_to_file(&path).unwrap();
        (AppState::new(list, path.clone()), path)
    }

    async fn send(
        app: Router,
        method: &str,
        uri: &str,
        cookie: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, HeaderMap, serde_json::Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(cookie) = cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        let request = if let Some(body) = body {
            builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap()
        } else {
            builder.body(Body::empty()).unwrap()
        };
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json = if bytes.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
        };
        (status, headers, json)
    }

    fn session_cookie(headers: &HeaderMap) -> String {
        let raw = headers
            .get(header::SET_COOKIE)
            .expect("session cookie")
            .to_str()
            .unwrap();
        raw.split(';').next().unwrap().to_string()
    }

    async fn login_as(app: Router, username: &str, password: &str) -> String {
        let (status, headers, body) = send(
            app,
            "POST",
            "/api/login",
            None,
            Some(serde_json::json!({ "username": username, "password": password })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        session_cookie(&headers)
    }

    #[tokio::test]
    async fn serves_embedded_ui() {
        let (state, _) = sample_state();
        let app = router(state);
        let response = app
            .clone()
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let html = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(html.contains("Social Network"));
        assert!(html.contains("trent.garcia"));

        let css = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/app.css")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(css.status(), StatusCode::OK);

        let js = app
            .oneshot(
                Request::builder()
                    .uri("/app.js")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(js.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn login_logout_and_rejects_bad_password() {
        let (state, _) = sample_state();
        let app = router(state);

        let (status, _, body) = send(
            app.clone(),
            "POST",
            "/api/login",
            None,
            Some(serde_json::json!({ "username": "alice", "password": "nope" })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "Invalid username or password.");

        let cookie = login_as(app.clone(), "Alice", "pw1").await;
        let (status, _, me) = send(app.clone(), "GET", "/api/me", Some(&cookie), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(me["username"], "alice");
        assert_eq!(me["university"], "USC");

        let (status, _, _) = send(app.clone(), "POST", "/api/logout", Some(&cookie), None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, _) = send(app, "GET", "/api/me", Some(&cookie), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn register_update_profile_and_persist() {
        let (state, path) = sample_state();
        let app = router(state);

        let (status, headers, body) = send(
            app.clone(),
            "POST",
            "/api/register",
            None,
            Some(serde_json::json!({
                "username": "erin.sol",
                "name": "Erin Sol",
                "password": "secret",
                "university": "UW"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["username"], "erin.sol");
        let cookie = session_cookie(&headers);

        let (status, _, body) = send(
            app.clone(),
            "PATCH",
            "/api/me",
            Some(&cookie),
            Some(serde_json::json!({
                "university": "Stanford",
                "current_password": "secret",
                "new_password": "better"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["university"], "Stanford");

        let reloaded = UserList::read_from_file(&path).unwrap();
        let erin = reloaded.find_user("erin.sol").unwrap();
        assert_eq!(erin.university(), "Stanford");
        assert!(erin.check_password("better"));
        assert!(!erin.check_password("secret"));
    }

    #[tokio::test]
    async fn wall_posts_comments_and_permissions() {
        let (state, path) = sample_state();
        {
            let mut users = state.lock_users();
            users.send_friend_request("alice", "bob").unwrap();
            users.accept_friend_request("bob", "alice").unwrap();
            users.write_to_file(&path).unwrap();
        }
        let app = router(state);
        let alice = login_as(app.clone(), "alice", "pw1").await;
        let carol = login_as(app.clone(), "carol", "pw3").await;

        let (status, _, body) = send(
            app.clone(),
            "POST",
            "/api/wall/bob/posts",
            Some(&alice),
            Some(serde_json::json!({ "text": "hello bob" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let post_id = body["posts"][0]["id"].as_u64().unwrap();

        let (status, _, body) = send(
            app.clone(),
            "POST",
            &format!("/api/wall/bob/posts/{post_id}/comments"),
            Some(&alice),
            Some(serde_json::json!({ "text": "first" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["posts"][0]["comments"][0]["text"], "first");

        let (status, _, body) = send(
            app.clone(),
            "GET",
            "/api/wall/bob?order=activity",
            Some(&alice),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["order"], "activity");

        let (status, _, _) = send(app.clone(), "GET", "/api/wall/bob", Some(&carol), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        let (status, _, body) = send(
            app.clone(),
            "DELETE",
            &format!("/api/wall/bob/posts/{post_id}/comments/0"),
            Some(&alice),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["posts"][0]["comments"].as_array().unwrap().is_empty());

        let (status, _, body) = send(
            app.clone(),
            "DELETE",
            &format!("/api/wall/bob/posts/{post_id}"),
            Some(&alice),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["posts"].as_array().unwrap().is_empty());

        let reloaded = UserList::read_from_file(&path).unwrap();
        assert_eq!(reloaded.find_user("bob").unwrap().wall().len(), 0);
    }

    #[tokio::test]
    async fn friends_search_requests_and_suggestions() {
        let (state, _) = sample_state();
        {
            let mut users = state.lock_users();
            users.send_friend_request("alice", "bob").unwrap();
            users.accept_friend_request("bob", "alice").unwrap();
            users.send_friend_request("bob", "carol").unwrap();
            users.accept_friend_request("carol", "bob").unwrap();
        }
        let app = router(state);
        let alice = login_as(app.clone(), "alice", "pw1").await;
        let carol = login_as(app.clone(), "carol", "pw3").await;

        let (status, _, body) =
            send(app.clone(), "GET", "/api/search?q=CAR", Some(&alice), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["hits"][0]["user"]["username"], "carol");
        assert_eq!(body["hits"][0]["relation"], "none");

        let (status, _, body) =
            send(app.clone(), "GET", "/api/suggestions", Some(&alice), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["suggestions"][0]["user"]["username"], "carol");
        assert_eq!(body["suggestions"][0]["mutual_friends"], 1);

        let (status, _, body) = send(
            app.clone(),
            "POST",
            "/api/requests",
            Some(&alice),
            Some(serde_json::json!({ "username": "carol" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");

        let (status, _, body) = send(app.clone(), "GET", "/api/requests", Some(&carol), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["incoming"][0]["user"]["username"], "alice");

        let (status, _, body) = send(
            app.clone(),
            "POST",
            "/api/requests/alice/accept",
            Some(&carol),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");

        let (status, _, body) = send(app.clone(), "GET", "/api/friends", Some(&alice), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let names: Vec<_> = body["friends"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["user"]["username"].as_str().unwrap().to_string())
            .collect();
        assert!(names.contains(&"bob".to_string()));
        assert!(names.contains(&"carol".to_string()));

        let (status, _, body) = send(
            app.clone(),
            "GET",
            "/api/friends/carol/mutual",
            Some(&alice),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["mutual"][0]["username"], "bob");

        let (status, _, body) = send(
            app.clone(),
            "DELETE",
            "/api/friends/carol",
            Some(&alice),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let names: Vec<_> = body["friends"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["user"]["username"].as_str().unwrap().to_string())
            .collect();
        assert!(!names.contains(&"carol".to_string()));
    }

    #[tokio::test]
    async fn shortest_path_connected_and_not() {
        let (state, _) = sample_state();
        {
            let mut users = state.lock_users();
            users.send_friend_request("alice", "bob").unwrap();
            users.accept_friend_request("bob", "alice").unwrap();
            users.send_friend_request("bob", "carol").unwrap();
            users.accept_friend_request("carol", "bob").unwrap();
        }
        let app = router(state);
        let alice = login_as(app.clone(), "alice", "pw1").await;

        let (status, _, body) =
            send(app.clone(), "GET", "/api/path?q=carol", Some(&alice), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "connected");
        assert_eq!(body["degrees"], 2);
        let hops: Vec<_> = body["path"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["username"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(hops, ["alice", "bob", "carol"]);

        let (status, _, body) = send(app, "GET", "/api/path?q=dave", Some(&alice), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "disconnected");
        assert!(body["path"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn unauthenticated_api_is_rejected() {
        let (state, _) = sample_state();
        let app = router(state);
        let (status, _, body) = send(app, "GET", "/api/friends", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "please log in");
    }

    #[test]
    fn parses_cli_flags() {
        let opts = Options::parse(
            ["--data", "other.txt", "--port", "4000", "--bind", "0.0.0.0"]
                .into_iter()
                .map(str::to_string),
        )
        .unwrap();
        assert_eq!(opts.data, "other.txt");
        assert_eq!(opts.port, 4000);
        assert_eq!(opts.bind, "0.0.0.0");

        let opts = Options::parse(["network.txt"].into_iter().map(str::to_string)).unwrap();
        assert_eq!(opts.data, "network.txt");
        assert_eq!(opts.port, 3000);
        assert_eq!(opts.bind, "127.0.0.1");
    }
}
