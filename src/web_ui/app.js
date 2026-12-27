const state = {
  me: null,
  view: "wall",
  wallOwner: null,
  wallOrder: "post_time",
};

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

function esc(value) {
  return String(value ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function initials(name) {
  return String(name || "?")
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((part) => part[0].toUpperCase())
    .join("");
}

function toast(message) {
  const el = $("#toast");
  el.textContent = message;
  el.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => {
    el.hidden = true;
  }, 2400);
}

async function api(path, options = {}) {
  const response = await fetch(path, {
    credentials: "same-origin",
    headers: {
      ...(options.body ? { "Content-Type": "application/json" } : {}),
      ...(options.headers || {}),
    },
    ...options,
  });
  const text = await response.text();
  const data = text ? JSON.parse(text) : {};
  if (!response.ok) {
    const error = new Error(data.error || `Request failed (${response.status})`);
    error.status = response.status;
    throw error;
  }
  return data;
}

function showAuth() {
  $("#auth-screen").hidden = false;
  $("#app-screen").hidden = true;
}

function showApp() {
  $("#auth-screen").hidden = true;
  $("#app-screen").hidden = false;
  $("#sidebar-user").textContent = `@${state.me.username}`;
  updateBadge();
}

function updateBadge() {
  const badge = $("#request-badge");
  const count = state.me?.pending_count || 0;
  badge.hidden = count === 0;
  badge.textContent = String(count);
}

function setView(view, extras = {}) {
  state.view = view;
  Object.assign(state, extras);
  $$(".nav-item").forEach((btn) => btn.classList.toggle("is-active", btn.dataset.view === view));
  const titles = {
    wall: [state.wallOwner && state.wallOwner !== state.me.username ? "Friend wall" : "Wall", wallTitle()],
    friends: ["Friends", "Your friends"],
    requests: ["Inbox", "Friend requests"],
    search: ["Directory", "Search people"],
    suggestions: ["Graph", "People you may know"],
    degrees: ["BFS", "Degrees of separation"],
    profile: ["Account", "Your profile"],
  };
  const [kicker, title] = titles[view];
  $("#view-kicker").textContent = kicker;
  $("#view-title").textContent = title;
  $("#topbar-actions").innerHTML = "";
  render();
}

function wallTitle() {
  if (!state.wallOwner || state.wallOwner === state.me.username) return "My wall";
  return `@${state.wallOwner}'s wall`;
}

async function refreshMe() {
  state.me = await api("/api/me");
  updateBadge();
}

async function render() {
  const view = $("#view");
  view.innerHTML = `<div class="card empty">Loading…</div>`;
  try {
    if (state.view === "wall") await renderWall(view);
    else if (state.view === "friends") await renderFriends(view);
    else if (state.view === "requests") await renderRequests(view);
    else if (state.view === "search") renderSearch(view);
    else if (state.view === "suggestions") await renderSuggestions(view);
    else if (state.view === "degrees") renderDegrees(view);
    else if (state.view === "profile") renderProfile(view);
  } catch (err) {
    if (err.status === 401) {
      state.me = null;
      showAuth();
      return;
    }
    view.innerHTML = `<div class="card error">${esc(err.message)}</div>`;
  }
}

async function renderWall(view) {
  const owner = state.wallOwner || state.me.username;
  const wall = await api(`/api/wall/${encodeURIComponent(owner)}?order=${state.wallOrder}`);
  $("#view-title").textContent = owner === state.me.username ? "My wall" : `${wall.owner.name}'s wall`;
  $("#topbar-actions").innerHTML = `
    <div class="segmented" id="order-toggle">
      <button type="button" data-order="post_time" class="${state.wallOrder === "post_time" ? "is-active" : ""}">Newest posts</button>
      <button type="button" data-order="activity" class="${state.wallOrder === "activity" ? "is-active" : ""}">Recent activity</button>
    </div>
  `;
  $("#order-toggle").addEventListener("click", (event) => {
    const btn = event.target.closest("button");
    if (!btn) return;
    state.wallOrder = btn.dataset.order;
    render();
  });

  const posts = wall.posts.map((post) => `
    <article class="card post" data-post="${post.id}">
      <div class="post-head">
        <div class="person">
          <div class="avatar">${esc(initials(post.author_name))}</div>
          <div class="person-meta">
            <strong>${esc(post.author_name)}</strong>
            <span class="muted">@${esc(post.author)}${post.author !== post.owner ? ` → ${esc(post.owner_name)}'s wall` : ""} · ${esc(post.time_label)} UTC</span>
          </div>
        </div>
        ${post.can_delete ? `<button type="button" class="btn danger small" data-delete-post="${post.id}">Delete</button>` : ""}
      </div>
      <p>${esc(post.text)}</p>
      <div class="comments">
        ${post.comments.map((comment) => `
          <div class="comment">
            <div>
              <strong>${esc(comment.author_name)}</strong>
              <span class="muted"> · ${esc(comment.time_label)} UTC</span>
              <div>${esc(comment.text)}</div>
            </div>
            ${comment.can_delete ? `<button type="button" class="btn ghost small" data-delete-comment="${post.id}:${comment.index}">Delete</button>` : ""}
          </div>
        `).join("")}
      </div>
      <form class="composer comment-form" data-comment-post="${post.id}">
        <input name="text" placeholder="Write a comment" required>
        <button class="btn ghost small" type="submit">Comment</button>
      </form>
    </article>
  `).join("");

  view.innerHTML = `
    <form id="post-form" class="card composer">
      <label>Write on ${owner === state.me.username ? "your wall" : `${esc(wall.owner.name)}'s wall`}
        <textarea name="text" required placeholder="Share something with friends"></textarea>
      </label>
      <button class="btn primary" type="submit">Post</button>
    </form>
    ${posts || `<div class="card empty">No posts yet.</div>`}
  `;

  $("#post-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const text = new FormData(event.target).get("text");
    await api(`/api/wall/${encodeURIComponent(owner)}/posts`, {
      method: "POST",
      body: JSON.stringify({ text }),
    });
    toast("Posted.");
    render();
  });

  view.querySelectorAll(".comment-form").forEach((form) => {
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const text = new FormData(form).get("text");
      await api(`/api/wall/${encodeURIComponent(owner)}/posts/${form.dataset.commentPost}/comments`, {
        method: "POST",
        body: JSON.stringify({ text }),
      });
      render();
    });
  });

  view.querySelectorAll("[data-delete-post]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      await api(`/api/wall/${encodeURIComponent(owner)}/posts/${btn.dataset.deletePost}`, { method: "DELETE" });
      toast("Post deleted.");
      render();
    });
  });

  view.querySelectorAll("[data-delete-comment]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const [id, index] = btn.dataset.deleteComment.split(":");
      await api(`/api/wall/${encodeURIComponent(owner)}/posts/${id}/comments/${index}`, { method: "DELETE" });
      render();
    });
  });
}

async function renderFriends(view) {
  const data = await api("/api/friends");
  if (!data.friends.length) {
    view.innerHTML = `<div class="card empty">You have no friends yet. Try People you may know or Search.</div>`;
    return;
  }
  view.innerHTML = `<div class="grid-2">${data.friends.map((friend) => `
    <article class="card">
      <div class="person">
        <div class="avatar">${esc(initials(friend.user.name))}</div>
        <div class="person-meta">
          <strong>${esc(friend.user.name)}</strong>
          <span class="muted">@${esc(friend.user.username)} · ${esc(friend.user.university)}</span>
          <span class="muted">${friend.post_count} posts · ${friend.mutual_count} mutual</span>
        </div>
      </div>
      <div class="row" style="margin-top:14px">
        <button class="btn primary small" data-wall="${esc(friend.user.username)}">View wall</button>
        <button class="btn ghost small" data-mutual="${esc(friend.user.username)}">Mutual friends</button>
        <button class="btn danger small" data-unfriend="${esc(friend.user.username)}">Unfriend</button>
      </div>
      <div class="muted" data-mutual-box="${esc(friend.user.username)}" hidden></div>
    </article>
  `).join("")}</div>`;

  view.querySelectorAll("[data-wall]").forEach((btn) => {
    btn.addEventListener("click", () => setView("wall", { wallOwner: btn.dataset.wall }));
  });
  view.querySelectorAll("[data-mutual]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const box = view.querySelector(`[data-mutual-box="${btn.dataset.mutual}"]`);
      const data = await api(`/api/friends/${encodeURIComponent(btn.dataset.mutual)}/mutual`);
      box.hidden = false;
      box.style.marginTop = "10px";
      box.textContent = data.mutual.length
        ? `Mutual: ${data.mutual.map((u) => u.name).join(", ")}`
        : "No friends in common.";
    });
  });
  view.querySelectorAll("[data-unfriend]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      if (!confirm(`Remove @${btn.dataset.unfriend} as a friend?`)) return;
      await api(`/api/friends/${encodeURIComponent(btn.dataset.unfriend)}`, { method: "DELETE" });
      await refreshMe();
      toast("Friend removed.");
      render();
    });
  });
}

async function renderRequests(view) {
  const data = await api("/api/requests");
  await refreshMe();
  if (!data.incoming.length) {
    view.innerHTML = `<div class="card empty">No pending friend requests.</div>`;
    return;
  }
  view.innerHTML = data.incoming.map((req) => `
    <article class="card">
      <div class="post-head">
        <div class="person">
          <div class="avatar">${esc(initials(req.user.name))}</div>
          <div class="person-meta">
            <strong>${esc(req.user.name)}</strong>
            <span class="muted">@${esc(req.user.username)} · ${req.mutual_count} mutual friends</span>
          </div>
        </div>
        <div class="row">
          <button class="btn primary small" data-accept="${esc(req.user.username)}">Accept</button>
          <button class="btn ghost small" data-decline="${esc(req.user.username)}">Decline</button>
        </div>
      </div>
    </article>
  `).join("");

  view.querySelectorAll("[data-accept]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      await api(`/api/requests/${encodeURIComponent(btn.dataset.accept)}/accept`, { method: "POST" });
      await refreshMe();
      toast("Friend request accepted.");
      render();
    });
  });
  view.querySelectorAll("[data-decline]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      await api(`/api/requests/${encodeURIComponent(btn.dataset.decline)}/decline`, { method: "POST" });
      await refreshMe();
      render();
    });
  });
}

function relationButton(hit) {
  if (hit.relation === "friend") return `<button class="btn ghost small" data-wall="${esc(hit.user.username)}">View wall</button>`;
  if (hit.relation === "incoming") return `<button class="btn primary small" data-accept="${esc(hit.user.username)}">Accept request</button>`;
  if (hit.relation === "outgoing") return `<span class="muted">Request sent</span>`;
  return `<button class="btn primary small" data-request="${esc(hit.user.username)}">Add friend</button>`;
}

function renderSearch(view) {
  view.innerHTML = `
    <form id="search-form" class="card row">
      <input name="q" placeholder="Search names or usernames" style="flex:1" required>
      <button class="btn primary" type="submit">Search</button>
    </form>
    <div id="search-results" class="grid-2"></div>
  `;
  $("#search-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const q = new FormData(event.target).get("q");
    const data = await api(`/api/search?q=${encodeURIComponent(q)}`);
    const results = $("#search-results");
    if (!data.hits.length) {
      results.innerHTML = `<div class="card empty">No users match “${esc(q)}”.</div>`;
      return;
    }
    results.innerHTML = data.hits.map((hit) => `
      <article class="card">
        <div class="person">
          <div class="avatar">${esc(initials(hit.user.name))}</div>
          <div class="person-meta">
            <strong>${esc(hit.user.name)}</strong>
            <span class="muted">@${esc(hit.user.username)} · ${esc(hit.user.university)}</span>
          </div>
        </div>
        <div class="row" style="margin-top:14px">${relationButton(hit)}</div>
      </article>
    `).join("");
    bindFriendActions(results);
  });
}

async function renderSuggestions(view) {
  const data = await api("/api/suggestions");
  if (!data.suggestions.length) {
    view.innerHTML = `<div class="card empty">No suggestions right now — make a friend or two first.</div>`;
    return;
  }
  view.innerHTML = `<div class="grid-2">${data.suggestions.map((item) => `
    <article class="card">
      <div class="person">
        <div class="avatar">${esc(initials(item.user.name))}</div>
        <div class="person-meta">
          <strong>${esc(item.user.name)}</strong>
          <span class="muted">@${esc(item.user.username)} · ${item.mutual_friends} mutual friend${item.mutual_friends === 1 ? "" : "s"}</span>
          <span class="muted">${item.mutual.map((u) => u.name).join(", ")}</span>
        </div>
      </div>
      <div class="row" style="margin-top:14px">
        <button class="btn primary small" data-request="${esc(item.user.username)}">Send request</button>
      </div>
    </article>
  `).join("")}</div>`;
  bindFriendActions(view);
}

function renderDegrees(view) {
  view.innerHTML = `
    <form id="path-form" class="card row">
      <input name="q" placeholder="Username or name" style="flex:1" required>
      <button class="btn primary" type="submit">Find path</button>
    </form>
    <div id="path-result"></div>
  `;
  $("#path-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const q = new FormData(event.target).get("q");
    await showPath(q);
  });
}

async function showPath(q) {
  const box = $("#path-result");
  box.innerHTML = `<div class="card empty">Searching the friendship graph…</div>`;
  try {
    const data = await api(`/api/path?q=${encodeURIComponent(q)}`);
    if (data.status === "ambiguous") {
      box.innerHTML = `
        <div class="card">
          <p>${esc(data.message)}</p>
          <div class="grid-2">${data.matches.map((user) => `
            <button class="btn ghost" data-pick="${esc(user.username)}">${esc(user.name)} (@${esc(user.username)})</button>
          `).join("")}</div>
        </div>`;
      box.querySelectorAll("[data-pick]").forEach((btn) => {
        btn.addEventListener("click", () => showPath(btn.dataset.pick));
      });
      return;
    }
    if (data.status === "disconnected") {
      box.innerHTML = `<div class="card"><h3>Not connected</h3><p>${esc(data.message)}</p></div>`;
      return;
    }
    box.innerHTML = `
      <div class="card path-board">
        <div>
          <h3>${esc(data.message)}</h3>
          <p class="muted">Shortest chain from you, using the existing BFS implementation.</p>
        </div>
        ${pathSvg(data.path)}
        <div class="path-track">
          ${data.path.map((user, index) => `
            ${index ? `<div class="arrow">→</div>` : ""}
            <div class="hop">
              <div class="avatar">${esc(initials(user.name))}</div>
              <strong>${esc(user.name)}</strong>
              <span class="muted">@${esc(user.username)}</span>
              <span class="muted">${index === 0 ? "you" : `${index} hop${index === 1 ? "" : "s"}`}</span>
            </div>
          `).join("")}
        </div>
      </div>`;
  } catch (err) {
    box.innerHTML = `<div class="card error">${esc(err.message)}</div>`;
  }
}

function pathSvg(path) {
  if (!path.length) return "";
  const width = 720;
  const height = 180;
  const pad = 50;
  const step = path.length === 1 ? 0 : (width - pad * 2) / (path.length - 1);
  const points = path.map((user, i) => {
    const x = pad + i * step;
    const y = 78 + (i % 2 === 0 ? -10 : 10);
    return { ...user, x, y };
  });
  const lines = points.slice(1).map((point, i) => {
    const prev = points[i];
    return `<line x1="${prev.x}" y1="${prev.y}" x2="${point.x}" y2="${point.y}" stroke="#0f6b66" stroke-width="3" />`;
  }).join("");
  const nodes = points.map((point) => `
    <g>
      <circle cx="${point.x}" cy="${point.y}" r="22" fill="#0f6b66"></circle>
      <text x="${point.x}" y="${point.y + 5}" text-anchor="middle" fill="white" font-size="12" font-weight="700">${esc(initials(point.name))}</text>
      <text x="${point.x}" y="${point.y + 42}" text-anchor="middle" fill="#1d1914" font-size="12">${esc(point.username)}</text>
    </g>
  `).join("");
  return `<svg class="path-svg" viewBox="0 0 ${width} ${height}" role="img" aria-label="Friendship path">${lines}${nodes}</svg>`;
}

function renderProfile(view) {
  const me = state.me;
  view.innerHTML = `
    <div class="card">
      <div class="person">
        <div class="avatar">${esc(initials(me.name))}</div>
        <div class="person-meta">
          <strong>${esc(me.name)}</strong>
          <span class="muted">@${esc(me.username)}</span>
        </div>
      </div>
      <p>University: <strong>${esc(me.university)}</strong></p>
      <p class="muted">${me.friend_count} friends · ${me.post_count} posts · ${me.pending_count} pending request${me.pending_count === 1 ? "" : "s"}</p>
    </div>
    <form id="university-form" class="card stack">
      <h3>Change university</h3>
      <input name="university" value="${esc(me.university)}" required>
      <button class="btn primary" type="submit">Save university</button>
    </form>
    <form id="password-form" class="card stack">
      <h3>Change password</h3>
      <input name="current_password" type="password" placeholder="Current password" required>
      <input name="new_password" type="password" placeholder="New password" required>
      <button class="btn primary" type="submit">Update password</button>
    </form>
  `;
  $("#university-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const university = new FormData(event.target).get("university");
    state.me = await api("/api/me", { method: "PATCH", body: JSON.stringify({ university }) });
    toast("University updated.");
    render();
  });
  $("#password-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const form = new FormData(event.target);
    state.me = await api("/api/me", {
      method: "PATCH",
      body: JSON.stringify({
        current_password: form.get("current_password"),
        new_password: form.get("new_password"),
      }),
    });
    toast("Password changed.");
    event.target.reset();
  });
}

function bindFriendActions(root) {
  root.querySelectorAll("[data-request]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      await api("/api/requests", { method: "POST", body: JSON.stringify({ username: btn.dataset.request }) });
      toast("Friend request sent.");
      render();
    });
  });
  root.querySelectorAll("[data-accept]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      await api(`/api/requests/${encodeURIComponent(btn.dataset.accept)}/accept`, { method: "POST" });
      await refreshMe();
      toast("You are now friends.");
      render();
    });
  });
  root.querySelectorAll("[data-wall]").forEach((btn) => {
    btn.addEventListener("click", () => setView("wall", { wallOwner: btn.dataset.wall }));
  });
}

function bindAuth() {
  $$("[data-auth-tab]").forEach((btn) => {
    btn.addEventListener("click", () => {
      $$("[data-auth-tab]").forEach((tab) => tab.classList.toggle("is-active", tab === btn));
      $("#login-form").hidden = btn.dataset.authTab !== "login";
      $("#register-form").hidden = btn.dataset.authTab !== "register";
    });
  });

  $("#login-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const error = $("#login-error");
    error.hidden = true;
    const form = new FormData(event.target);
    try {
      state.me = await api("/api/login", {
        method: "POST",
        body: JSON.stringify({
          username: form.get("username"),
          password: form.get("password"),
        }),
      });
      state.wallOwner = state.me.username;
      showApp();
      setView("wall");
    } catch (err) {
      error.hidden = false;
      error.textContent = err.message;
    }
  });

  $("#register-form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const error = $("#register-error");
    error.hidden = true;
    const form = new FormData(event.target);
    try {
      state.me = await api("/api/register", {
        method: "POST",
        body: JSON.stringify({
          username: form.get("username"),
          name: form.get("name"),
          password: form.get("password"),
          university: form.get("university"),
        }),
      });
      state.wallOwner = state.me.username;
      showApp();
      setView("wall");
    } catch (err) {
      error.hidden = false;
      error.textContent = err.message;
    }
  });

  $("#logout-btn").addEventListener("click", async () => {
    await api("/api/logout", { method: "POST" });
    state.me = null;
    $("#login-form").reset();
    $("#register-form").reset();
    showAuth();
  });

  $$(".nav-item").forEach((btn) => {
    btn.addEventListener("click", () => {
      const extras = btn.dataset.view === "wall" ? { wallOwner: state.me.username } : {};
      setView(btn.dataset.view, extras);
    });
  });
}

async function boot() {
  bindAuth();
  try {
    state.me = await api("/api/me");
    state.wallOwner = state.me.username;
    showApp();
    setView("wall");
  } catch {
    showAuth();
  }
}

boot();
