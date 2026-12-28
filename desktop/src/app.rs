//! The window, and what the interface asks of the system.

use crate::{Msg, Proxy, handover::Claim, platform, update};
use ingun_core::{Config, Core};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tao::{
    dpi::LogicalSize,
    event_loop::EventLoop,
    window::{Icon, Theme, Window, WindowBuilder},
};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, http::Response};

/// A window that nobody sees and that has nothing to do ends the program after this time.
const IDLE: Duration = Duration::from_secs(60);
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub struct App {
    core: Arc<Core>,
    dir: PathBuf,
    proxy: Proxy,
    // The view uses the window and the context, so it goes first.
    view: WebView,
    _context: WebContext,
    window: Window,
    #[cfg(not(target_os = "linux"))]
    _tray: Option<tray_icon::TrayIcon>,
    visible: bool,
    /// Messages for the interface wait until it is there.
    ready: bool,
    waiting: Vec<String>,
    over: bool,
    idle: Option<Instant>,
    next: update::Next,
    copied: String,
    thai: bool,
}

fn asset(path: &str) -> (&'static str, &'static [u8]) {
    match path {
        "/ui.css" => ("text/css", include_bytes!("../../ui/ui.css")),
        "/ui.js" => ("text/javascript", include_bytes!("../../ui/ui.js")),
        "/text.js" => ("text/javascript", include_bytes!("../../ui/text.js")),
        "/logo.png" => ("image/png", include_bytes!("../../ui/logo.png")),
        "/anuphan-latin-wght-normal.woff2" => ("font/woff2", include_bytes!("../../ui/anuphan-latin-wght-normal.woff2")),
        "/anuphan-thai-wght-normal.woff2" => ("font/woff2", include_bytes!("../../ui/anuphan-thai-wght-normal.woff2")),
        _ => ("text/html; charset=utf-8", include_bytes!("../../ui/index.html")),
    }
}

impl App {
    pub fn new(events: &EventLoop<Msg>, dir: PathBuf, hidden: bool, claim: Claim, urls: Vec<String>) -> Self {
        update::tidy();
        let proxy = events.create_proxy();
        let say = proxy.clone();
        let config = Config {
            data: dir.clone(),
            downloads: dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir),
            apps: dirs::data_local_dir(),
            kind: update::kind().into(),
        };
        let core = Core::start(config, Box::new(move |m| drop(say.send_event(Msg::Say(m.clone())))));
        let open = proxy.clone();
        claim.serve(core.clone(), move |urls| drop(open.send_event(Msg::Open(urls))));

        let icon = || include_bytes!(concat!(env!("OUT_DIR"), "/icon.rgba")).to_vec();
        let window = WindowBuilder::new()
            .with_title("IngUn Downloader")
            .with_inner_size(LogicalSize::new(980.0, 640.0))
            .with_min_inner_size(LogicalSize::new(420.0, 420.0))
            .with_window_icon(Icon::from_rgba(icon(), 64, 64).ok())
            .with_visible(!hidden)
            .build(events)
            .expect("a window");
        let mut context = WebContext::new(Some(dir.join("view")));
        let ui = proxy.clone();
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_custom_protocol("ingun".into(), |_, request| {
                let (kind, body) = asset(request.uri().path());
                Response::builder().header("Content-Type", kind).header("Content-Security-Policy", POLICY).body(body.into()).unwrap_or_default()
            })
            .with_url("ingun://ui/")
            .with_navigation_handler(|url| url.starts_with("ingun://ui/") || url.starts_with("http://ingun.ui/"))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_ipc_handler(move |request| drop(ui.send_event(Msg::Ui(request.into_body()))))
            .with_devtools(cfg!(debug_assertions));
        #[cfg(target_os = "linux")]
        let view = {
            use tao::platform::unix::WindowExtUnix;
            wry::WebViewBuilderExtUnix::build_gtk(builder, window.default_vbox().expect("a box"))
        };
        #[cfg(not(target_os = "linux"))]
        let view = builder.build(&window);
        let view = view.unwrap_or_else(|e| {
            platform::notify("IngUn Downloader", &format!("The web view of the system is missing: {e}"));
            std::thread::sleep(Duration::from_secs(2));
            std::process::exit(1)
        });
        let lang = core.setting("lang");
        let thai = if lang == json!("auto") { platform::is_thai() } else { lang == json!("th") };
        let mut app = Self {
            #[cfg(not(target_os = "linux"))]
            _tray: tray(&proxy, icon(), thai),
            core, dir, proxy, view, _context: context, window, visible: !hidden, ready: false, waiting: Vec::new(), over: false, idle: None, next: None, copied: String::new(), thai,
        };
        app.apply_theme();
        app.open(urls);
        app
    }

    fn apply_theme(&self) {
        self.window.set_theme(match self.core.setting("theme").as_str() {
            Some("dark") => Some(Theme::Dark),
            Some("light") => Some(Theme::Light),
            _ => None,
        });
    }

    fn send(&mut self, message: &Value) {
        let script = format!("receive({message})");
        if self.ready {
            let _ = self.view.evaluate_script(&script);
        } else {
            self.waiting.push(script);
        }
    }

    pub fn show(&mut self) {
        self.visible = true;
        self.window.set_visible(true);
        self.window.set_minimized(false);
        // Windows does not let a program in the background take the focus, but it may put its window on top.
        // Some window managers on Linux put a new window at the bottom when it gives that up.
        if cfg!(not(target_os = "linux")) {
            self.window.set_always_on_top(true);
            self.window.set_always_on_top(false);
        }
        self.window.set_focus();
    }

    /// Downloads go on without the window.
    pub fn close(&mut self) {
        if !self.core.is_busy() {
            self.over = true;
            return;
        }
        self.visible = false;
        self.window.set_visible(false);
        platform::notify("IngUn Downloader", if self.thai { "ยังดาวน์โหลดต่ออยู่เบื้องหลัง เปิดโปรแกรมอีกครั้งเพื่อดูรายการ" } else { "Downloads go on in the background. Open the app again to see them." });
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Ends a program without a window once it has nothing left to do.
    pub fn next_look(&mut self) -> Instant {
        if self.visible || self.core.is_busy() {
            self.idle = None;
        } else if self.idle.get_or_insert_with(Instant::now).elapsed() >= IDLE {
            self.over = true;
        }
        Instant::now() + if self.visible { Duration::from_secs(3600) } else { Duration::from_secs(5) }
    }

    /// Offers an address that was just copied, if the user turned that on.
    pub fn focused(&mut self) {
        if self.core.setting("clipboard") != json!(true) {
            return;
        }
        let text = arboard::Clipboard::new().and_then(|mut c| c.get_text()).unwrap_or_default().trim().to_owned();
        if text != self.copied && text.len() < 4096 && !text.contains(char::is_whitespace) && (text.starts_with("https://") || text.starts_with("http://")) {
            self.copied.clone_from(&text);
            self.send(&json!({"type": "copied", "url": text}));
        }
    }

    fn open(&mut self, urls: Vec<String>) {
        let urls: Vec<String> = urls.into_iter().filter(|u| u.starts_with("http://") || u.starts_with("https://")).collect();
        // Another program sent these, so each of them is a question.
        for url in urls.iter().take(20) {
            self.core.command(&json!({"c": "add", "urls": url}));
        }
    }

    pub fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Say(message) => {
                match message["type"].as_str() {
                    Some("show") => self.show(),
                    // A download that the browser started on its own still shows itself.
                    Some("started") if message["browser"] == json!(true) => self.show(),
                    Some("ended") => self.notify(&message),
                    _ => {}
                }
                self.send(&message);
            }
            Msg::Ui(text) => {
                if let Ok(command) = serde_json::from_str::<Value>(&text) {
                    self.command(&command);
                }
            }
            Msg::Open(urls) => {
                self.show();
                self.open(urls);
            }
            Msg::Tray(what) => match what.as_str() {
                "quit" => self.over = true,
                "pause" => drop(self.core.command(&json!({"c": "pauseAll"}))),
                _ => self.show(),
            },
            #[cfg(feature = "testing")]
            Msg::Test(script) => {
                let dir = self.dir.clone();
                let _ = self.view.evaluate_script_with_callback(&script, move |result| {
                    let _ = std::fs::write(dir.join("did.new"), result).and_then(|()| std::fs::rename(dir.join("did.new"), dir.join("did")));
                });
            }
            Msg::Installed(Ok(next)) => {
                self.next = next;
                self.over = true;
            }
            Msg::Installed(Err(e)) => {
                eprintln!("could not update: {e}");
                self.send(&json!({"type": "notice", "code": "update"}));
            }
        }
    }

    fn notify(&self, message: &Value) {
        if self.core.setting("notify") != json!(true) || self.window.is_focused() && self.visible {
            return;
        }
        let bad = message["verdict"].as_str().is_some_and(|v| v.starts_with("t"));
        let title = match (message["ok"] == json!(true), bad, self.thai) {
            (_, true, true) => "พบไฟล์อันตราย",
            (_, true, false) => "Dangerous file found",
            (true, _, true) => "ดาวน์โหลดเสร็จแล้ว",
            (true, _, false) => "Download finished",
            (false, _, true) => "ดาวน์โหลดไม่สำเร็จ",
            (false, _, false) => "Download failed",
        };
        platform::notify(title, message["name"].as_str().unwrap_or_default());
    }

    fn command(&mut self, command: &Value) {
        if command["c"] == json!("ready") {
            self.ready = true;
            for script in std::mem::take(&mut self.waiting) {
                let _ = self.view.evaluate_script(&script);
            }
            self.send(&json!({"type": "system", "os": std::env::consts::OS, "lang": if platform::is_thai() { "th" } else { "en" }}));
        }
        if self.core.command(command) {
            if command["c"] == json!("set") {
                self.apply_theme();
            }
            return;
        }
        let item = || self.core.item(command["id"].as_u64().unwrap_or(0));
        match command["c"].as_str().unwrap_or_default() {
            // Not before the check is over, and not when it found something.
            "open" => {
                if let Some(item) = item().filter(|i| i.state == "done" && i.verdict != "checking" && !i.verdict.starts_with('t')) {
                    platform::open(&item.path().to_string_lossy());
                }
            }
            "reveal" => {
                if let Some(item) = item() {
                    let path = item.path();
                    if path.exists() { platform::reveal(&path) } else { platform::open(&item.folder.to_string_lossy()) }
                }
            }
            "page" => {
                if let Some(item) = item().filter(|i| i.page.starts_with("http://") || i.page.starts_with("https://")) {
                    platform::open(&item.page);
                }
            }
            "copy" => {
                if let Some(item) = item() {
                    let _ = arboard::Clipboard::new().and_then(|mut c| c.set_text(item.url));
                }
            }
            "folder" => {
                let start = command["start"].as_str().unwrap_or_default();
                if let Some(folder) = platform::pick_folder(&self.window, start) {
                    self.send(&json!({"type": "folder", "for": command["for"], "path": folder}));
                }
            }
            "browserDefault" => platform::ask_browser(&self.dir),
            "releases" => platform::open(&ingun_core::update::page()),
            "install" => {
                let (core, proxy) = (self.core.clone(), self.proxy.clone());
                std::thread::spawn(move || {
                    let file = core.update_file().ok_or_else(|| "the file has changed".to_owned());
                    let done = file.and_then(|f: PathBuf| update::install(Path::new(&f)).map_err(|e| e.to_string()));
                    let _ = proxy.send_event(Msg::Installed(done));
                });
            }
            _ => {}
        }
    }

    pub fn shutdown(&mut self) {
        self.core.stop();
        if let Some(mut next) = self.next.take()
            && let Err(e) = next.spawn()
        {
            eprintln!("could not start the new version: {e}");
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn tray(proxy: &Proxy, icon: Vec<u8>, thai: bool) -> Option<tray_icon::TrayIcon> {
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent, menu::{Menu, MenuEvent, MenuItem}};
    let menu = Menu::new();
    for (id, th, en) in [("show", "เปิด IngUn Downloader", "Open IngUn Downloader"), ("pause", "หยุดทั้งหมดชั่วคราว", "Pause all"), ("quit", "ออกจากโปรแกรม", "Quit")] {
        menu.append(&MenuItem::with_id(id, if thai { th } else { en }, true, None)).ok()?;
    }
    let (chosen, clicked) = (proxy.clone(), proxy.clone());
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| drop(chosen.send_event(Msg::Tray(e.id.0))))));
    TrayIconEvent::set_event_handler(Some(move |e| {
        if cfg!(windows) && let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = clicked.send_event(Msg::Tray("show".into()));
        }
    }));
    TrayIconBuilder::new().with_tooltip("IngUn Downloader").with_icon(Icon::from_rgba(icon, 64, 64).ok()?).with_menu(Box::new(menu)).with_menu_on_left_click(!cfg!(windows)).build().ok()
}
