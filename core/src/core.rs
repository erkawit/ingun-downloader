//! The list of downloads and everything that can be done with it. The interface sends commands and gets messages, both as
//! JSON, so that it is the same on every system.

use crate::{
    antivirus, disk,
    fail::{Fail, Result},
    http::{Client, Reply, Who, web},
    limit::Limiter,
    names,
    playlist::{Variant, is_dash, is_hls},
    scan,
    store::{Item, Store, now},
    stream,
    transfer::{self, Run},
    update,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

const STEP: Duration = Duration::from_millis(500);
const SAVE: Duration = Duration::from_secs(4);
const MOST_QUESTIONS: usize = 20;
const UPDATES: Duration = Duration::from_secs(6 * 60 * 60);
/// Pages and playlists that are read as a whole.
const TEXT: u64 = 32 << 20;

pub struct Config {
    /// For the settings and the list.
    pub data: PathBuf,
    /// Where files go while the user has not chosen another folder.
    pub downloads: PathBuf,
    /// Where other IngUn apps keep their data.
    pub apps: Option<PathBuf>,
    /// The name of this kind of installation in the list of updates.
    pub kind: String,
}

/// Gets every message for the interface.
pub type Sink = Box<dyn Fn(&Value) + Send + Sync>;
/// Tells the browser how it ended: "accepted", "browser" or "cancelled", and a token if the user gave one.
pub type Answer = Box<dyn FnOnce(&str, &str) + Send>;

struct Active {
    run: Arc<Run>,
    /// Bytes at the last steps, for the speed.
    past: Vec<(Instant, u64)>,
}

/// A download that the user has yet to agree to.
struct Question {
    id: u64,
    url: String,
    who: Who,
    referrer: String,
    user_agent: String,
    page: String,
    title: String,
    private: bool,
    from_browser: bool,
    /// The user picked it in the browser, which cannot load it by itself.
    picked: bool,
    /// The user allowed the browser to start downloads without a question.
    trusted: bool,
    answer: Option<Answer>,
    /// "looking", "ready" or "failed"
    step: &'static str,
    error: String,
    kind: &'static str,
    name: String,
    size: u64,
    seconds: f64,
    choices: Vec<Variant>,
    found: Vec<(scan::Found, String)>,
    client: Client,
    /// The answer of the server, which goes straight on as the download.
    reply: Option<Reply>,
}

struct Inner {
    store: Store,
    active: HashMap<u64, Active>,
    /// Cookies of downloads. They are lost when the app ends.
    who: HashMap<u64, Who>,
    questions: Vec<Question>,
    next: u64,
    dirty: bool,
    quitting: bool,
    release: Option<update::Release>,
    /// "", "found", "loading", "ready" or "failed"
    update: &'static str,
    percent: u64,
    checked: Option<Instant>,
}

pub struct Core {
    config: Config,
    sink: Sink,
    limiter: Limiter,
    inner: Mutex<Inner>,
    wake: Condvar,
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn random() -> String {
    let mut bytes = [0; 16];
    if getrandom::fill(&mut bytes).is_err() {
        return String::new();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a time such as 23:30 lies between two others, over midnight too.
fn within(time: &str, from: &str, until: &str) -> bool {
    if from <= until { from <= time && time < until } else { time >= from || time < until }
}

impl Core {
    pub fn start(config: Config, sink: Sink) -> Arc<Self> {
        let store = Store::open(&config.data);
        let next = store.items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        let release = update::waiting(&config.data.join("update"), &config.kind);
        let update = if release.is_some() { "ready" } else { "" };
        let limiter = Limiter::new(store.settings.limit * 1024);
        let inner = Inner { store, active: HashMap::new(), who: HashMap::new(), questions: Vec::new(), next, dirty: false, quitting: false, release, update, percent: 0, checked: None };
        let core = Arc::new(Self { config, sink, limiter, inner: Mutex::new(inner), wake: Condvar::new() });
        let ticker = core.clone();
        std::thread::spawn(move || ticker.tick());
        core
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn say(&self, message: &Value) {
        (self.sink)(message);
    }

    /// Runs while downloads run, and otherwise only wakes up now and then.
    fn tick(self: Arc<Self>) {
        let mut saved = Instant::now();
        loop {
            self.start_waiting();
            let (progress, quitting) = {
                let mut inner = self.inner();
                let progress = inner.progress();
                if inner.dirty || !inner.active.is_empty() && saved.elapsed() > SAVE {
                    inner.keep_state();
                    inner.store.save_items();
                    inner.dirty = false;
                    saved = Instant::now();
                }
                (progress, inner.quitting)
            };
            if let Some(progress) = progress {
                self.say(&progress);
            }
            if quitting {
                return;
            }
            self.look_for_update(false);
            {
                let inner = self.inner();
                if inner.quitting {
                    continue;
                }
                let idle = inner.active.is_empty();
                let time = if idle { Duration::from_secs(30) } else { STEP };
                let _unused = self.wake.wait_timeout(inner, time);
            }
        }
    }

    fn changed(&self) {
        self.inner().dirty = true;
        self.say(&self.list());
        self.wake.notify_all();
    }

    /// Starts what waits in the queue while there is room.
    fn start_waiting(self: &Arc<Self>) {
        let mut started = Vec::new();
        {
            let mut inner = self.inner();
            if inner.quitting {
                return;
            }
            let s = &inner.store.settings;
            let time = chrono::Local::now().format("%H:%M").to_string();
            let open = !s.schedule || within(&time, &s.from, &s.until);
            let mut room = s.parallel.max(1).saturating_sub(inner.active.len());
            let waiting: Vec<u64> = inner.store.items.iter().filter(|i| i.state == "queued" && (open || i.now) && !inner.active.contains_key(&i.id)).map(|i| i.id).collect();
            for id in waiting {
                if room == 0 {
                    break;
                }
                room -= 1;
                started.push((id, inner.begin(id, None)));
            }
        }
        for (id, run) in &started {
            self.clone().work(*id, run.clone(), None);
        }
        if !started.is_empty() {
            self.changed();
        }
    }

    /// Loads one download on a thread of its own.
    fn work(self: Arc<Self>, id: u64, run: Arc<Run>, first: Option<Reply>) {
        std::thread::spawn(move || {
            let result = self.load(id, &run, first);
            let mut inner = self.inner();
            if inner.quitting {
                // The list was saved with this download as a running one, so that it goes on at the next start.
                return;
            }
            // It may be removed already, and its number is never used again.
            inner.active.remove(&id);
            let Some(item) = inner.store.items.iter_mut().find(|i| i.id == id) else {
                // It was removed while it ran.
                return;
            };
            item.got = run.got.load(Relaxed);
            item.now = false;
            if item.kind == "file" {
                item.parts = run.parts();
                item.size = run.size.load(Relaxed);
                item.mark.clone_from(&run.mark.lock().unwrap());
            }
            let mut done = None;
            match result {
                Ok(path) => {
                    item.name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    item.size = path.metadata().map_or(item.size, |m| m.len());
                    (item.got, item.thousandths) = (item.size, 1000);
                    (item.state, item.ended) = ("done".into(), now());
                    item.error.clear();
                    item.parts.clear();
                    item.verdict = "checking".into();
                    done = Some((path, item.url.clone(), item.private));
                    inner.who.remove(&id);
                }
                Err(e) if e.code == "stopped" => {
                    if item.state == "active" {
                        item.state = "paused".into();
                    }
                }
                Err(e) => {
                    eprintln!("download {id} failed with {e}");
                    // Without cookies after a new start, a refusal only means that the page has to be opened again.
                    let lost = e.code == "refused" && !item.page.is_empty();
                    item.state = "failed".into();
                    item.error = if lost { "expired".into() } else { e.code.into() };
                }
            }
            drop(inner);
            self.changed();
            if let Some((path, url, private)) = done {
                disk::mark(&path, if private { "" } else { &url });
                let verdict = antivirus::check(self.config.apps.as_deref(), &path);
                if let Some(item) = self.inner().store.items.iter_mut().find(|i| i.id == id) {
                    item.verdict = verdict;
                }
                self.changed();
                self.ended(id);
            } else {
                self.ended(id);
            }
        });
    }

    fn ended(&self, id: u64) {
        let item = self.inner().store.items.iter().find(|i| i.id == id && matches!(i.state.as_str(), "done" | "failed")).cloned();
        if let Some(i) = item {
            self.say(&json!({"type": "ended", "id": id, "name": i.name, "path": i.path(), "ok": i.state == "done", "error": i.error, "verdict": i.verdict}));
        }
    }

    fn load(&self, id: u64, run: &Run, first: Option<Reply>) -> Result<PathBuf> {
        let (item, who, connections) = {
            let inner = self.inner();
            let item = inner.store.items.iter().find(|i| i.id == id).cloned().ok_or_else(|| Fail::new("stopped", ""))?;
            let who = inner.who.get(&id).cloned().unwrap_or_else(|| Who::new(&item.referrer, &item.user_agent, "", &item.url));
            (item, who, inner.store.settings.connections.clamp(1, 32))
        };
        fs::create_dir_all(&item.folder).map_err(Fail::disk)?;
        let path = item.path();
        let part = names::part(&path);
        if item.kind == "file" {
            let task = transfer::Task { url: &item.url, who: &who, path: &part, connections, limiter: &self.limiter };
            // Parts without their file are worth nothing.
            if !item.parts.is_empty() && !part.exists() {
                run.forget();
            }
            match transfer::load(&task, run, first) {
                Err(e) if e.code == "changed" => {
                    run.forget();
                    transfer::load(&task, run, None)?;
                }
                result => result?,
            }
            return self.settle(id, &part, &path);
        }
        let variants = stream::variants(&run.client, &who, &item.url)?;
        let near = |v: &&Variant| (v.height.abs_diff(item.height), v.bandwidth.abs_diff(item.bandwidth));
        let variant = variants.iter().min_by_key(near).ok_or_else(|| Fail::new("unsupported", "an empty playlist"))?;
        let plan = stream::plan(&run.client, &who, variant, item.only_sound)?;
        let task = stream::Task { who: &who, folder: &part, connections, limiter: &self.limiter };
        stream::load(&task, run, &plan)?;
        let joined = part.join("joined");
        let ending = stream::assemble(run, &plan, &part, &joined)?;
        let stem = item.name.strip_suffix(".mp4").unwrap_or(&item.name);
        let path = self.settle(id, &joined, &item.folder.join(format!("{stem}.{ending}")))?;
        let _ = fs::remove_dir_all(part);
        Ok(path)
    }

    /// Gives a finished file its name, without replacing one that came meanwhile.
    fn settle(&self, id: u64, from: &Path, to: &Path) -> Result<PathBuf> {
        let inner = self.inner();
        if !inner.store.items.iter().any(|i| i.id == id) {
            return Err(Fail::new("stopped", ""));
        }
        let taken = |p: &Path| inner.store.items.iter().any(|i| i.id != id && i.is_open() && i.path() == p);
        let folder = to.parent().unwrap_or(Path::new(""));
        let to = if to.exists() { names::free(folder, &to.file_name().unwrap_or_default().to_string_lossy(), taken) } else { to.to_owned() };
        fs::rename(from, &to).map_err(Fail::disk)?;
        Ok(to)
    }

    /// Everything the interface shows about the downloads.
    fn list(&self) -> Value {
        let inner = self.inner();
        let items: Vec<Value> = inner.store.items.iter().rev().map(|i| {
            json!({
                "id": i.id, "kind": i.kind, "name": i.name, "url": i.url, "page": i.page, "title": i.title, "folder": i.folder, "size": i.size,
                "got": i.got, "state": i.state, "error": i.error, "added": i.added, "ended": i.ended, "category": names::category(&i.name),
                "height": i.height, "thousandths": i.thousandths, "verdict": i.verdict, "uri": i.uri, "private": i.private,
                // The file of a finished download may be gone.
                "exists": i.is_open() || !i.uri.is_empty() || i.path().exists(),
            })
        }).collect();
        json!({"type": "items", "items": items})
    }

    fn settings(&self) -> Value {
        let inner = self.inner();
        let mut settings = serde_json::to_value(&inner.store.settings).unwrap_or_default();
        // The interface only has to know that there is one.
        settings["trusted"] = json!(!inner.store.settings.token.is_empty());
        settings["token"].take();
        // The browser gets its token with the next answer, so there is one more question.
        settings["confirm"] = settings["token_new"].take();
        settings["place"] = json!(self.folder(&inner));
        json!({"type": "settings", "settings": settings, "version": update::VERSION})
    }

    fn update_state(&self) -> Value {
        let inner = self.inner();
        let release = inner.release.as_ref();
        json!({"type": "update", "step": inner.update, "percent": inner.percent, "version": release.map(|r| &r.version), "notes": release.map(|r| &r.notes)})
    }

    fn folder(&self, inner: &Inner) -> PathBuf {
        let chosen = &inner.store.settings.folder;
        if chosen.is_empty() { self.config.downloads.clone() } else { chosen.into() }
    }

    fn questions(&self) -> Value {
        let inner = self.inner();
        let place = self.folder(&inner);
        let list: Vec<Value> = inner.questions.iter().filter(|q| !q.trusted).map(|q| {
            let choices: Vec<Value> = q.choices.iter().map(|v| json!({"height": v.height, "bandwidth": v.bandwidth, "size": (v.bandwidth as f64 * q.seconds / 8.0) as u64, "sound": v.audio.is_some()})).collect();
            let found: Vec<Value> = q.found.iter().map(|(f, _)| {
                let name = web(&f.url).map(|u| names::of("", None, &u, "")).unwrap_or_default();
                json!({"url": f.url, "kind": f.kind, "name": name})
            }).collect();
            json!({
                "id": q.id, "url": q.url, "page": q.page, "title": q.title, "browser": q.from_browser, "picked": q.picked, "step": q.step, "error": q.error, "kind": q.kind,
                "name": q.name, "size": q.size, "seconds": q.seconds, "choices": choices, "found": found, "category": names::category(&q.name),
                "folder": place, "again": inner.same(q).is_some(), "private": q.private,
                "always": q.from_browser && !q.picked && inner.store.settings.token_new,
            })
        }).collect();
        json!({"type": "questions", "questions": list})
    }

    /// Asks the user about an address they typed, pasted or shared.
    fn add(self: &Arc<Self>, url: &str) {
        let Ok(url) = web(url) else {
            return self.say(&json!({"type": "notice", "code": "address"}));
        };
        self.ask(url.as_str(), &Value::Null, None, false);
    }

    /// A download or video from IngUn Browser. Returns the number of the question, for taking it back.
    /// `known` means that the system vouches for the browser, which then needs no token.
    pub fn offer(self: &Arc<Self>, job: &Value, known: bool, answer: Answer) -> Option<u64> {
        let refuse = |answer: Answer| {
            answer("browser", "");
            None
        };
        if job["v"] != json!(1) {
            return refuse(answer);
        }
        if job["kind"] == json!("state") {
            let mut inner = self.inner();
            inner.store.settings.browser_default = if job["default"] == json!(true) { "yes" } else { "no" }.into();
            inner.store.save_settings();
            drop(inner);
            self.say(&self.settings());
            answer("accepted", "");
            return None;
        }
        let media = job["kind"] == json!("media");
        let Some(url) = web(&text(job, "url")).ok().filter(|_| media || job["kind"] == json!("file")) else { return refuse(answer) };
        let trusted = {
            let inner = self.inner();
            if inner.questions.len() >= MOST_QUESTIONS || inner.quitting {
                drop(inner);
                return refuse(answer);
            }
            let token = &inner.store.settings.token;
            !media && !token.is_empty() && (known || same_text(token, job["token"].as_str().unwrap_or_default()))
        };
        Some(self.ask(url.as_str(), job, Some(answer), trusted))
    }

    /// The browser no longer waits for an answer.
    pub fn withdraw(&self, id: u64) {
        let mut inner = self.inner();
        let gone: Vec<Question> = inner.questions.extract_if(.., |q| q.id == id).collect();
        drop(inner);
        if !gone.is_empty() {
            gone.iter().for_each(|q| q.client.stop());
            self.say(&self.questions());
        }
    }

    fn ask(self: &Arc<Self>, url: &str, job: &Value, answer: Option<Answer>, trusted: bool) -> u64 {
        let mut inner = self.inner();
        let id = inner.next;
        inner.next += 1;
        let (referrer, user_agent, cookie) = (text(job, "referrer"), text(job, "userAgent"), text(job, "cookie"));
        let from_browser = answer.is_some();
        let client = Client::new(&inner.store.settings.proxy);
        let title: String = text(job, "title").chars().take(300).collect();
        inner.questions.push(Question {
            id, url: url.into(), who: Who::new(&referrer, &user_agent, &cookie, url), referrer, user_agent, page: text(job, "page"), title,
            private: job["private"] == json!(true), from_browser, picked: job["kind"] == json!("media"), trusted, answer, step: "looking", error: String::new(), kind: "file",
            name: names::clean(&text(job, "name")), size: job["size"].as_u64().unwrap_or(0), seconds: 0.0, choices: Vec::new(), found: Vec::new(), client, reply: None,
        });
        drop(inner);
        self.say(&self.questions());
        if !trusted {
            self.say(&json!({"type": "show"}));
        }
        let expected = (job["kind"] == json!("file")).then(|| (text(job, "mime"), job["size"].as_u64().unwrap_or(0)));
        self.clone().look(id, expected);
        id
    }

    /// Finds out what is behind the address of a question. `expected` is what the browser got from the same address.
    fn look(self: Arc<Self>, id: u64, expected: Option<(String, u64)>) {
        let Some((url, who, client)) = self.inner().question(id).map(|q| (q.url.clone(), q.who.clone(), q.client.clone())) else { return };
        std::thread::spawn(move || {
            let seen = see(&client, &who, &url, expected.is_none());
            let mut inner = self.inner();
            let Some(q) = inner.question(id).filter(|q| q.url == url) else { return };
            match seen {
                Ok(seen) => {
                    let other = expected.is_some_and(|(kind, size)| size > 0 && seen.size > 0 && size != seen.size || seen.html && !kind.contains("html"));
                    if other {
                        // Links that work once, or only with what the browser knows.
                        return drop(inner).then_browser(&self, id);
                    }
                    if q.kind == "file" && seen.kind == "stream" || q.name.is_empty() || !q.from_browser {
                        q.name = if seen.kind == "stream" && !q.title.is_empty() { names::clean(&q.title) } else { seen.name };
                    }
                    if seen.kind == "stream" && !q.name.ends_with(".mp4") {
                        let ending = names::ending(&q.name);
                        q.name = format!("{}.mp4", q.name.strip_suffix(&format!(".{ending}")).filter(|_| matches!(ending.as_str(), "m3u8" | "mpd")).unwrap_or(&q.name));
                    }
                    if q.title.is_empty() {
                        q.title = seen.title;
                    }
                    (q.kind, q.size, q.seconds, q.choices, q.found, q.reply, q.step) = (seen.kind, seen.size, seen.seconds, seen.choices, seen.found, seen.reply, "ready");
                    if q.trusted {
                        drop(inner);
                        return self.accept(id, &json!({}));
                    }
                }
                // The browser has the file, so its own download is the better way.
                Err(_) if expected.is_some() => return drop(inner).then_browser(&self, id),
                Err(e) => (q.step, q.error) = ("failed", e.code.into()),
            }
            drop(inner);
            self.say(&self.questions());
        });
    }

    fn reject(&self, id: u64, how: &str) {
        let gone: Vec<Question> = self.inner().questions.extract_if(.., |q| q.id == id).collect();
        for question in gone {
            question.client.stop();
            if let Some(answer) = question.answer {
                answer(how, "");
            }
        }
        self.say(&self.questions());
    }

    /// Makes a download out of a question.
    fn accept(self: &Arc<Self>, id: u64, command: &Value) {
        let mut inner = self.inner();
        let Some(at) = inner.questions.iter().position(|q| q.id == id && q.step == "ready") else { return };
        let mut q = inner.questions.remove(at);
        let chosen = text(command, "folder");
        let mut name = names::clean(command["name"].as_str().unwrap_or(&q.name));
        if name.is_empty() {
            name = q.name.clone();
        }
        let only_sound = command["sound"] == json!(true);
        let choice = q.choices.get(command["choice"].as_u64().unwrap_or(0) as usize);
        let (height, bandwidth) = choice.map_or((0, 0), |c| (c.height, c.bandwidth));
        let later = command["later"] == json!(true);
        let earlier = inner.same(&q).filter(|_| command["anew"] != json!(true));
        let new = if let Some(earlier) = earlier {
            // The address of an unfinished download is new again.
            let item = inner.store.items.iter_mut().find(|i| i.id == earlier);
            if let Some(item) = item {
                (item.url, item.referrer, item.user_agent) = (q.url.clone(), q.referrer.clone(), q.user_agent.clone());
                item.error.clear();
                item.state = if later { "paused" } else { "queued" }.into();
            }
            earlier
        } else {
            let mut folder = if chosen.is_empty() { self.folder(&inner) } else { chosen.into() };
            if inner.store.settings.sort && command["folder"].as_str().unwrap_or_default().is_empty() {
                folder = folder.join(match names::category(&name) {
                    "video" => "Videos",
                    "music" => "Music",
                    "document" => "Documents",
                    "program" => "Programs",
                    "archive" => "Archives",
                    "picture" => "Pictures",
                    _ => "Other",
                });
            }
            let path = names::free(&folder, &name, |p| inner.store.items.iter().any(|i| i.is_open() && i.path() == p));
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            inner.store.items.push(Item {
                id: q.id, kind: q.kind.into(), url: q.url.clone(), name, folder, referrer: q.referrer.clone(), user_agent: q.user_agent.clone(), page: q.page.clone(),
                title: q.title.clone(), size: q.size, state: if later { "paused" } else { "queued" }.into(), added: now(), height, bandwidth, only_sound,
                private: q.private, now: !later, ..Item::default()
            });
            q.id
        };
        inner.who.insert(new, q.who.clone());
        let mut token = String::new();
        if command["always"] == json!(true) && q.from_browser {
            if inner.store.settings.token.is_empty() {
                inner.store.settings.token = random();
            }
            inner.store.settings.token_new = false;
            inner.store.save_settings();
            token.clone_from(&inner.store.settings.token);
        }
        // The open answer goes on as the download if there is room, so a link that works once is not asked twice.
        let room = inner.active.len() < inner.store.settings.parallel.max(1) || q.from_browser;
        let mut started = None;
        if !later && room && earlier.is_none() && q.reply.is_some() {
            started = Some(inner.begin(new, Some(q.client.clone())));
        }
        let private = q.private;
        drop(inner);
        if let Some(run) = started {
            self.clone().work(new, run, q.reply.take());
        }
        if let Some(answer) = q.answer.take() {
            answer("accepted", &token);
        }
        self.say(&json!({"type": "started", "id": new, "browser": q.from_browser, "private": private}));
        self.say(&self.questions());
        self.say(&self.settings());
        self.changed();
    }

    /// Several addresses at once, which start without a question each.
    fn add_many(self: &Arc<Self>, urls: Vec<url::Url>) {
        let mut inner = self.inner();
        for url in urls {
            let folder = self.folder(&inner);
            let name = names::of("", None, &url, "");
            let path = names::free(&folder, &name, |p| inner.store.items.iter().any(|i| i.is_open() && i.path() == p));
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let kind = if is_hls("", &url, b"") || is_dash("", &url) { "stream" } else { "file" };
            let id = inner.next;
            inner.next += 1;
            inner.store.items.push(Item { id, kind: kind.into(), url: url.into(), name, folder, state: "queued".into(), added: now(), ..Item::default() });
        }
        drop(inner);
        self.changed();
    }

    fn pause(&self, id: u64) {
        let mut inner = self.inner();
        if let Some(active) = inner.active.get(&id) {
            active.run.halt();
        }
        if let Some(item) = inner.store.items.iter_mut().find(|i| i.id == id && matches!(i.state.as_str(), "queued" | "active")) {
            item.state = "paused".into();
        }
    }

    fn resume(&self, id: u64, now: bool) {
        let mut inner = self.inner();
        // A download that is just stopping starts again once it has ended.
        if let Some(item) = inner.store.items.iter_mut().find(|i| i.id == id && matches!(i.state.as_str(), "paused" | "failed")) {
            (item.state, item.now) = ("queued".into(), now);
            item.error.clear();
        }
    }

    fn remove(&self, id: u64, file: bool) {
        let mut inner = self.inner();
        let Some(at) = inner.store.items.iter().position(|i| i.id == id) else { return };
        let item = inner.store.items.remove(at);
        inner.who.remove(&id);
        let run = inner.active.remove(&id).map(|a| a.run);
        drop(inner);
        std::thread::spawn(move || {
            if let Some(run) = run {
                run.halt();
                // Its connections still hold the file for a moment.
                for _ in 0..100 {
                    std::thread::sleep(Duration::from_millis(100));
                    if run.connections.load(Relaxed) == 0 {
                        break;
                    }
                }
            }
            if item.is_open() {
                discard(&names::part(&item.path()));
            } else if file && item.uri.is_empty() {
                let _ = fs::remove_file(item.path());
            }
        });
    }

    fn set(self: &Arc<Self>, key: &str, value: &Value) {
        let mut inner = self.inner();
        let s = &mut inner.store.settings;
        let string = value.as_str().unwrap_or_default().to_owned();
        let on = value.as_bool().unwrap_or(false);
        let number = value.as_u64().unwrap_or(0);
        match key {
            "theme" if ["system", "light", "dark"].contains(&string.as_str()) => s.theme = string,
            "lang" if ["auto", "th", "en"].contains(&string.as_str()) => s.lang = string,
            "folder" => s.folder = string,
            "sort" => s.sort = on,
            "connections" => s.connections = number.clamp(1, 32) as usize,
            "parallel" => s.parallel = number.clamp(1, 20) as usize,
            "limit" => {
                s.limit = number.min(10 << 20);
                self.limiter.set(s.limit * 1024);
            }
            "notify" => s.notify = on,
            "clipboard" => s.clipboard = on,
            "schedule" => s.schedule = on,
            "from" | "until" if string.len() == 5 && string.is_ascii() && string.as_bytes()[2] == b':' => *(if key == "from" { &mut s.from } else { &mut s.until }) = string,
            "proxy" => s.proxy = string.trim().into(),
            "auto_update" => s.auto_update = on,
            // The browser may start downloads only until the user takes that back.
            "trusted" if !on => {
                s.token.clear();
                s.token_new = false;
            }
            "trusted" if s.token.is_empty() => {
                s.token = random();
                s.token_new = true;
            }
            _ => return,
        }
        inner.store.save_settings();
        drop(inner);
        self.say(&self.settings());
        self.wake.notify_all();
    }

    /// What the interface asks for. Returns nothing for commands that belong to the window.
    pub fn command(self: &Arc<Self>, command: &Value) -> bool {
        let id = command["id"].as_u64().unwrap_or(0);
        match command["c"].as_str().unwrap_or_default() {
            "ready" => {
                for message in [self.settings(), self.list(), self.questions(), self.update_state()] {
                    self.say(&message);
                }
                return true;
            }
            "add" => {
                let given = text(command, "urls");
                let urls: Vec<url::Url> = given.split_whitespace().filter_map(|u| web(u).ok()).collect();
                match urls.as_slice() {
                    [] | [_] => self.add(given.trim()),
                    _ => self.add_many(urls),
                }
                return true;
            }
            "accept" => self.accept(id, command),
            "decline" => self.reject(id, "cancelled"),
            "browser" => self.reject(id, "browser"),
            "pick" => {
                let mut inner = self.inner();
                let client = Client::new(&inner.store.settings.proxy);
                let Some(q) = inner.question(id) else { return true };
                let Some((found, page)) = q.found.iter().find(|(f, _)| Some(f.url.as_str()) == command["url"].as_str()).cloned() else { return true };
                if q.page.is_empty() {
                    q.page.clone_from(&q.url);
                }
                (q.url, q.referrer, q.client) = (found.url, page, client);
                q.who = Who::new(&q.referrer, &q.user_agent, "", &q.url);
                (q.step, q.name) = ("looking", String::new());
                q.found.clear();
                drop(inner);
                self.say(&self.questions());
                self.clone().look(id, None);
                return true;
            }
            "pause" => self.pause(id),
            "resume" => self.resume(id, true),
            "pauseAll" | "resumeAll" => {
                let ids: Vec<u64> = self.inner().store.items.iter().map(|i| i.id).collect();
                for id in ids {
                    if command["c"] == json!("pauseAll") { self.pause(id) } else { self.resume(id, false) }
                }
            }
            "restart" => {
                // From the beginning, for example because the file was deleted.
                let mut inner = self.inner();
                if let Some(item) = inner.store.items.iter_mut().find(|i| i.id == id && i.state != "active") {
                    (item.parts, item.got, item.state, item.now, item.uri, item.thousandths) = (Vec::new(), 0, "queued".into(), true, String::new(), 0);
                    item.error.clear();
                }
            }
            "remove" => self.remove(id, command["file"] == json!(true)),
            "clear" => self.inner().store.items.retain(Item::is_open),
            // Android moved a file to the shared folder.
            "moved" => {
                if let Some(item) = self.inner().store.items.iter_mut().find(|i| i.id == id) {
                    item.uri = text(command, "uri");
                    let name = text(command, "name");
                    if !name.is_empty() {
                        item.name = name;
                    }
                }
            }
            "set" => {
                self.set(&text(command, "key"), &command["value"]);
                return true;
            }
            "update" => {
                match command["do"].as_str() {
                    Some("load") => self.clone().load_update(),
                    _ => self.look_for_update(true),
                }
                return true;
            }
            _ => return false,
        }
        self.changed();
        true
    }

    pub fn setting(&self, key: &str) -> Value {
        self.settings()["settings"][key].take()
    }

    /// Where the file of a finished download is, and what the check said about it.
    pub fn finished(&self, id: u64) -> Option<Item> {
        self.inner().store.items.iter().find(|i| i.id == id && i.state == "done").cloned()
    }

    pub fn item(&self, id: u64) -> Option<Item> {
        self.inner().store.items.iter().find(|i| i.id == id).cloned()
    }

    /// Something runs, waits in the queue or waits for the user.
    pub fn is_busy(&self) -> bool {
        let inner = self.inner();
        !inner.active.is_empty() || !inner.questions.is_empty() || inner.store.items.iter().any(|i| i.state == "queued")
    }

    fn look_for_update(self: &Arc<Self>, asked: bool) {
        {
            let mut inner = self.inner();
            let due = inner.checked.is_none_or(|t| t.elapsed() > UPDATES);
            if !asked && (!due || !inner.store.settings.auto_update) || matches!(inner.update, "loading" | "ready") {
                drop(inner);
                if asked {
                    self.say(&self.update_state());
                }
                return;
            }
            inner.checked = Some(Instant::now());
        }
        let core = self.clone();
        std::thread::spawn(move || {
            let client = Client::new(&core.inner().store.settings.proxy);
            let found = update::check(&client);
            let result = match &found {
                Err(e) => {
                    eprintln!("could not look for updates: {e}");
                    "failed"
                }
                Ok(r) if r.is_new() && r.asset(&core.config.kind).is_some() => "found",
                Ok(_) => "none",
            };
            if let (Ok(release), "found") = (found, result) {
                let mut inner = core.inner();
                (inner.release, inner.update) = (Some(release), "found");
            }
            core.say(&core.update_state());
            if asked {
                core.say(&json!({"type": "checked", "result": result}));
            } else if result == "found" {
                // It is only fetched here. The user decides when it takes the place of this version.
                core.load_update();
            }
        });
    }

    fn load_update(self: Arc<Self>) {
        let release = {
            let mut inner = self.inner();
            if matches!(inner.update, "loading" | "ready") {
                return;
            }
            let Some(release) = inner.release.clone() else { return };
            (inner.update, inner.percent) = ("loading", 0);
            release
        };
        self.say(&self.update_state());
        std::thread::spawn(move || {
            let client = Client::new(&self.inner().store.settings.proxy);
            let all = release.asset(&self.config.kind).map_or(1, |a| a.size);
            let done = update::load(&client, &self.config.data.join("update"), &release, &self.config.kind, |bytes| {
                let percent = bytes * 100 / all;
                if std::mem::replace(&mut self.inner().percent, percent) != percent {
                    self.say(&self.update_state());
                }
            });
            if let Err(e) = &done {
                eprintln!("could not load the update: {e}");
            }
            self.inner().update = if done.is_ok() { "ready" } else { "failed" };
            self.say(&self.update_state());
        });
    }

    /// The file of the update that waits to be installed, checked once more.
    pub fn update_file(&self) -> Option<PathBuf> {
        let inner = self.inner();
        let asset = inner.release.as_ref().filter(|_| inner.update == "ready")?.asset(&self.config.kind)?;
        let path = self.config.data.join("update").join(&asset.name);
        update::verify(&mut fs::File::open(&path).ok()?, asset).ok()?;
        Some(path)
    }

    /// Ends all downloads so that they can go on later.
    pub fn stop(&self) {
        let mut inner = self.inner();
        inner.quitting = true;
        inner.keep_state();
        inner.active.values().for_each(|a| a.run.halt());
        inner.store.save_items();
        let questions = std::mem::take(&mut inner.questions);
        let private: Vec<PathBuf> = inner.store.items.iter().filter(|i| i.private && i.is_open()).map(|i| names::part(&i.path())).collect();
        drop(inner);
        self.wake.notify_all();
        for question in questions {
            if let Some(answer) = question.answer {
                answer("browser", "");
            }
        }
        if !private.is_empty() {
            std::thread::sleep(Duration::from_millis(300));
            private.iter().for_each(|p| discard(p));
        }
    }
}

/// Goes on without the lock.
trait ThenBrowser {
    fn then_browser(self, core: &Core, id: u64);
}

impl ThenBrowser for () {
    fn then_browser(self, core: &Core, id: u64) {
        core.reject(id, "browser");
    }
}

fn discard(part: &Path) {
    // The name says that these are parts, so nothing else can be deleted by a mistake in the list.
    if part.to_string_lossy().ends_with(names::PART) {
        let _ = if part.is_dir() { fs::remove_dir_all(part) } else { fs::remove_file(part) };
    }
}

/// Compares without telling by the time how much is right.
fn same_text(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |all, (a, b)| all | a ^ b) == 0
}

impl Inner {
    fn question(&mut self, id: u64) -> Option<&mut Question> {
        self.questions.iter_mut().find(|q| q.id == id)
    }

    /// An unfinished download of the same file, which can go on with the new address.
    fn same(&self, q: &Question) -> Option<u64> {
        let fits = |i: &&Item| matches!(i.state.as_str(), "failed" | "paused") && i.kind == q.kind && (i.url == q.url && i.size == q.size || q.size > 0 && i.size == q.size && i.name == q.name && i.page == q.page);
        self.store.items.iter().filter(|_| q.kind == "file" && q.step == "ready").find(fits).map(|i| i.id)
    }

    fn begin(&mut self, id: u64, client: Option<Client>) -> Arc<Run> {
        let client = client.unwrap_or_else(|| Client::new(&self.store.settings.proxy));
        let item = self.store.items.iter_mut().find(|i| i.id == id);
        let run = match item {
            Some(item) => {
                item.state = "active".into();
                item.error.clear();
                Run::new(client, if item.kind == "file" { &item.parts } else { &[] }, item.size, &item.mark)
            }
            None => Run::new(client, &[], 0, ""),
        };
        let run = Arc::new(run);
        self.active.insert(id, Active { run: run.clone(), past: Vec::new() });
        run
    }

    /// Copies from the running downloads what has to survive the app.
    fn keep_state(&mut self) {
        for (id, active) in &self.active {
            if let Some(item) = self.store.items.iter_mut().find(|i| i.id == *id) {
                item.got = active.run.got.load(Relaxed);
                item.thousandths = active.run.thousandths.load(Relaxed);
                if item.kind == "file" {
                    (item.parts, item.size) = (active.run.parts(), active.run.size.load(Relaxed));
                    item.mark.clone_from(&active.run.mark.lock().unwrap());
                }
            }
        }
    }

    fn progress(&mut self) -> Option<Value> {
        if self.active.is_empty() {
            return None;
        }
        let items: Vec<Value> = self.active.iter_mut().map(|(id, a)| {
            let (got, size) = (a.run.got.load(Relaxed), a.run.size.load(Relaxed));
            let now = Instant::now();
            a.past.push((now, got));
            // The speed of the last five seconds jumps less than that of a moment.
            a.past.retain(|(t, _)| now - *t <= Duration::from_secs(5));
            let (then, before) = a.past[0];
            let time = (now - then).as_secs_f64();
            let speed = if time > 0.0 { got.saturating_sub(before) as f64 / time } else { 0.0 };
            // Where the connections are, in thousandths of the file.
            let parts: Vec<[u64; 2]> = if size > 0 { a.run.parts().iter().map(|p| [p.start, p.pos].map(|b| (u128::from(b) * 1000 / u128::from(size)) as u64)).collect() } else { vec![] };
            json!({"id": id, "got": got, "size": size, "speed": speed as u64, "connections": a.run.connections.load(Relaxed), "parts": parts,
                "thousandths": a.run.thousandths.load(Relaxed), "joining": a.run.joining.load(Relaxed), "resumes": a.run.can_resume.load(Relaxed)})
        }).collect();
        Some(json!({"type": "progress", "items": items}))
    }
}

struct Seen {
    kind: &'static str,
    name: String,
    title: String,
    size: u64,
    seconds: f64,
    html: bool,
    choices: Vec<Variant>,
    found: Vec<(scan::Found, String)>,
    reply: Option<Reply>,
}

/// What is behind an address. Pages are searched for videos only when `search` says so.
fn see(client: &Client, who: &Who, url: &str, search: bool) -> Result<Seen> {
    let reply = transfer::ask(client, url, who)?;
    let (kind, at, size) = (reply.kind(), reply.url.clone(), reply.extent().0.unwrap_or(0));
    let name = names::of("", reply.header("content-disposition").as_deref(), &web(url)?, &kind);
    let html = matches!(kind.as_str(), "text/html" | "application/xhtml+xml");
    let mut seen = Seen { kind: "file", name, title: String::new(), size, seconds: 0.0, html, choices: Vec::new(), found: Vec::new(), reply: None };
    let dash = is_dash(&kind, &at);
    if dash || is_hls(&kind, &at, b"") {
        let text = String::from_utf8_lossy(&reply.bytes(TEXT)?).into_owned();
        if !dash && !is_hls(&kind, &at, text.as_bytes()) {
            return Err(Fail::new("unsupported", "not a playlist"));
        }
        seen.kind = "stream";
        seen.choices = if dash { crate::playlist::dash(&text, &at)? } else { crate::playlist::hls(&text, &at)? };
        seen.seconds = stream::seconds(client, who, &seen.choices[0])?;
        seen.size = 0;
        return Ok(seen);
    }
    if html && search && size < 8 << 20 {
        let text = String::from_utf8_lossy(&reply.bytes(8 << 20)?).into_owned();
        seen.title = scan::title(&text);
        seen.found = scan::page(client, who, &text, &at);
        return Ok(seen);
    }
    seen.reply = Some(reply);
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schedule_goes_over_midnight() {
        assert!(within("23:30", "22:00", "06:00") && within("05:59", "22:00", "06:00") && !within("06:00", "22:00", "06:00"));
        assert!(within("10:00", "09:00", "17:00") && !within("08:59", "09:00", "17:00"));
    }

    #[test]
    fn tokens_are_compared() {
        assert!(same_text("abc", "abc") && !same_text("abc", "abd") && !same_text("abc", ""));
    }
}
