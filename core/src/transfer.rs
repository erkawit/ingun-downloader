//! One file over several connections. A connection that has nothing left to do takes over half of the largest rest.

use crate::{
    disk,
    fail::{Fail, Result},
    http::{Client, Reply, Who},
    limit::Limiter,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    path::Path,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

/// The end of a file whose size the server did not tell.
pub const OPEN: u64 = u64::MAX;
/// Less than this is not worth a connection of its own.
const LEAST: u64 = 512 * 1024;
/// How often in a row a download may fail before it gives up. The waits add up to about two minutes.
const TRIES: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub start: u64,
    pub pos: u64,
    pub end: u64,
}

struct Slot {
    part: Part,
    busy: bool,
}

/// What is shared between a running download and those who look at it.
pub struct Run {
    pub client: Client,
    pub stop: AtomicBool,
    /// Bytes so far, and in all or 0 when unknown.
    pub got: AtomicU64,
    pub size: AtomicU64,
    pub connections: AtomicUsize,
    /// "loading" or "joining".
    pub joining: AtomicBool,
    /// How many thousandths of a video are done, because its size is only known at the end.
    pub thousandths: AtomicU64,
    pub mark: Mutex<String>,
    pub can_resume: AtomicBool,
    slots: Mutex<Vec<Slot>>,
}

impl Run {
    pub fn new(client: Client, parts: &[Part], size: u64, mark: &str) -> Self {
        Self {
            client,
            stop: AtomicBool::new(false),
            got: AtomicU64::new(parts.iter().map(|p| p.pos - p.start).sum()),
            size: AtomicU64::new(size),
            connections: AtomicUsize::new(0),
            joining: AtomicBool::new(false),
            thousandths: AtomicU64::new(0),
            mark: Mutex::new(mark.into()),
            can_resume: AtomicBool::new(!parts.is_empty()),
            slots: Mutex::new(parts.iter().map(|p| Slot { part: *p, busy: false }).collect()),
        }
    }

    /// Ends the transfer now, even in the middle of a read.
    pub fn halt(&self) {
        self.stop.store(true, Relaxed);
        self.client.stop();
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    fn slots(&self) -> MutexGuard<'_, Vec<Slot>> {
        self.slots.lock().unwrap()
    }

    /// Starts from the beginning of the file.
    pub fn forget(&self) {
        self.slots().clear();
        self.got.store(0, Relaxed);
    }

    pub fn parts(&self) -> Vec<Part> {
        let mut parts: Vec<Part> = self.slots().iter().map(|s| s.part).collect();
        parts.sort_by_key(|p| p.start);
        // Finished neighbours are one part from then on.
        parts.dedup_by(|next, last| {
            let joined = last.pos == last.end && last.end == next.start;
            if joined {
                (last.pos, last.end) = (next.pos, next.end);
            }
            joined
        });
        parts
    }

    /// Work for one more connection.
    fn take(&self) -> Option<usize> {
        let mut slots = self.slots();
        if let Some(i) = slots.iter().position(|s| !s.busy && s.part.pos < s.part.end) {
            slots[i].busy = true;
            return Some(i);
        }
        if !self.can_resume.load(Relaxed) {
            return None;
        }
        let largest = slots.iter_mut().filter(|s| s.busy && s.part.end != OPEN).max_by_key(|s| s.part.end - s.part.pos)?;
        let Part { pos, end, .. } = largest.part;
        if end - pos < 2 * LEAST {
            return None;
        }
        let middle = pos + (end - pos) / 2;
        largest.part.end = middle;
        slots.push(Slot { part: Part { start: middle, pos: middle, end }, busy: true });
        Some(slots.len() - 1)
    }

    fn wait(&self, time: Duration) {
        let steps = time.as_millis() / 100;
        for _ in 0..steps {
            if self.is_stopped() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn wait_after(&self, failures: u32) {
        self.wait(Duration::from_secs(1 << failures.min(5)));
    }
}

/// Everything a download needs besides its state.
pub struct Task<'a> {
    pub url: &'a str,
    pub who: &'a Who,
    pub path: &'a Path,
    pub connections: usize,
    pub limiter: &'a Limiter,
}

/// Loads the file to `path`. `first` is an answer from the beginning of the file that is already open.
pub fn load(task: &Task, run: &Run, first: Option<Reply>) -> Result<()> {
    let first = first.filter(|_| run.slots().is_empty());
    let file = disk::open(task.path).map_err(Fail::disk)?;
    let mut failures = 0;
    let mut first = first;
    // The first connection finds out what the server can do.
    while run.slots().is_empty() {
        let reply = match first.take() {
            Some(reply) => Ok(reply),
            None => begin(task, run),
        };
        match reply {
            Ok(reply) => {
                prepare(run, &reply, &file)?;
                return work(task, run, &file, Some(reply));
            }
            Err(e) => {
                failures += 1;
                if run.is_stopped() || !e.may_pass() || failures >= TRIES {
                    return Err(e);
                }
                run.wait_after(failures);
            }
        }
    }
    work(task, run, &file, None)
}

/// Asks for the whole file in a way that shows whether the server can continue later.
pub fn ask(client: &Client, url: &str, who: &Who) -> Result<Reply> {
    let reply = client.get(url, who, Some((0, None)), None)?;
    // An empty file has no first byte.
    let reply = if reply.status == 416 { client.get(url, who, None, None)? } else { reply };
    let reply = reply.ok()?;
    if reply.extent().1 != 0 { client.get(url, who, None, None)?.ok() } else { Ok(reply) }
}

fn begin(task: &Task, run: &Run) -> Result<Reply> {
    ask(&run.client, task.url, task.who)
}

fn prepare(run: &Run, reply: &Reply, file: &File) -> Result<()> {
    let size = reply.extent().0;
    run.can_resume.store(reply.status == 206 && size.is_some(), Relaxed);
    run.got.store(0, Relaxed);
    run.size.store(size.unwrap_or(0), Relaxed);
    *run.mark.lock().unwrap() = reply.mark();
    // Reserving the size shows early that the disk is too small, on systems that count it.
    file.set_len(0).and_then(|()| file.set_len(size.unwrap_or(0))).map_err(Fail::disk)?;
    let part = Part { start: 0, pos: 0, end: size.unwrap_or(OPEN) };
    *run.slots() = vec![Slot { part, busy: false }];
    Ok(())
}

fn work(task: &Task, run: &Run, file: &File, first: Option<Reply>) -> Result<()> {
    // A server that refuses one connection more than it likes gets fewer.
    let most = AtomicUsize::new(if run.can_resume.load(Relaxed) { task.connections.max(1) } else { 1 });
    let failure = Mutex::new(None);
    let failures = AtomicU64::new(0);
    let mut first = first;
    // Once is enough, unless a connection gave up its part just when the others found nothing left to do.
    while run.slots().iter().any(|s| s.part.pos < s.part.end) {
        std::thread::scope(|scope| {
            for _ in 0..most.load(Relaxed) {
                let (first, most, failure, failures) = (first.take(), &most, &failure, &failures);
                // The first connection is the only one that has an answer already, so it must take the first part.
                let index = if first.is_some() { run.take() } else { None };
                scope.spawn(move || connection(task, run, file, first.zip(index), most, failure, failures));
            }
        });
        if run.is_stopped() {
            return Err(Fail::new("stopped", ""));
        }
        if let Some(e) = failure.lock().unwrap().take() {
            return Err(e);
        }
    }
    // The end of a file of unknown size may lie before that of an earlier try.
    file.set_len(run.slots().iter().map(|s| s.part.end).max().unwrap_or(0)).and_then(|()| file.sync_all()).map_err(Fail::disk)
}

fn connection(task: &Task, run: &Run, file: &File, first: Option<(Reply, usize)>, most: &AtomicUsize, failure: &Mutex<Option<Fail>>, failures: &AtomicU64) {
    run.connections.fetch_add(1, Relaxed);
    let mut first = first;
    loop {
        if run.is_stopped() || failure.lock().unwrap().is_some() {
            break;
        }
        let (reply, index) = match first.take() {
            Some((reply, index)) => (Some(reply), index),
            None => match run.take() {
                Some(index) => (None, index),
                None => break,
            },
        };
        let before = run.slots()[index].part.pos;
        let result = fetch(task, run, file, index, reply);
        let after = {
            let mut slots = run.slots();
            slots[index].busy = false;
            slots[index].part.pos
        };
        if after > before {
            failures.store(0, Relaxed);
        }
        let Err(e) = result else { continue };
        if run.is_stopped() {
            break;
        }
        // Another connection can go on with this part, if one is left.
        if e.code != "disk" && e.code != "changed" && run.connections.load(Relaxed) > 1 && most.load(Relaxed) > 1 {
            most.fetch_sub(1, Relaxed);
            if run.connections.fetch_sub(1, Relaxed) > 1 {
                return;
            }
            // The others left at the same moment, so this one has to stay.
            run.connections.fetch_add(1, Relaxed);
        }
        let count = failures.fetch_add(1, Relaxed) + 1;
        // A refusal can be the answer to too many connections, so it gets a second chance.
        let hopeless = !(e.may_pass() || matches!(e.code, "refused" | "gone") && count < 3 && after > 0);
        if hopeless || count >= TRIES.into() {
            *failure.lock().unwrap() = Some(e);
            break;
        }
        // A server that ends each connection after a while should not cost time.
        if after > before { run.wait(Duration::from_millis(200)) } else { run.wait_after(count as u32) }
    }
    run.connections.fetch_sub(1, Relaxed);
}

/// Loads one part until it ends or something goes wrong.
fn fetch(task: &Task, run: &Run, file: &File, index: usize, reply: Option<Reply>) -> Result<()> {
    let Part { pos, end, .. } = run.slots()[index].part;
    let mut reply = match reply {
        Some(reply) => reply,
        None if end == OPEN || !run.can_resume.load(Relaxed) => {
            // This server only sends the file from its beginning.
            let reply = begin(task, run)?;
            prepare_again(run, index, &reply);
            reply
        }
        None => {
            let mark = run.mark.lock().unwrap().clone();
            let reply = run.client.get(task.url, task.who, Some((pos, Some(end - 1))), Some(&mark).filter(|m| !m.is_empty()).map(|m| m.as_str()))?.ok()?;
            let size = run.size.load(Relaxed);
            if reply.status != 206 || reply.extent().1 != pos || reply.extent().0.is_some_and(|s| s != size) {
                return Err(Fail::new("changed", "the server has another file now"));
            }
            reply
        }
    };
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let step = task.limiter.step();
        let read = reply.body.read(&mut buffer[..step]).map_err(|e| Fail::new("network", e.to_string()))?;
        if run.is_stopped() {
            return Err(Fail::new("stopped", ""));
        }
        let Part { pos, end, .. } = run.slots()[index].part;
        if read == 0 {
            if end == OPEN {
                run.slots()[index].part.end = pos;
                run.size.store(pos, Relaxed);
                return Ok(());
            }
            return if pos >= end { Ok(()) } else { Err(Fail::new("network", "the connection ended early")) };
        }
        let read = (read as u64).min(end.saturating_sub(pos)) as usize;
        disk::write_at(file, &buffer[..read], pos).map_err(Fail::disk)?;
        let done = {
            let mut slots = run.slots();
            let part = &mut slots[index].part;
            // The end may have moved closer meanwhile. The other connection writes the same bytes there.
            let new = (pos + read as u64).min(part.end);
            run.got.fetch_add(new - pos, Relaxed);
            part.pos = new;
            new >= part.end
        };
        if done {
            return Ok(());
        }
        task.limiter.pay(read, || run.is_stopped());
    }
}

fn prepare_again(run: &Run, index: usize, reply: &Reply) {
    let size = reply.extent().0;
    let part = &mut run.slots()[index].part;
    *part = Part { start: 0, pos: 0, end: size.unwrap_or(OPEN) };
    run.got.store(0, Relaxed);
    run.size.store(size.unwrap_or(0), Relaxed);
}
