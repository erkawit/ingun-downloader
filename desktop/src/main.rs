//! IngUn Downloader for Windows, macOS and Linux: a window around the core, and the way in for IngUn Browser.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod handover;
mod platform;
mod update;

use std::path::PathBuf;
use tao::{
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
};

pub type Proxy = EventLoopProxy<Msg>;

/// Everything that the core, the interface and other processes report to the window.
#[derive(Debug)]
pub enum Msg {
    /// A message of the core for the interface.
    Say(serde_json::Value),
    /// A request from the interface.
    Ui(String),
    /// Another start of the program, maybe with addresses.
    Open(Vec<String>),
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Tray(String),
    /// An update is in place, or could not be put there.
    Installed(Result<update::Next, String>),
    /// A script for the interface, whose result a test waits for.
    #[cfg(feature = "testing")]
    Test(String),
}

pub fn data_dir() -> PathBuf {
    // INGUN_PROFILE gives a separate profile, for example for testing.
    std::env::var_os("INGUN_PROFILE").map(PathBuf::from).unwrap_or_else(|| dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("IngUn Downloader"))
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|a| a == "--add") {
        return handover::carry();
    }
    if arguments.iter().any(|a| a == "--version") {
        return println!("{}", ingun_core::update::VERSION);
    }
    update::wait_for_old(&arguments);
    let hidden = arguments.iter().any(|a| a == handover::BACKGROUND);
    let urls: Vec<String> = arguments.into_iter().filter(|a| !a.starts_with('-')).collect();
    let dir = data_dir();
    let Some(claim) = handover::claim(&dir) else {
        // The app is open already.
        if let Err(e) = handover::open(&dir, &urls) {
            eprintln!("could not reach the running app: {e}");
        }
        return;
    };
    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    #[cfg(feature = "testing")]
    listen_to_tests(dir.clone(), event_loop.create_proxy());
    let mut app = app::App::new(&event_loop, dir, hidden, claim, urls);
    event_loop.run(move |event, _, flow| {
        match event {
            Event::UserEvent(msg) => app.handle(msg),
            Event::Opened { urls } => app.handle(Msg::Open(urls.into_iter().map(String::from).collect())),
            Event::Reopen { .. } => app.show(),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => app.close(),
            Event::WindowEvent { event: WindowEvent::Focused(true), .. } => app.focused(),
            Event::LoopDestroyed => app.shutdown(),
            _ => {}
        }
        *flow = if app.is_over() { ControlFlow::Exit } else { ControlFlow::WaitUntil(app.next_look()) };
    });
}

/// A test leaves a script in the file "do" and finds what came out of it in "did".
#[cfg(feature = "testing")]
fn listen_to_tests(dir: PathBuf, proxy: Proxy) {
    std::thread::spawn(move || {
        loop {
            if let Ok(script) = std::fs::read_to_string(dir.join("do"))
                && std::fs::remove_file(dir.join("do")).is_ok()
            {
                let _ = proxy.send_event(Msg::Test(script));
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    });
}
