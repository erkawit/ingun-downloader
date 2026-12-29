//! One app per user, and how other processes of the same user reach it. IngUn Browser starts the program with `--add -`;
//! that process only carries the job to the app and the answer back. See docs/browser-contract.md.
//!
//! The way in is a named pipe or a socket in the user's own folder, which web pages cannot open.

use ingun_core::{Core, disk, store::Store};
use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Name, Stream, prelude::*};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

pub const BACKGROUND: &str = "--background";
/// The longest job that is read.
const LONGEST: u64 = 256 * 1024;

/// Belongs to the only running app. The lock is gone when the process ends, however it ends.
pub struct Claim {
    _lock: File,
    listener: LocalSocketListener,
}

type LocalSocketListener = interprocess::local_socket::Listener;

#[cfg(windows)]
fn address(secret: &str, _dir: &Path) -> io::Result<Name<'static>> {
    format!("ingun-downloader-{secret}").to_ns_name::<GenericNamespaced>()
}

#[cfg(unix)]
fn address(_secret: &str, dir: &Path) -> io::Result<Name<'static>> {
    let _ = std::marker::PhantomData::<GenericNamespaced>;
    dir.join("socket").to_fs_name::<interprocess::local_socket::GenericFilePath>().map(|n| n.into_owned())
}

/// Takes the place of the running app, or returns nothing if there is one.
pub fn claim(dir: &Path) -> Option<Claim> {
    fs::create_dir_all(dir).ok()?;
    #[cfg(unix)]
    let _ = fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    let lock = File::options().create(true).write(true).truncate(false).open(dir.join("lock")).ok()?;
    lock.try_lock().ok()?;
    // The name of the pipe is only known to those who can read this user's files.
    let mut secret = [0; 16];
    getrandom::fill(&mut secret).ok()?;
    let secret: String = secret.iter().map(|b| format!("{b:02x}")).collect();
    #[cfg(unix)]
    let _ = fs::remove_file(dir.join("socket"));
    let listener = ListenerOptions::new().name(address(&secret, dir).ok()?).create_sync().inspect_err(|e| eprintln!("no way in: {e}")).ok()?;
    disk::replace(&dir.join("instance"), secret.as_bytes()).ok()?;
    Some(Claim { _lock: lock, listener })
}

fn connect(dir: &Path) -> io::Result<Stream> {
    Stream::connect(address(&fs::read_to_string(dir.join("instance"))?, dir)?)
}

/// Shows the running app, with new addresses if there are any.
pub fn open(dir: &Path, urls: &[String]) -> io::Result<()> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        match connect(dir) {
            Ok(mut stream) => {
                writeln!(stream, "{}", json!({"open": urls}))?;
                let _ = stream.read(&mut [0; 1]);
                return Ok(());
            }
            // It is just starting.
            Err(e) if Instant::now() > end => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

impl Claim {
    /// Takes requests until the app ends.
    pub fn serve(self, core: Arc<Core>, open: impl Fn(Vec<String>) + Send + Sync + 'static) {
        let open = Arc::new(open);
        std::thread::spawn(move || {
            let claim = self;
            for stream in claim.listener.incoming() {
                let Ok(stream) = stream else {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let (core, open) = (core.clone(), open.clone());
                std::thread::spawn(move || serve(&core, stream, &*open));
            }
        });
    }
}

fn serve(core: &Arc<Core>, stream: Stream, open: &dyn Fn(Vec<String>)) {
    let stream = Arc::new(stream);
    let mut send = &*stream;
    let mut receive = BufReader::new(&*stream);
    let mut line = String::new();
    if (&mut receive).take(LONGEST).read_line(&mut line).is_err() {
        return;
    }
    let Ok(request) = serde_json::from_str::<Value>(&line) else { return };
    if let Some(urls) = request["open"].as_array() {
        return open(urls.iter().filter_map(|u| u.as_str().map(str::to_owned)).collect());
    }
    if request["kind"] != json!("state") && writeln!(send, "{}", json!({"v": 1, "state": "asking"})).is_err() {
        return;
    }
    let back = stream.clone();
    // Any program of this user can start the app this way, so only the token proves who asks.
    let question = core.offer(&request, false, Box::new(move |state, token| {
        let mut answer = json!({"v": 1, "state": state});
        if !token.is_empty() {
            answer["token"] = json!(token);
        }
        let _ = writeln!(&*back, "{answer}");
    }));
    // The other side says nothing more. It is gone when the browser no longer waits.
    let _ = receive.read(&mut [0; 1]);
    if let Some(id) = question {
        core.withdraw(id);
    }
}

/// Carries a job from the browser to the app, which it starts if needed. This process never becomes the app, because the
/// browser may end it at any time.
pub fn carry() {
    if let Err(e) = try_to_carry() {
        eprintln!("the job was not taken: {e}");
        let _ = writeln!(io::stdout(), "{}", json!({"v": 1, "state": "browser"}));
    }
}

fn try_to_carry() -> io::Result<()> {
    let mut line = String::new();
    BufReader::new(io::stdin().take(LONGEST + 1)).read_line(&mut line)?;
    if line.len() as u64 > LONGEST {
        return Err(io::Error::other("the job is too long"));
    }
    let job: Value = serde_json::from_str(&line)?;
    let dir = crate::data_dir();
    let mut stream = match connect(&dir) {
        Ok(stream) => stream,
        Err(_) if job["kind"] == json!("state") => {
            let mut store = Store::open(&dir);
            store.settings.browser_default = if job["default"] == json!(true) { "yes" } else { "no" }.into();
            store.save_settings();
            return writeln!(io::stdout(), "{}", json!({"v": 1, "state": "accepted"}));
        }
        Err(_) => {
            start(&std::env::current_exe()?)?;
            let end = Instant::now() + Duration::from_millis(4500);
            loop {
                match connect(&dir) {
                    Ok(stream) => break stream,
                    Err(e) if Instant::now() > end => return Err(e),
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        }
    };
    writeln!(stream, "{job}")?;
    let mut last = false;
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        last = !line.contains("\"asking\"");
        // The browser may have stopped listening.
        if writeln!(io::stdout(), "{line}").and_then(|()| io::stdout().flush()).is_err() || last {
            break;
        }
    }
    if last { Ok(()) } else { Err(io::Error::other("the app ended")) }
}

/// Starts the app on its own, so that it lives on when this process is ended.
fn start(program: &Path) -> io::Result<()> {
    let new = || {
        let mut command = Command::new(program);
        command.arg(BACKGROUND).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        command
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED: u32 = 0x8;
        const NEW_GROUP: u32 = 0x200;
        const LEAVE_JOB: u32 = 0x0100_0000;
        // Leaving the job of the browser is not always allowed.
        new().creation_flags(DETACHED | NEW_GROUP | LEAVE_JOB).spawn().or_else(|_| new().creation_flags(DETACHED | NEW_GROUP).spawn()).map(drop)
    }
    #[cfg(unix)]
    {
        std::os::unix::process::CommandExt::process_group(&mut new(), 0).spawn().map(drop)
    }
}
