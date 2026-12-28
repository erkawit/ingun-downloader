//! Loads the pieces of a streamed video and joins them into one file.

use crate::{

    fail::{Fail, Result},
    http::{Client, Who},
    limit::Limiter,
    mp4::{Batch, Fragments, Frame, Writer},
    playlist::{self, Key, Piece, Pieces, Source, Variant},
    transfer::Run,
    ts::{Demuxer, Plain},
};
use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufWriter, Read},
    path::{Path, PathBuf},
    sync::{Mutex, atomic::Ordering::Relaxed},
};

const PLAYLIST: u64 = 32 << 20;
/// Large files are fetched in steps of this size, because servers name them as one piece.
const STEP: u64 = 4 << 20;
const LARGEST_PIECE: u64 = 512 << 20;
const TRIES: u32 = 8;

/// The tracks to load: the picture, often with sound in it, and the sound if it is apart.
pub struct Plan {
    tracks: Vec<Pieces>,
}

fn read(client: &Client, who: &Who, source: &Source) -> Result<Pieces> {
    match source {
        Source::Pieces(pieces) => Ok(pieces.clone()),
        Source::Playlist(url) => {
            let (url, _, text) = client.text(url, who, PLAYLIST)?;
            playlist::hls_pieces(&text, &url)
        }
    }
}

/// Reads the playlist behind an address.
pub fn variants(client: &Client, who: &Who, url: &str) -> Result<Vec<Variant>> {
    let (url, kind, text) = client.text(url, who, PLAYLIST)?;
    if playlist::is_hls(&kind, &url, text.as_bytes()) {
        playlist::hls(&text, &url)
    } else {
        playlist::dash(&text, &url)
    }
}

/// How long a video is. This finds out early whether it can be loaded at all.
pub fn seconds(client: &Client, who: &Who, variant: &Variant) -> Result<f64> {
    read(client, who, &variant.video).map(|p| p.seconds)
}

pub fn plan(client: &Client, who: &Who, variant: &Variant, only_sound: bool) -> Result<Plan> {
    let sources = match (&variant.audio, only_sound) {
        (Some(audio), true) => vec![audio],
        (Some(audio), false) => vec![&variant.video, audio],
        (None, _) => vec![&variant.video],
    };
    let mut tracks = Vec::new();
    for source in sources {
        let mut pieces = read(client, who, source)?;
        split(client, who, &mut pieces)?;
        tracks.push(pieces);
    }
    Ok(Plan { tracks })
}

/// Turns a piece that is a whole file into steps, so that it can be continued and use several connections.
fn split(client: &Client, who: &Who, pieces: &mut Pieces) -> Result<()> {
    let [piece] = pieces.list.as_slice() else { return Ok(()) };
    if !piece.whole {
        return Ok(());
    }
    let piece = piece.clone();
    let reply = client.get(&piece.url, who, Some((0, Some(0))), None)?.ok()?;
    let Some(size) = reply.extent().0.filter(|s| reply.status == 206 && *s > STEP) else { return Ok(()) };
    let count = size.div_ceil(STEP);
    pieces.list = (0..count).map(|i| Piece { range: Some((i * STEP, ((i + 1) * STEP).min(size) - 1)), seconds: piece.seconds / count as f64, whole: false, ..piece.clone() }).collect();
    Ok(())
}

fn place(folder: &Path, track: usize, index: usize) -> PathBuf {
    folder.join(format!("{track}-{index:06}"))
}

pub struct Task<'a> {
    pub who: &'a Who,
    /// Holds the pieces until all are there.
    pub folder: &'a Path,
    pub connections: usize,
    pub limiter: &'a Limiter,
}

pub fn load(task: &Task, run: &Run, plan: &Plan) -> Result<()> {
    fs::create_dir_all(task.folder).map_err(Fail::disk)?;
    // The pieces on the disk only fit the same playlist.
    let shape = plan.tracks.iter().map(|t| format!("{} {:.1}", t.list.len(), t.seconds)).collect::<Vec<_>>().join(",");
    let note = task.folder.join("shape");
    if fs::read_to_string(&note).unwrap_or_default() != shape {
        fs::remove_dir_all(task.folder).and_then(|()| fs::create_dir_all(task.folder)).and_then(|()| fs::write(&note, &shape)).map_err(Fail::disk)?;
    }
    // In the order of time, so that both tracks grow together.
    let mut order: Vec<(f64, usize, usize)> = Vec::new();
    for (t, track) in plan.tracks.iter().enumerate() {
        let mut at = 0.0;
        for (i, piece) in track.list.iter().enumerate() {
            order.push((at, t, i));
            at += piece.seconds;
        }
    }
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let all = order.len().max(1) as u64;
    order.retain(|(_, t, i)| match place(task.folder, *t, *i).metadata() {
        Ok(file) => {
            run.got.fetch_add(file.len(), Relaxed);
            false
        }
        Err(_) => true,
    });
    let done = std::sync::atomic::AtomicU64::new(all - order.len() as u64);
    run.thousandths.store(done.load(Relaxed) * 1000 / all, Relaxed);
    let queue = Mutex::new(order.into_iter());
    let failure = Mutex::new(None);
    let keys = Mutex::new(HashMap::new());
    std::thread::scope(|scope| {
        for _ in 0..task.connections.max(1) {
            scope.spawn(|| {
                run.connections.fetch_add(1, Relaxed);
                loop {
                    let next = queue.lock().unwrap().next();
                    let Some((_, t, i)) = next.filter(|_| !run.is_stopped() && failure.lock().unwrap().is_none()) else { break };
                    if let Err(e) = piece(task, run, &plan.tracks[t].list[i], &place(task.folder, t, i), &keys) {
                        *failure.lock().unwrap() = Some(e);
                        break;
                    }
                    run.thousandths.store((done.fetch_add(1, Relaxed) + 1) * 1000 / all, Relaxed);
                }
                run.connections.fetch_sub(1, Relaxed);
            });
        }
    });
    if run.is_stopped() {
        return Err(Fail::new("stopped", ""));
    }
    failure.into_inner().unwrap().map_or(Ok(()), Err)
}

fn piece(task: &Task, run: &Run, piece: &Piece, path: &Path, keys: &Mutex<HashMap<String, [u8; 16]>>) -> Result<()> {
    let mut failures = 0;
    loop {
        let before = run.got.load(Relaxed);
        let mut counted = 0;
        match fetch(task, run, piece, &mut counted).and_then(|data| decrypt(task, run, data, piece.key.as_ref(), keys)) {
            Ok(data) => {
                let part = path.with_extension("part");
                return fs::write(&part, data).and_then(|()| fs::rename(part, path)).map_err(Fail::disk);
            }
            Err(e) => {
                run.got.fetch_sub(counted.min(before.max(counted)), Relaxed);
                failures += 1;
                if run.is_stopped() || failures >= if e.may_pass() { TRIES } else { 2 } {
                    return Err(e);
                }
                run.wait_after(failures);
            }
        }
    }
}

fn fetch(task: &Task, run: &Run, piece: &Piece, counted: &mut u64) -> Result<Vec<u8>> {
    let mut reply = run.client.get(&piece.url, task.who, piece.range.map(|(a, b)| (a, Some(b))), None)?.ok()?;
    if piece.range.is_some() && reply.status != 206 {
        return Err(Fail::new("unsupported", "the server does not send parts of files"));
    }
    let mut data = Vec::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let read = reply.body.read(&mut buffer[..task.limiter.step()]).map_err(|e| Fail::new("network", e.to_string()))?;
        if run.is_stopped() {
            return Err(Fail::new("stopped", ""));
        }
        if read == 0 {
            return Ok(data);
        }
        data.extend(&buffer[..read]);
        if data.len() as u64 > LARGEST_PIECE {
            return Err(Fail::new("unsupported", "a very large piece"));
        }
        *counted += read as u64;
        run.got.fetch_add(read as u64, Relaxed);
        task.limiter.pay(read, || run.is_stopped());
    }
}

fn decrypt(task: &Task, run: &Run, mut data: Vec<u8>, key: Option<&Key>, keys: &Mutex<HashMap<String, [u8; 16]>>) -> Result<Vec<u8>> {
    let Some(key) = key else { return Ok(data) };
    let known = keys.lock().unwrap().get(&key.url).copied();
    let secret = match known {
        Some(secret) => secret,
        None => {
            let bytes = run.client.get(&key.url, task.who, None, None)?.ok()?.bytes(4096)?;
            // Anything but a plain key means that a protection system is at work.
            let secret: [u8; 16] = bytes.as_slice().try_into().map_err(|_| Fail::new("drm", "the key is protected"))?;
            keys.lock().unwrap().insert(key.url.clone(), secret);
            secret
        }
    };
    let length = cbc::Decryptor::<aes::Aes128>::new(&secret.into(), &key.iv.into()).decrypt_padded::<Pkcs7>(&mut data).map_err(|_| Fail::new("unsupported", "the video could not be decrypted"))?.len();
    data.truncate(length);
    Ok(data)
}

enum Reader {
    Fragments(Fragments),
    Transport(Demuxer),
    Plain(Plain),
}

/// One track of the playlist on its way into the file.
struct Input<'a> {
    pieces: &'a Pieces,
    number: usize,
    next: usize,
    /// The time that is written already.
    at: f64,
    group: usize,
    reader: Option<Reader>,
    /// Which track of the file the picture and the sound of this input go to.
    out: [Option<usize>; 2],
}

/// Joins the pieces. Returns the ending that fits the file.
pub fn assemble(run: &Run, plan: &Plan, folder: &Path, target: &Path) -> Result<&'static str> {
    run.joining.store(true, Relaxed);
    match join(run, plan, folder, target) {
        Err(e) if e.code == "unsupported" && plan.tracks.len() == 1 => {
            // Players understand the pieces in a row, even when this program does not.
            eprintln!("joined as they are, because of {e}");
            let mut out = BufWriter::new(File::create(target).map_err(Fail::disk)?);
            for i in 0..plan.tracks[0].list.len() {
                File::open(place(folder, 0, i)).and_then(|mut piece| std::io::copy(&mut piece, &mut out)).map_err(Fail::disk)?;
            }
            std::io::Write::flush(&mut out).map_err(Fail::disk)?;
            let mut head = [0; 8];
            File::open(target).and_then(|mut f| f.read_exact(&mut head)).map_err(Fail::disk)?;
            Ok(if &head[4..] == b"ftyp" || &head[4..] == b"styp" { "mp4" } else { "ts" })
        }
        result => result,
    }
}

fn join(run: &Run, plan: &Plan, folder: &Path, target: &Path) -> Result<&'static str> {
    let mut writer = Writer::new(BufWriter::with_capacity(1 << 20, File::create(target).map_err(Fail::disk)?)).map_err(Fail::disk)?;
    let mut inputs: Vec<Input> = plan.tracks.iter().enumerate().map(|(number, pieces)| Input { pieces, number, next: 0, at: 0.0, group: 0, reader: None, out: [None; 2] }).collect();
    // The time on the clock of the stream when each group starts. The picture decides, and the sound follows it.
    let mut starts: HashMap<usize, f64> = HashMap::new();
    let mut picture = false;
    while let Some(input) = inputs.iter_mut().filter(|i| i.next < i.pieces.list.len()).min_by(|a, b| a.at.total_cmp(&b.at)) {
        if run.is_stopped() {
            return Err(Fail::new("stopped", ""));
        }
        let piece = &input.pieces.list[input.next];
        let data = fs::read(place(folder, input.number, input.next)).map_err(Fail::disk)?;
        input.next += 1;
        input.at += piece.seconds;
        if piece.group != input.group {
            input.group = piece.group;
            match &mut input.reader {
                Some(Reader::Transport(r)) => r.restart(),
                Some(Reader::Plain(r)) => r.restart(),
                _ => {}
            }
        }
        for batch in read_piece(&mut input.reader, &data)? {
            let Batch { format, mut frames } = batch;
            let Some(first) = frames.first() else { continue };
            let scale = f64::from(format.scale);
            let start = *starts.entry(piece.group).or_insert((first.dts + i64::from(first.shift)) as f64 / scale);
            let offset = ((input.pieces.groups[piece.group] - start) * scale).round() as i64;
            frames.iter_mut().for_each(|f| f.dts += offset);
            if !format.video {
                // Sound from before the first picture.
                frames.retain(|f| f.dts >= 0);
            }
            picture |= format.video;
            let slot = &mut input.out[usize::from(format.video)];
            let entry = format.entry.clone();
            let track = *slot.get_or_insert_with(|| writer.add_track(format));
            for chunk in chunks(&frames, scale) {
                writer.add(track, &entry, chunk).map_err(Fail::disk)?;
            }
        }
    }
    if writer.is_empty() {
        return Err(Fail::new("unsupported", "nothing to join"));
    }
    writer.finish().and_then(|w| w.into_inner().map_err(|e| e.into_error())).and_then(|f| f.sync_all()).map_err(Fail::disk)?;
    Ok(if picture { "mp4" } else { "m4a" })
}

/// Short runs of frames. Players jump by these.
fn chunks(frames: &[Frame], scale: f64) -> impl Iterator<Item = &[Frame]> {
    let long = scale as i64;
    let mut rest = frames;
    std::iter::from_fn(move || {
        let first = rest.first()?.dts;
        let end = rest.iter().position(|f| f.dts - first >= long).unwrap_or(rest.len()).max(1);
        let (now, later) = rest.split_at(end);
        rest = later;
        Some(now)
    })
}

fn read_piece(reader: &mut Option<Reader>, data: &[u8]) -> Result<Vec<Batch>> {
    if reader.is_none() {
        let fragment = data.get(4..8).is_some_and(|k| matches!(k, b"ftyp" | b"styp" | b"moov" | b"moof" | b"sidx" | b"free"));
        *reader = Some(if fragment {
            Reader::Fragments(Fragments::default())
        } else if let Some(plain) = Plain::new(data) {
            Reader::Plain(plain)
        } else {
            Reader::Transport(Demuxer::default())
        });
    }
    match reader {
        Some(Reader::Fragments(r)) => r.feed(data),
        Some(Reader::Transport(r)) => r.read(data),
        Some(Reader::Plain(r)) => r.read(data),
        None => Ok(vec![]),
    }
}

