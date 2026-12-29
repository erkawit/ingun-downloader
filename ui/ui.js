"use strict";
// The interface. It only shows what the core says and sends back what the user does.
const $ = (s) => document.querySelector(s);
const post = (message) => {
  const text = JSON.stringify(message);
  if (window.ipc) window.ipc.postMessage(text);
  else if (window.ingunHost) window.ingunHost.post(text);
};
const send = (c, more) => post({ c, ...more });

let items = [], progress = new Map(), questions = [], settings = {}, update = {}, version = "", os = "", systemLang = "en";
let view = "all", checked = "", form = { id: 0 }, toastTimer = 0, told = false;
const ANDROID = () => os === "android";

function t(key, ...values) {
  const lang = settings.lang && settings.lang !== "auto" ? settings.lang : systemLang;
  return values.reduce((s, v, i) => s.replace(`{${i}}`, v), (TEXT[key] || [key, key])[lang === "th" ? 0 : 1]);
}

const ICONS = {
  all: "M4 6h16M4 12h16M4 18h10", active: "M12 4v11m-5-5 5 5 5-5M5 20h14", done: "m5 12 5 5L20 7",
  video: "M4 6h11v12H4zM15 10l5-3v10l-5-3", music: "M9 18V5l11-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0Zm11-2a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z", document: "M6 3h8l4 4v14H6zM14 3v4h4M9 12h6M9 16h6",
  program: "M4 5h16v14H4zM4 9h16M8 14l2 0", archive: "M4 4h16v5H4zM5 9v11h14V9M10 13h4", picture: "M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M15 9h.01", other: "M6 3h8l4 4v14H6zM14 3v4h4",
  settings: "M4 7h9m4 0h3M4 17h3m4 0h9M13 7a2 2 0 1 0 4 0 2 2 0 0 0-4 0ZM7 17a2 2 0 1 0 4 0 2 2 0 0 0-4 0Z",
  pause: "M9 5v14M15 5v14", resume: "M8 5l11 7-11 7z", retry: "M20 11a8 8 0 1 0-2.3 6.3M20 5v6h-6", open: "M14 4h6v6M20 4l-9 9M18 14v6H4V6h6", reveal: "M3 6h6l2 2h10v11H3z", more: "M5 12h.01M12 12h.01M19 12h.01", cancel: "M6 6l12 12M18 6 6 18",
};

function h(tag, attributes = {}, ...children) {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) {
    if (name.startsWith("on")) node.addEventListener(name.slice(2), value);
    else if (name in node && name !== "list") node[name] = value;
    else if (value !== false && value != null) node.setAttribute(name, value);
  }
  node.append(...children.flat().filter((c) => c != null && c !== false));
  return node;
}

function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", ICONS[name] || ICONS.other);
  if (name === "more") path.setAttribute("stroke-width", "3");
  svg.append(path);
  return svg;
}

// Android does not let an app open itself again.
const installWord = () => t(ANDROID() ? "installOnly" : "install");
const button = (name, act) => h("button", { className: "icon", title: t(name), "aria-label": t(name), onclick: act }, icon(name));

function bytes(n) {
  if (!(n >= 1024)) return `${n || 0} B`;
  const unit = Math.min(4, Math.floor(Math.log(n) / Math.log(1024)));
  const value = n / 1024 ** unit;
  return `${value.toFixed(value < 10 ? 2 : value < 100 ? 1 : 0)} ${["", "KB", "MB", "GB", "TB"][unit]}`;
}

function time(seconds) {
  if (seconds >= 3600) return t("hour", Math.floor(seconds / 3600), Math.floor(seconds % 3600 / 60));
  return seconds >= 60 ? t("minute", Math.round(seconds / 60)) : t("second", Math.max(1, Math.round(seconds)));
}

const host = (url) => { try { return new URL(url).host; } catch { return ""; } };
const problem = (code) => t(code === "gone" ? "gone404" : code);

// The list

const VIEWS = ["all", "active", "done", "", "video", "music", "document", "program", "archive", "picture", "other"];
const fits = (item, name) => name === "all" || (name === "active" ? item.state !== "done" : name === "done" ? item.state === "done" : item.category === name);

function drawSide() {
  const make = (name, last) => {
    const count = name === "settings" ? 0 : items.filter((i) => fits(i, name)).length;
    return h("button", { className: (view === name ? "on" : "") + (last ? " last" : ""), "aria-current": view === name ? "page" : null, onclick: () => { view = name; draw(); $("#page").scrollTop = 0; } },
      icon(name), h("span", {}, t(name)), count ? h("small", {}, String(count)) : null);
  };
  const left = $("#side").scrollLeft;
  $("#side").replaceChildren(...VIEWS.map((v) => v ? make(v) : h("hr")), make("settings", true));
  $("#side").scrollLeft = left;
}

/// What stands below the name.
function info(item) {
  const p = progress.get(item.id);
  const got = p ? p.got : item.got, size = p ? p.size : item.size;
  const sizes = size && item.state !== "done" ? t("of", bytes(got), bytes(size)) : bytes(got || size);
  if (item.state === "done") {
    const [verdict, ...name] = item.verdict.split(" ");
    if (["suspicious", "threat", "taken"].includes(verdict)) return ["bad", `${t(verdict)} ${name.join(" ")}`];
    if (!item.exists) return ["", t("gone")];
    const parts = [bytes(item.size), host(item.page || item.url)];
    if (verdict === "clean" || verdict === "checking") parts.push(t(verdict));
    return ["", parts.filter(Boolean).join(" · ")];
  }
  if (item.state === "failed") return ["bad", problem(item.error)];
  if (item.state === "queued" || item.state === "paused") return ["", got ? `${t(item.state)} · ${sizes}` : t(item.state)];
  if (!p) return ["", t("connecting")];
  if (p.joining) return ["", t("joining")];
  if (!p.speed && !p.got) return ["", t("connecting")];
  const parts = [sizes, `${bytes(p.speed)}/s`];
  const share = p.size ? p.got / p.size : p.thousandths / 1000;
  if (p.speed && share > 0.01) parts.push(t("left", time(p.got / share * (1 - share) / p.speed)));
  if (p.connections > 1) parts.push(t("parts", p.connections));
  return ["", parts.join(" · ")];
}

function bar(item) {
  const p = progress.get(item.id);
  const size = p ? p.size : item.size, got = p ? p.got : item.got;
  const whole = item.kind === "stream" ? (p ? p.thousandths : item.thousandths) : size ? got * 1000 / size : 0;
  if (item.state === "active" && !size && !whole) return h("div", { className: "bar unknown" }, h("i"));
  const parts = p && p.parts.length ? p.parts : [[0, whole]];
  return h("div", { className: "bar", role: "progressbar", "aria-valuenow": Math.round(whole / 10), "aria-valuemin": 0, "aria-valuemax": 100 },
    parts.map(([from, to]) => { const i = h("i"); i.style.left = `${from / 10}%`; i.style.width = `${(to - from) / 10}%`; return i; }));
}

function row(item) {
  const [mood, text] = info(item);
  const id = item.id, acts = [];
  const bad = /^t/.test(item.verdict);
  if (item.state === "active" || item.state === "queued") acts.push(button("pause", () => send("pause", { id })));
  if (item.state === "paused") acts.push(button("resume", () => send("resume", { id })));
  if (item.state === "failed") acts.push(item.error === "expired" ? button("page", () => send("page", { id })) : button("retry", () => send("resume", { id })));
  if (item.state === "done" && item.exists && !bad) acts.push(button("open", () => send("open", { id })));
  if (item.state === "done" && item.exists && !ANDROID()) acts.push(button("reveal", () => send("reveal", { id })));
  acts.push(button("more", (e) => rowMenu(e.currentTarget, item)));
  return h("div", { className: `row ${item.state}${item.exists ? "" : " gone"}`, id: `i${id}`, ondblclick: (e) => { if (item.state === "done" && !e.target.closest("button")) send("open", { id }); } },
    h("div", { className: "kind" }, icon(item.category)),
    h("div", {}, h("div", { className: "name", title: item.name }, item.name), item.state === "done" ? null : bar(item), h("div", { className: `info ${mood}` }, text)),
    h("div", { className: "acts" }, acts));
}

function drawList() {
  const shown = items.filter((i) => fits(i, view));
  const head = h("div", { className: "head" }, h("h1", {}, t(view)), h("span", { className: "speed", id: "speed" }), items.length ? button("more", (e) => listMenu(e.currentTarget)) : null);
  const empty = view === "all"
    ? h("div", { className: "empty" }, h("img", { src: "logo.png", alt: "" }), h("h2", {}, t("emptyTitle")), h("p", {}, t("emptyText")))
    : h("div", { className: "empty" }, h("p", {}, t("emptyKind")));
  $("#page").replaceChildren(head, ...(shown.length ? shown.map(row) : [empty]));
  drawSpeed();
}

function drawSpeed() {
  const all = [...progress.values()].reduce((n, p) => n + p.speed, 0);
  if ($("#speed")) $("#speed").textContent = all ? `${bytes(all)}/s` : "";
}

function drawProgress() {
  for (const item of items) {
    const node = progress.has(item.id) && document.getElementById(`i${item.id}`);
    if (!node) continue;
    node.querySelector(".bar")?.replaceWith(bar(item));
    const [mood, text] = info(item);
    const line = node.querySelector(".info");
    line.textContent = text;
    line.className = `info ${mood}`;
  }
  drawSpeed();
}

function draw() {
  document.documentElement.lang = settings.lang === "auto" ? systemLang : settings.lang || systemLang;
  const dark = settings.theme === "dark" || settings.theme !== "light" && matchMedia("(prefers-color-scheme: dark)").matches;
  document.documentElement.classList.toggle("dark", dark);
  $("#url").placeholder = t("paste");
  $("#url").setAttribute("aria-label", t("paste"));
  $("#add button").textContent = t("download");
  drawSide();
  if (view === "settings") drawSettings(); else drawList();
  drawQuestion();
}

// Menus

function menu(anchor, entries) {
  const box = $("#menu");
  box.replaceChildren(...entries.filter(Boolean).map(([name, act, bad]) => h("button", { role: "menuitem", className: bad ? "bad" : "", onclick: () => { closeMenu(); act(); } }, t(name))));
  box.hidden = false;
  const a = anchor.getBoundingClientRect(), m = box.getBoundingClientRect();
  box.style.left = `${Math.max(8, Math.min(a.right - m.width, innerWidth - m.width - 8))}px`;
  box.style.top = `${a.bottom + m.height + 8 > innerHeight ? Math.max(8, a.top - m.height - 4) : a.bottom + 4}px`;
  box.anchor = anchor;
  box.firstChild.focus();
}
function closeMenu() { $("#menu").hidden = true; }
addEventListener("pointerdown", (e) => { if (!$("#menu").hidden && !$("#menu").contains(e.target)) closeMenu(); });
$("#menu").addEventListener("keydown", (e) => {
  const list = [...e.currentTarget.children], at = list.indexOf(document.activeElement);
  if (e.key === "ArrowDown" || e.key === "ArrowUp") { list[(at + (e.key === "ArrowDown" ? 1 : -1) + list.length) % list.length].focus(); e.preventDefault(); }
  if (e.key === "Escape") { closeMenu(); e.currentTarget.anchor?.focus(); }
});

function rowMenu(anchor, item) {
  const id = item.id, open = item.state !== "done";
  menu(anchor, [
    ["copy", () => { send("copy", { id }); toast(t("copied")); }],
    /^https?:/.test(item.page) && ["page", () => send("page", { id })],
    item.state !== "active" && item.state !== "queued" && ["restart", () => send("restart", { id })],
    open ? ["cancelOpen", () => sure("sureOpen", t("sureOpenText"), "cancelOpen", "goOn", () => send("remove", { id })), true] : ["remove", () => send("remove", { id })],
    !open && item.exists && !item.uri && ["removeFile", () => sure("sureFile", item.name, "delete", "keep", () => send("remove", { id, file: true })), true],
  ]);
}

function listMenu(anchor) {
  menu(anchor, [["pauseAll", () => send("pauseAll")], ["resumeAll", () => send("resumeAll")], items.some((i) => i.state === "done") && ["clear", () => send("clear")]]);
}

function sure(title, text, yes, no, act) {
  const box = $("#sure");
  box.replaceChildren(h("div", { className: "box" }, h("h2", {}, t(title)), h("p", {}, text),
    h("div", { className: "buttons" }, h("button", { onclick: () => box.close() }, t(no)), h("button", { className: "main", onclick: () => { box.close(); act(); } }, t(yes)))));
  box.showModal();
}

function toast(text, action, act) {
  clearTimeout(toastTimer);
  $("#toast").replaceChildren(h("span", {}, text), h("button", { onclick: () => { $("#toast").hidden = true; act?.(); } }, action || t("close")));
  $("#toast").hidden = false;
  toastTimer = setTimeout(() => { $("#toast").hidden = true; }, act ? 12000 : 5000);
}

// The question before a download

function drawQuestion() {
  const box = $("#ask"), q = settings.lang && os ? questions[0] : null;
  if (!q) {
    form = { id: 0 };
    if (box.open) box.close();
    return;
  }
  // What the user typed stays when something about the question changes.
  const step = `${q.step} ${q.url} ${document.documentElement.lang} ${os}`;
  if (form.id === q.id && form.step === step) return;
  form = { id: q.id, step, folder: "", choice: 0, sound: false, always: q.always, name: q.name };
  const id = q.id, video = q.kind === "stream" || q.category === "video";
  const from = (extra) => h("div", { className: "from" }, q.step === "looking" ? h("div", { className: "wait" }) : icon(q.category), h("div", {}, h("b", {}, q.title || q.name || host(q.url)), h("small", {}, extra || q.page && host(q.page) || q.url)));
  const cancel = h("button", { onclick: () => send("decline", { id }) }, t("cancel"));
  const parts = [];
  const start = (more) => send("accept", { id, name: form.name, folder: form.folder, choice: form.choice, sound: form.sound, always: form.always, ...more });

  if (q.step === "looking") {
    parts.push(h("h2", {}, t("looking")), from(q.url), h("div", { className: "buttons" }, cancel));
  } else if (q.step === "failed") {
    parts.push(h("h2", {}, t("cannot")), h("p", {}, problem(q.error)), from(q.url),
      h("div", { className: "buttons" }, h("button", { className: "main", onclick: refuse }, t("close"))));
  } else if (q.found.length) {
    let chosen = q.found[0].url;
    parts.push(h("h2", {}, t("askFound")), from(q.url),
      h("div", { className: "choices" }, q.found.map((f, i) => h("label", {}, h("input", { type: "radio", name: "found", checked: !i, onchange: () => { chosen = f.url; } }), h("span", {}, f.name || f.url), h("small", {}, `${t(f.kind)} · ${host(f.url)}`)))),
      h("div", { className: "buttons" }, cancel, h("button", { className: "main", onclick: () => send("pick", { id, url: chosen }) }, t("next"))));
  } else {
    const page = !q.browser && q.kind === "file" && /\.html?$/.test(q.name) && q.title;
    parts.push(h("h2", {}, t(q.browser ? video ? "askBrowserVideo" : "askBrowser" : video ? "askVideo" : "askFile")));
    if (page) parts.push(h("p", {}, t("noVideo")));
    parts.push(from([q.kind === "stream" ? time(q.seconds) : q.size ? bytes(q.size) : t("unknown"), host(q.page || q.url)].filter(Boolean).join(" · ")));
    if (q.again) parts.push(h("p", {}, t("again")));
    if (q.choices.length) {
      const pick = (choice, sound) => () => { form.choice = choice; form.sound = sound; };
      const choices = q.choices.map((c, i) => h("label", {}, h("input", { type: "radio", name: "quality", checked: !i, onchange: pick(i, false) }), h("span", {}, c.height ? `${c.height}p` : t("best")), c.size ? h("small", {}, t("about", bytes(c.size))) : null));
      if (q.choices[0].sound) choices.push(h("label", {}, h("input", { type: "radio", name: "quality", onchange: pick(0, true) }), h("span", {}, t("onlySound"))));
      parts.push(h("div", {}, h("div", { className: "label" }, t("quality")), h("div", { className: "choices" }, choices)));
    }
    if (!q.again) {
      parts.push(h("label", { className: "field" }, h("span", {}, t("name")), h("input", { type: "text", value: q.name, spellcheck: false, oninput: (e) => { form.name = e.target.value; } })));
      if (!ANDROID()) parts.push(h("div", {}, h("div", { className: "label" }, t("place")), h("div", { className: "place" }, h("output", { id: "place", title: q.folder }, q.folder), h("button", { className: "line", onclick: () => send("folder", { for: id, start: form.folder || q.folder }) }, t("change")))));
    }
    if (q.browser && (!video || q.always)) parts.push(h("label", { className: "tick" }, h("span", {}, t("always"), h("p", {}, t("alwaysText"))), h("input", { type: "checkbox", checked: q.always, onchange: (e) => { form.always = e.target.checked; } })));
    parts.push(h("div", { className: "buttons" },
      q.picked ? null : q.browser ? h("button", { className: "far", onclick: () => send("browser", { id }) }, t("inBrowser")) : h("button", { className: "far", onclick: () => start({ later: true }) }, t("later")),
      cancel, h("button", { className: "main", id: "go", onclick: () => start() }, t(page ? "savePage" : "download"))));
  }
  box.replaceChildren(h("div", { className: "box" }, parts));
  if (!box.open) box.showModal();
  box.querySelector("#go")?.focus();
}
// A file that the app could not get is still wanted, so the browser goes on with it.
function refuse() {
  const q = questions[0];
  if (q) send(q.browser && !q.picked && q.step === "failed" ? "browser" : "decline", { id: q.id });
}
$("#ask").addEventListener("cancel", (e) => {
  e.preventDefault();
  refuse();
});

// Settings

function drawSettings() {
  const s = settings, set = (key) => (value) => send("set", { key, value });
  const line = (name, text, control) => h("div", { className: "set" }, h("div", {}, t(name), text ? h("small", {}, text) : null), control);
  const label = (node, name) => { node.setAttribute("aria-label", t(name)); return node; };
  const tick = (name, key, text) => line(name, text, label(h("input", { type: "checkbox", checked: !!s[key], onchange: (e) => set(key)(e.target.checked) }), name));
  const pick = (name, key, options, text, number) => line(name, text, label(h("select", { onchange: (e) => set(key)(number ? Number(e.target.value) : e.target.value) },
    (options.some(([v]) => v === s[key]) ? options : [[s[key], String(s[key])], ...options]).map(([value, title]) => h("option", { value, selected: s[key] === value }, title))), name));
  const clock = (key) => h("input", { type: "time", value: s[key], "aria-label": t("sTimes"), onchange: (e) => set(key)(e.target.value) });
  const up = { found: t("found", update.version), loading: t("loading", update.version, update.percent), ready: t("ready", update.version), failed: t("updateFailed") }[update.step] || checked;
  const act = update.step === "ready" ? h("button", { className: "main", onclick: () => send("install") }, installWord())
    : update.step === "failed" ? h("button", { className: "line", onclick: () => send("releases") }, t("website"))
    : update.step === "found" ? h("button", { className: "main", onclick: () => send("update", { do: "load" }) }, t("download"))
    : h("button", { className: "line", disabled: update.step === "loading", onclick: () => send("update", { do: "check" }) }, t("check"));
  const at = $("#page").scrollTop;
  $("#page").replaceChildren(h("div", { className: "head" }, h("h1", {}, t("settings"))), h("div", { className: "settings" },
    h("h2", {}, t("sFiles")),
    ANDROID() ? null : line("sFolder", s.place, h("button", { className: "line", onclick: () => send("folder", { for: 0, start: s.place }) }, t("change"))),
    ANDROID() ? null : tick("sSort", "sort", t("sSortText")),
    tick("sNotify", "notify"),
    h("h2", {}, t("sSpeed")),
    pick("sConnections", "connections", [1, 2, 4, 8, 16, 32].map((n) => [n, String(n)]), t("sConnectionsText"), true),
    pick("sParallel", "parallel", [1, 2, 3, 5, 10].map((n) => [n, String(n)]), "", true),
    pick("sLimit", "limit", [[0, t("noLimit")], ...[256, 512, 1024, 2048, 5120, 10240].map((n) => [n, `${bytes(n * 1024)}/s`])], "", true),
    // Android does not let an app wait for the night.
    ANDROID() ? null : tick("sSchedule", "schedule", t("sScheduleText")),
    s.schedule && !ANDROID() ? line("sTimes", "", h("div", { className: "times" }, clock("from"), t("to"), clock("until"))) : null,
    h("h2", {}, t("sBrowser")),
    line("sDefault", t(s.browser_default === "yes" ? "sDefaultYes" : "sDefaultText"), s.browser_default === "yes" ? null : h("button", { className: "line", onclick: () => send("browserDefault") }, t("set"))),
    line("sTrusted", t(!s.trusted ? "sTrustedOff" : s.confirm && !ANDROID() ? "sTrustedNext" : "sTrustedOn"), label(h("input", { type: "checkbox", checked: !!s.trusted, onchange: (e) => set("trusted")(e.target.checked) }), "sTrusted")),
    h("h2", {}, t("sApp")),
    pick("sLang", "lang", [["auto", t("auto")], ["th", "ไทย"], ["en", "English"]]),
    pick("sTheme", "theme", [["system", t("auto")], ["light", t("light")], ["dark", t("dark")]]),
    tick("sClipboard", "clipboard", t("sClipboardText")),
    line("sProxy", t("sProxyText"), label(h("input", { type: "text", value: s.proxy || "", placeholder: "http://host:8080", spellcheck: false, onchange: (e) => set("proxy")(e.target.value) }), "sProxy")),
    tick("sUpdate", "auto_update", t("sUpdateText")),
    h("div", { className: "set" }, h("div", {}, t("version", version), up ? h("small", {}, up) : null, update.step === "ready" || update.step === "found" ? h("small", {}, (update.notes?.[document.documentElement.lang] || []).join(" · ")) : null), act)));
  $("#page").scrollTop = at;
}

// The back button of Android. Returns whether there was something to go back from.
function back() {
  if (!$("#menu").hidden) closeMenu();
  else if ($("#sure").open) $("#sure").close();
  else if ($("#ask").open) refuse();
  else if (view !== "all" && !document.documentElement.classList.contains("only")) { view = "all"; draw(); }
  else return false;
  return true;
}

// Messages of the core

/// Tells once that a new version is there, as soon as the language is known.
function news() {
  if (update.step !== "ready" || told || !settings.lang || !os) return;
  told = true;
  toast(t("ready", update.version), installWord(), () => send("install"));
}

function receive(m) {
  switch (m.type) {
    case "system": [os, systemLang] = [m.os, m.lang]; document.documentElement.classList.toggle("only", !!m.only); draw(); news(); break;
    case "settings": [settings, version] = [m.settings, m.version]; draw(); news(); break;
    case "items":
      items = m.items;
      for (const id of progress.keys()) if (!items.some((i) => i.id === id && i.state === "active")) progress.delete(id);
      drawSide();
      if (view !== "settings") drawList();
      break;
    case "progress": progress = new Map(m.items.map((p) => [p.id, p])); if (view !== "settings") drawProgress(); break;
    case "questions": questions = m.questions; drawQuestion(); break;
    case "started": if (view === "settings" || view === "done") { view = "all"; draw(); } break;
    case "folder":
      if (!m.for) send("set", { key: "folder", value: m.path });
      else if (m.for === form.id) { form.folder = m.path; $("#place").textContent = $("#place").title = m.path; }
      break;
    case "notice": toast(problem(m.code)); break;
    case "copied": toast(t("offer"), t("download"), () => send("add", { urls: m.url })); break;
    case "checked": checked = t(m.result === "failed" ? "checkFailed" : "newest"); if (view === "settings") drawSettings(); break;
    case "update":
      update = m;
      if (view === "settings") drawSettings();
      news();
      break;
  }
}

$("#add").addEventListener("submit", (e) => {
  e.preventDefault();
  const urls = $("#url").value.trim();
  if (!urls) return $("#url").focus();
  send("add", { urls: /^[\w-]+(\.[\w-]+)+([/?:]\S*)?$/.test(urls) ? `https://${urls}` : urls });
  $("#url").value = "";
});
// Dropping a link anywhere adds it.
addEventListener("dragover", (e) => e.preventDefault());
addEventListener("drop", (e) => {
  e.preventDefault();
  const urls = (e.dataTransfer.getData("text/uri-list") || e.dataTransfer.getData("text/plain")).trim();
  if (urls) send("add", { urls });
});
addEventListener("contextmenu", (e) => { if (!e.target.closest("input[type=text]")) e.preventDefault(); });
matchMedia("(prefers-color-scheme: dark)").addEventListener("change", draw);
draw();
send("ready");
