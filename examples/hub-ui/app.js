// A small frontend for appproxyd. It is served by the server itself
// (server.frontend), so every request goes to the same origin and the session
// cookie is sent with it. Nothing here is built: it is two static files.
"use strict";

var api = function (path, options) {
  options = options || {};
  return fetch("/api/v1" + path, {
    method: options.method || "GET",
    headers: options.body ? { "Content-Type": "application/json" } : {},
    body: options.body ? JSON.stringify(options.body) : undefined
  }).then(function (answer) {
    return answer.text().then(function (text) {
      var value = {};
      try { value = text ? JSON.parse(text) : {}; } catch (error) { value = { error: text }; }
      return { status: answer.status, value: value };
    });
  });
};

function show(id, visible) {
  document.getElementById(id).classList.toggle("hidden", !visible);
}

function element(tag, text, className) {
  var node = document.createElement(tag);
  if (text !== undefined && text !== null) { node.textContent = text; }
  if (className) { node.className = className; }
  return node;
}

function link(text, href) {
  var node = element("a", text);
  node.href = href;
  return node;
}

function button(text, onClick) {
  var node = element("button", text);
  node.type = "button";
  node.addEventListener("click", onClick);
  return node;
}

function renderPublic(publicContent) {
  show("public", publicContent.apps.length > 0 || publicContent.files.length > 0);
  document.getElementById("title").textContent = publicContent.title || "Hub";
  var apps = document.getElementById("public-apps");
  apps.textContent = "";
  publicContent.apps.forEach(function (app) {
    var card = element("div", null, "card");
    var heading = element("h3");
    heading.appendChild(link(app.display_name || app.id, app.url));
    card.appendChild(heading);
    card.appendChild(element("span", "public", "badge"));
    apps.appendChild(card);
  });
  var files = document.getElementById("public-files");
  files.textContent = "";
  if (publicContent.files.length > 0) {
    files.appendChild(element("h3", "Files"));
    publicContent.files.forEach(function (file) {
      var line = element("p");
      line.appendChild(link(file.name + (file.directory ? "/" : ""), file.url));
      files.appendChild(line);
    });
  }
}

function renderApps(apps) {
  show("apps", apps.length > 0);
  var list = document.getElementById("app-list");
  list.textContent = "";
  apps.forEach(function (app) {
    var card = element("div", null, "card");
    var heading = element("h3", app.display_name || app.id);
    card.appendChild(heading);
    var badges = element("p");
    badges.appendChild(element("span", app.mode, "badge"));
    if (app.mode === "pool") {
      badges.appendChild(element("span", app.replicas + " x " + app.load_balancing, "badge"));
    }
    if (app.public) { badges.appendChild(element("span", "public", "badge")); }
    card.appendChild(badges);
    var actions = element("p");
    actions.appendChild(button("Start", function () { start(app.id); }));
    card.appendChild(actions);
    list.appendChild(card);
  });
}

function renderInstances(instances) {
  show("instances", instances.length > 0);
  var list = document.getElementById("instance-list");
  list.textContent = "";
  instances.forEach(function (instance) {
    var card = element("div", null, "card");
    card.appendChild(element("h3", instance.spec_id));
    var state = element("p");
    state.appendChild(element("span", instance.status, "badge"));
    state.appendChild(element("span", instance.connections + " open", "badge"));
    card.appendChild(state);
    var actions = element("p");
    actions.appendChild(button("Open", function () { open(instance.id, instance.spec_id); }));
    ["pause", "resume", "stop"].forEach(function (what) {
      actions.appendChild(document.createTextNode(" "));
      actions.appendChild(button(what, function () {
        api("/instances/" + instance.id + "/" + what, { method: "POST" }).then(refresh);
      }));
    });
    card.appendChild(actions);
    list.appendChild(card);
  });
}

function open(id, title) {
  document.getElementById("view-title").textContent = title || id;
  document.getElementById("frame").src = "/app_i/" + id;
  show("view", true);
  show("apps", false);
  show("instances", false);
}

function start(id) {
  api("/apps/" + id + "/start", { method: "POST" }).then(function (answer) {
    if (answer.status !== 200) {
      window.alert(answer.value.error || "cannot start");
      return;
    }
    open(answer.value.id, id);
  });
}

function refresh() {
  return api("/me").then(function (answer) {
    var signedIn = answer.status === 200;
    show("signin", !signedIn);
    show("signout", signedIn);
    document.getElementById("who").textContent = signedIn ? answer.value.name : "not signed in";
    if (!signedIn) {
      show("apps", false);
      show("instances", false);
      show("view", false);
      return null;
    }
    return Promise.all([api("/apps"), api("/instances")]).then(function (answers) {
      renderApps(answers[0].value);
      renderInstances(answers[1].value);
    });
  });
}

document.getElementById("signin-form").addEventListener("submit", function (event) {
  event.preventDefault();
  var form = event.target;
  api("/login", {
    method: "POST",
    body: { name: form.name.value, password: form.password.value }
  }).then(function (answer) {
    document.getElementById("signin-error").textContent =
      answer.status === 200 ? "" : (answer.value.error || "cannot sign in");
    if (answer.status === 200) { refresh(); }
  });
});

document.getElementById("signout").addEventListener("click", function () {
  api("/logout", { method: "POST" }).then(refresh);
});

document.getElementById("view-back").addEventListener("click", function (event) {
  event.preventDefault();
  document.getElementById("frame").removeAttribute("src");
  show("view", false);
  refresh();
});

api("/public").then(function (answer) { renderPublic(answer.value); });
refresh();
