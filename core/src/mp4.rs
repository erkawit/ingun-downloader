//! Writes picture and sound into one plain MP4, and reads the fragments that streaming servers send.

use crate::fail::{Fail, Result};
use std::io::{self, Seek, SeekFrom, Write};

fn broken(what: &str) -> Fail {
    Fail::new("unsupported", format!("the video could not be read: {what}"))
}

/// One picture or a short piece of sound, with times in the units of its track.
pub struct Frame {
    pub dts: i64,
    /// How much later than its decoding time it is shown.
    pub shift: i32,
    pub key: bool,
    pub data: Vec<u8>,
}

/// What a player needs to know about a track.
#[derive(Clone, Debug, PartialEq)]
pub struct Format {
    pub video: bool,
    pub scale: u32,
    pub width: u16,
    pub height: u16,
    /// A complete entry for the `stsd` box.
    pub entry: Vec<u8>,
}

pub fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let size = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend((size as u32).to_be_bytes());
    out.extend(kind);
    parts.iter().for_each(|p| out.extend(*p));
    out
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

struct Track {
    format: Format,
    entries: Vec<Vec<u8>>,
    /// Start of the first frame as shown, in seconds from the start of the video.
    from: f64,
    first_shift: i32,
    last: i64,
    sizes: Vec<u32>,
    times: Vec<i64>,
    shifts: Vec<i32>,
    keys: Vec<u32>,
    /// Place, number of frames and entry of each chunk.
    chunks: Vec<(u64, u32, u32)>,
}

pub struct Writer<W> {
    out: W,
    at: u64,
    tracks: Vec<Track>,
}

/// Where the box with the data begins.
const HEAD: u64 = 28;

impl<W: Write + Seek> Writer<W> {
    pub fn new(mut out: W) -> io::Result<Self> {
        out.write_all(&boxed(b"ftyp", &[b"isom", &[0, 0, 2, 0], b"isomiso2mp41"]))?;
        // The size of the data follows at the end. The long form has room for any.
        out.write_all(&[0, 0, 0, 1])?;
        out.write_all(b"mdat")?;
        out.write_all(&[0; 8])?;
        let at = out.stream_position()?;
        Ok(Self { out, at, tracks: Vec::new() })
    }

    pub fn add_track(&mut self, format: Format) -> usize {
        let entries = vec![format.entry.clone()];
        self.tracks.push(Track { format, entries, from: 0.0, first_shift: 0, last: 0, sizes: vec![], times: vec![], shifts: vec![], keys: vec![], chunks: vec![] });
        self.tracks.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.iter().all(|t| t.sizes.is_empty())
    }

    /// Adds frames that follow each other. Their times count from the start of the video, so the first may be below zero.
    pub fn add(&mut self, track: usize, entry: &[u8], frames: &[Frame]) -> io::Result<()> {
        let Some(first) = frames.first() else { return Ok(()) };
        let track = &mut self.tracks[track];
        let entry = track.entries.iter().position(|e| e == entry).unwrap_or_else(|| {
            track.entries.push(entry.into());
            track.entries.len() - 1
        });
        if track.sizes.is_empty() {
            track.from = ((first.dts + i64::from(first.shift)) as f64 / f64::from(track.format.scale)).max(0.0);
            track.first_shift = first.shift;
            track.last = first.dts - 1;
        }
        track.chunks.push((self.at, frames.len() as u32, entry as u32 + 1));
        for frame in frames {
            // Times that go back would make the whole table wrong.
            track.last = frame.dts.max(track.last + 1);
            track.times.push(track.last);
            track.shifts.push(frame.shift);
            track.sizes.push(frame.data.len() as u32);
            if frame.key {
                track.keys.push(track.sizes.len() as u32);
            }
            self.out.write_all(&frame.data)?;
            self.at += frame.data.len() as u64;
        }
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.tracks.retain(|t| !t.sizes.is_empty());
        let traks: Vec<(Vec<u8>, u32)> = self.tracks.iter().enumerate().map(|(i, t)| t.describe(i as u32 + 1)).collect();
        let length = traks.iter().map(|t| t.1).max().unwrap_or(0);
        let mut head = words(&[0, 0, 0, 1000, length, 0x0001_0000, 0x0100_0000, 0, 0]);
        head.extend(MATRIX());
        head.extend([0; 24]);
        head.extend((self.tracks.len() as u32 + 1).to_be_bytes());
        let mut parts = vec![boxed(b"mvhd", &[&head])];
        parts.extend(traks.into_iter().map(|t| t.0));
        let parts: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
        self.out.write_all(&boxed(b"moov", &parts))?;
        self.out.seek(SeekFrom::Start(HEAD + 8))?;
        self.out.write_all(&(self.at - HEAD).to_be_bytes())?;
        self.out.flush()?;
        Ok(self.out)
    }
}

#[allow(non_snake_case)]
fn MATRIX() -> Vec<u8> {
    words(&[0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000])
}

/// Counts equal neighbours, as the tables of an MP4 do.
fn runs<T: PartialEq + Copy>(values: impl Iterator<Item = T>) -> Vec<(u32, T)> {
    let mut found: Vec<(u32, T)> = Vec::new();
    for value in values {
        match found.last_mut() {
            Some((count, last)) if *last == value => *count += 1,
            _ => found.push((1, value)),
        }
    }
    found
}

impl Track {
    /// The `trak` box, and the length in thousandths of a second.
    fn describe(&self, id: u32) -> (Vec<u8>, u32) {
        let (scale, first) = (f64::from(self.format.scale), self.times[0]);
        let mut steps: Vec<u32> = self.times.windows(2).map(|w| (w[1] - w[0]).min(u32::MAX.into()) as u32).collect();
        steps.push(steps.last().copied().unwrap_or(1));
        let media = (self.times.last().unwrap_or(&first) - first) as u64 + u64::from(steps[steps.len() - 1]);
        // The last frame that is shown is often not the last one in the file.
        let end = self.times.iter().zip(&self.shifts).zip(&steps).map(|((t, s), l)| t + i64::from(*s) + i64::from(*l)).max().unwrap_or(first);
        let ms = |seconds: f64| (seconds * 1000.0).round() as u32;
        let (wait, shown) = (ms(self.from), ms((end - first - i64::from(self.first_shift)).max(0) as f64 / scale));
        let length = wait + shown;
        let (width, height) = (u32::from(self.format.width) << 16, u32::from(self.format.height) << 16);
        let video = self.format.video;

        let mut tkhd = words(&[3, 0, 0, id, 0, length, 0, 0, 0, if video { 0 } else { 0x0100_0000 }]);
        tkhd.extend(MATRIX());
        tkhd.extend(words(&[width, height]));
        let mut edits = Vec::new();
        if wait > 0 {
            edits.extend(words(&[wait, u32::MAX, 0x0001_0000]));
        }
        edits.extend(words(&[shown, self.first_shift.max(0) as u32, 0x0001_0000]));
        let elst = boxed(b"elst", &[&words(&[0, edits.len() as u32 / 12]), &edits]);

        let mut mdhd = vec![1, 0, 0, 0];
        mdhd.extend([0; 16]);
        mdhd.extend(self.format.scale.to_be_bytes());
        mdhd.extend(media.to_be_bytes());
        mdhd.extend([0x55, 0xc4, 0, 0]);
        let mut hdlr = words(&[0, 0]);
        hdlr.extend(if video { b"vide" } else { b"soun" });
        hdlr.extend([0; 12]);
        hdlr.extend(if video { &b"Video\0"[..] } else { &b"Sound\0"[..] });
        let head = if video { boxed(b"vmhd", &[&words(&[1, 0, 0])]) } else { boxed(b"smhd", &[&words(&[0, 0])]) };
        let dinf = boxed(b"dinf", &[&boxed(b"dref", &[&words(&[0, 1]), &boxed(b"url ", &[&words(&[1])])])]);

        let table = |kind, flags: u32, count: usize, data: &[u8]| boxed(kind, &[&words(&[flags, count as u32]), data]);
        let stsd = table(b"stsd", 0, self.entries.len(), &self.entries.concat());
        let list = runs(steps.iter().copied());
        let stts = table(b"stts", 0, list.len(), &list.iter().flat_map(|(n, v)| words(&[*n, *v])).collect::<Vec<_>>());
        let list = runs(self.shifts.iter().copied());
        // Version 1 allows frames that are shown before their decoding time.
        let ctts = if list.iter().all(|l| l.1 == 0) { vec![] } else { table(b"ctts", 0x0100_0000, list.len(), &list.iter().flat_map(|(n, v)| words(&[*n, *v as u32])).collect::<Vec<_>>()) };
        let stss = if self.keys.len() == self.sizes.len() || !video { vec![] } else { table(b"stss", 0, self.keys.len(), &words(&self.keys)) };
        let mut stsc = Vec::new();
        let mut last = (0, 0);
        for (i, (_, count, entry)) in self.chunks.iter().enumerate() {
            if (*count, *entry) != last {
                stsc.extend(words(&[i as u32 + 1, *count, *entry]));
                last = (*count, *entry);
            }
        }
        let stsc = table(b"stsc", 0, stsc.len() / 12, &stsc);
        let stsz = boxed(b"stsz", &[&words(&[0, 0, self.sizes.len() as u32]), &words(&self.sizes)]);
        let co64 = table(b"co64", 0, self.chunks.len(), &self.chunks.iter().flat_map(|c| c.0.to_be_bytes()).collect::<Vec<_>>());
        let stbl = boxed(b"stbl", &[&stsd, &stts, &ctts, &stss, &stsc, &stsz, &co64]);
        let minf = boxed(b"minf", &[&head, &dinf, &stbl]);
        let mdia = boxed(b"mdia", &[&boxed(b"mdhd", &[&mdhd]), &boxed(b"hdlr", &[&hdlr]), &minf]);
        (boxed(b"trak", &[&boxed(b"tkhd", &[&tkhd]), &boxed(b"edts", &[&elst]), &mdia]), length)
    }
}

fn word(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at + 4).ok_or_else(|| broken("a short box"))?;
    Ok(u32::from_be_bytes(bytes.try_into().unwrap_or_default()))
}

fn long(data: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from(word(data, at)?) << 32 | u64::from(word(data, at + 4)?))
}

/// The boxes in some data: their type, their place and their contents.
fn boxes(data: &[u8]) -> impl Iterator<Item = ([u8; 4], usize, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let (kind, head, size) = header(&data[at..])?;
        let contents = data.get(at + head..at + usize::try_from(size).ok()?)?;
        let place = at;
        at += size as usize;
        Some((kind, place, contents))
    })
}

/// Type, length of the header and length of the whole box.
fn header(data: &[u8]) -> Option<([u8; 4], usize, u64)> {
    let size = word(data, 0).ok()?;
    let kind = data.get(4..8)?.try_into().ok()?;
    let (head, size) = match size {
        0 => (8, data.len() as u64),
        1 => (16, long(data, 8).ok()?),
        _ => (8, size.into()),
    };
    (size >= head as u64).then_some((kind, head, size))
}

fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    let (first, rest) = path.split_first()?;
    let found = boxes(data).find(|b| b.0 == **first)?.2;
    if rest.is_empty() { Some(found) } else { find(found, rest) }
}

struct Known {
    id: u32,
    format: Format,
    entries: Vec<Vec<u8>>,
    /// What a frame has when nothing else is said: entry, length, size and flags.
    usual: [u32; 4],
    next: i64,
}

/// Reads a stream of `moov`, `moof` and `mdat` boxes as it arrives.
#[derive(Default)]
pub struct Fragments {
    waiting: Vec<u8>,
    /// Bytes of a box that nobody needs.
    skip: u64,
    tracks: Vec<Known>,
    moof: Vec<u8>,
}

/// Frames of one track, with the times of the stream.
pub struct Batch {
    pub format: Format,
    pub frames: Vec<Frame>,
}

/// No fragment is larger than this.
const LARGEST: u64 = 1 << 30;

impl Fragments {
    pub fn feed(&mut self, data: &[u8]) -> Result<Vec<Batch>> {
        let skipped: u64 = self.skip.min(data.len() as u64);
        self.skip -= skipped;
        self.waiting.extend(&data[skipped as usize..]);
        let mut found = Vec::new();
        let waiting = std::mem::take(&mut self.waiting);
        let mut at = 0;
        while let Some((kind, head, size)) = header(&waiting[at..]) {
            let useful = matches!(&kind, b"moov" | b"moof" | b"mdat");
            let left = (waiting.len() - at) as u64;
            if size > left && useful {
                if size > LARGEST {
                    return Err(broken("a very large fragment"));
                }
                break;
            }
            if size > left {
                self.skip = size - left;
                at = waiting.len();
                break;
            }
            let whole = &waiting[at..at + size as usize];
            match &kind {
                b"moov" => self.learn(&whole[head..])?,
                b"moof" => self.moof = whole.to_vec(),
                b"mdat" if !self.moof.is_empty() => {
                    let moof = std::mem::take(&mut self.moof);
                    self.read(&moof, whole, &mut found)?;
                }
                b"mdat" => return Err(broken("no fragments")),
                _ => {}
            }
            at += size as usize;
        }
        self.waiting = waiting[at..].to_vec();
        Ok(found)
    }

    fn learn(&mut self, moov: &[u8]) -> Result<()> {
        self.tracks.clear();
        for (_, _, trak) in boxes(moov).filter(|b| &b.0 == b"trak") {
            let part = |path: &[&[u8; 4]]| find(trak, path).ok_or_else(|| broken("a track without its parts"));
            let tkhd = part(&[b"tkhd"])?;
            let id = word(tkhd, if tkhd.first() == Some(&1) { 20 } else { 12 })?;
            let mdhd = part(&[b"mdia", b"mdhd"])?;
            let scale = word(mdhd, if mdhd.first() == Some(&1) { 20 } else { 12 })?.max(1);
            let hdlr = part(&[b"mdia", b"hdlr"])?;
            let video = match hdlr.get(8..12) {
                Some(b"vide") => true,
                Some(b"soun") => false,
                _ => continue,
            };
            let stsd = part(&[b"mdia", b"minf", b"stbl", b"stsd"])?;
            let list = stsd.get(8..).ok_or_else(|| broken("no formats"))?;
            let mut entries = Vec::new();
            for (kind, at, contents) in boxes(list) {
                if matches!(&kind, b"encv" | b"enca") {
                    return Err(Fail::new("drm", "the video is protected"));
                }
                entries.push(list[at..at + 8 + contents.len()].to_vec());
            }
            let entry = entries.first().ok_or_else(|| broken("no formats"))?.clone();
            let side = |at: usize| tkhd.get(tkhd.len().wrapping_sub(at)..).and_then(|t| Some(u16::from_be_bytes(t.get(..2)?.try_into().ok()?))).unwrap_or(0);
            let usual = find(moov, &[b"mvex"])
                .and_then(|m| boxes(m).filter(|b| &b.0 == b"trex").map(|b| b.2).find(|t| word(t, 4).ok() == Some(id)))
                .map_or(Ok([1, 0, 0, 0]), |t| -> Result<[u32; 4]> { Ok([word(t, 8)?, word(t, 12)?, word(t, 16)?, word(t, 20)?]) })?;
            self.tracks.push(Known { id, format: Format { video, scale, width: side(8), height: side(4), entry }, entries, usual, next: 0 });
        }
        if self.tracks.is_empty() { Err(broken("no tracks")) } else { Ok(()) }
    }

    fn read(&mut self, moof: &[u8], mdat: &[u8], found: &mut Vec<Batch>) -> Result<()> {
        // Places count from the start of the moof box, and the data follows it.
        let get = |at: i64, size: usize| -> Result<Vec<u8>> {
            let at = usize::try_from(at - moof.len() as i64).map_err(|_| broken("data in a wrong place"))?;
            Ok(mdat.get(at..at.saturating_add(size)).ok_or_else(|| broken("data in a wrong place"))?.to_vec())
        };
        let contents = moof.get(8..).unwrap_or_default();
        let mut end = moof.len() as i64 + 8;
        for (_, _, traf) in boxes(contents).filter(|b| &b.0 == b"traf") {
            if find(traf, &[b"senc"]).is_some() {
                return Err(Fail::new("drm", "the video is protected"));
            }
            let tfhd = find(traf, &[b"tfhd"]).ok_or_else(|| broken("a fragment without a head"))?;
            let (flags, id) = (word(tfhd, 0)?, word(tfhd, 4)?);
            let Some(track) = self.tracks.iter_mut().find(|t| t.id == id) else { continue };
            let mut at = if flags & 1 != 0 { 16 } else { 8 };
            let mut usual = track.usual;
            for (i, bit) in [2, 8, 0x10, 0x20].into_iter().enumerate() {
                if flags & bit != 0 {
                    usual[i] = word(tfhd, at)?;
                    at += 4;
                }
            }
            let mut time = match find(traf, &[b"tfdt"]) {
                Some(t) if t.first() == Some(&1) => long(t, 4)? as i64,
                Some(t) => word(t, 4)?.into(),
                None => track.next,
            };
            let mut frames = Vec::new();
            for (_, _, trun) in boxes(traf).filter(|b| &b.0 == b"trun") {
                let flags = word(trun, 0)?;
                let count = word(trun, 4)?;
                let mut at = 8;
                let mut next = |wanted: bool| -> Result<Option<u32>> {
                    if !wanted {
                        return Ok(None);
                    }
                    at += 4;
                    word(trun, at - 4).map(Some)
                };
                let mut place = next(flags & 1 != 0)?.map_or(end, |o| i64::from(o as i32));
                let first = next(flags & 4 != 0)?;
                for i in 0..count {
                    let length = next(flags & 0x100 != 0)?.unwrap_or(usual[1]);
                    let size = next(flags & 0x200 != 0)?.unwrap_or(usual[2]);
                    let marks = next(flags & 0x400 != 0)?.or(first.filter(|_| i == 0)).unwrap_or(usual[3]);
                    let shift = next(flags & 0x800 != 0)?.unwrap_or(0) as i32;
                    if length == 0 && size == 0 {
                        return Err(broken("empty frames"));
                    }
                    // The mark says that a frame needs others.
                    frames.push(Frame { dts: time, shift, key: marks & 0x0001_0000 == 0, data: get(place, size as usize)? });
                    time += i64::from(length);
                    place += i64::from(size);
                }
                end = place;
            }
            track.next = time;
            let mut format = track.format.clone();
            if let Some(entry) = track.entries.get((usual[0] as usize).wrapping_sub(1)) {
                format.entry.clone_from(entry);
            }
            found.push(Batch { format, frames });
        }
        Ok(())
    }
}
