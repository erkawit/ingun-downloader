//! Takes picture and sound out of an MPEG transport stream, or out of plain AAC and MP3 as audio playlists have it.

use crate::{
    fail::{Fail, Result},
    mp4::{Batch, Format, Frame, boxed},
};

fn unknown(what: impl std::fmt::Display) -> Fail {
    Fail::new("unsupported", format!("a format that cannot be joined: {what}"))
}

const PACKET: usize = 188;
const CLOCK: u32 = 90_000;

#[derive(Clone, Copy, PartialEq)]
enum Codec {
    H264,
    H265,
    Aac,
    Mp3,
}

struct Stream {
    pid: u16,
    codec: Codec,
    /// The packet that is being put together.
    packet: Vec<u8>,
    format: Option<Format>,
    /// Sound that continues in the next packet.
    rest: Vec<u8>,
    frames: Vec<Frame>,
    /// Parameters of the picture that came last.
    sets: [Vec<u8>; 3],
    /// Where the sound is, in its own units.
    next: Option<i64>,
    clock: Clock,
}

/// Times have 33 bits and start again after a day.
#[derive(Default)]
struct Clock {
    last: Option<i64>,
}

impl Clock {
    fn whole(&mut self, time: i64) -> i64 {
        const ROUND: i64 = 1 << 33;
        let time = self.last.map_or(time, |last| time + (last - time + ROUND / 2).div_euclid(ROUND) * ROUND);
        self.last = Some(time);
        time
    }
}

#[derive(Default)]
pub struct Demuxer {
    pmt: Option<u16>,
    streams: Vec<Stream>,
    known: bool,
}

impl Demuxer {
    /// Reads one piece of a playlist. Frames do not go on in the next one.
    pub fn read(&mut self, data: &[u8]) -> Result<Vec<Batch>> {
        // Some servers hide the pieces behind the first bytes of a picture.
        let start = (0..data.len().min(4096)).find(|i| data[*i] == 0x47 && data.get(i + PACKET).is_none_or(|b| *b == 0x47) && data.get(i + 2 * PACKET).is_none_or(|b| *b == 0x47)).ok_or_else(|| unknown("no transport stream"))?;
        for packet in data[start..].chunks_exact(PACKET) {
            if packet[0] == 0x47 {
                self.packet(packet)?;
            }
        }
        let mut found = Vec::new();
        for stream in &mut self.streams {
            stream.flush()?;
            if let (Some(format), false) = (&stream.format, stream.frames.is_empty()) {
                found.push(Batch { format: format.clone(), frames: std::mem::take(&mut stream.frames) });
            }
        }
        if !self.known { Err(unknown("no list of contents")) } else { Ok(found) }
    }

    /// The times start anew.
    pub fn restart(&mut self) {
        for stream in &mut self.streams {
            stream.next = None;
            stream.clock = Clock::default();
            stream.rest.clear();
        }
    }

    fn packet(&mut self, packet: &[u8]) -> Result<()> {
        let starts = packet[1] & 0x40 != 0;
        let pid = u16::from(packet[1] & 0x1f) << 8 | u16::from(packet[2]);
        if packet[3] & 0xc0 != 0 {
            return Err(Fail::new("drm", "the video is protected"));
        }
        let mut at = 4;
        if packet[3] & 0x20 != 0 {
            at += 1 + usize::from(packet[4]);
        }
        if packet[3] & 0x10 == 0 || at >= PACKET {
            return Ok(());
        }
        let payload = &packet[at..];
        // Tables are short, so they fit in one packet.
        let table = || payload.get(1 + usize::from(payload[0])..).filter(|_| starts);
        if pid == 0 {
            if let Some(t) = table().filter(|t| t.len() >= 12) {
                let end = (3 + (usize::from(t[1] & 0x0f) << 8 | usize::from(t[2]))).saturating_sub(4).min(t.len());
                self.pmt = t[8..end.max(8)].chunks_exact(4).find(|p| p[0] != 0 || p[1] != 0).map(|p| u16::from(p[2] & 0x1f) << 8 | u16::from(p[3]));
            }
        } else if Some(pid) == self.pmt {
            if let Some(t) = table().filter(|t| t.len() >= 12) {
                self.contents(t)?;
            }
        } else if let Some(stream) = self.streams.iter_mut().find(|s| s.pid == pid) {
            if starts {
                stream.flush()?;
            }
            if starts || !stream.packet.is_empty() {
                stream.packet.extend(payload);
            }
        }
        Ok(())
    }

    fn contents(&mut self, t: &[u8]) -> Result<()> {
        let end = (3 + (usize::from(t[1] & 0x0f) << 8 | usize::from(t[2]))).saturating_sub(4).min(t.len());
        let mut at = 12 + (usize::from(t[10] & 0x0f) << 8 | usize::from(t[11]));
        let (mut picture, mut sound) = (false, false);
        while at + 5 <= end {
            let pid = u16::from(t[at + 1] & 0x1f) << 8 | u16::from(t[at + 2]);
            let codec = match t[at] {
                0x1b => Codec::H264,
                0x24 => Codec::H265,
                0x0f => Codec::Aac,
                0x03 | 0x04 => Codec::Mp3,
                // Protected with SAMPLE-AES.
                0xdb | 0xcf | 0xc1 | 0xc2 => return Err(Fail::new("drm", "the video is protected")),
                0x01 | 0x02 | 0x10 | 0x11 | 0x80 | 0x81 | 0x82 | 0x87 | 0xea => return Err(unknown(format!("type {:#x}", t[at]))),
                // Subtitles and marks for advertisements.
                _ => {
                    at += 5 + (usize::from(t[at + 3] & 0x0f) << 8 | usize::from(t[at + 4]));
                    continue;
                }
            };
            at += 5 + (usize::from(t[at + 3] & 0x0f) << 8 | usize::from(t[at + 4]));
            // Only the first of each kind, as a player does.
            let taken = if matches!(codec, Codec::H264 | Codec::H265) { &mut picture } else { &mut sound };
            if std::mem::replace(taken, true) || self.streams.iter().any(|s| s.pid == pid && s.codec == codec) {
                continue;
            }
            let same = |s: &Stream| matches!(s.codec, Codec::H264 | Codec::H265) == matches!(codec, Codec::H264 | Codec::H265);
            self.streams.retain(|s| !same(s));
            self.streams.push(Stream { pid, codec, packet: vec![], format: None, rest: vec![], frames: vec![], sets: Default::default(), next: None, clock: Clock::default() });
        }
        self.known = true;
        Ok(())
    }
}

fn time(b: &[u8]) -> i64 {
    i64::from(b[0] >> 1 & 7) << 30 | i64::from(b[1]) << 22 | i64::from(b[2] >> 1) << 15 | i64::from(b[3]) << 7 | i64::from(b[4] >> 1)
}

impl Stream {
    fn flush(&mut self) -> Result<()> {
        let packet = std::mem::take(&mut self.packet);
        if packet.len() < 9 || packet[..3] != [0, 0, 1] {
            return Ok(());
        }
        let data = packet.get(9 + usize::from(packet[8])..).unwrap_or_default();
        let has = |bit: u8, at: usize| (packet[7] & bit != 0 && packet.len() >= at + 5).then(|| time(&packet[at..]));
        let pts = has(0x80, 9);
        let dts = has(0x40, 14).or(pts);
        let times = pts.zip(dts).map(|(pts, dts)| {
            let whole = self.clock.whole(dts);
            (whole, ((pts - dts + (1 << 32)).rem_euclid(1 << 33) - (1 << 32)) as i32)
        });
        match self.codec {
            Codec::H264 | Codec::H265 => self.picture(data, times),
            Codec::Aac | Codec::Mp3 => self.sound(data, times.map(|(dts, shift)| dts + i64::from(shift))),
        }
    }

    fn picture(&mut self, data: &[u8], times: Option<(i64, i32)>) -> Result<()> {
        let h264 = self.codec == Codec::H264;
        let mut frame = Vec::with_capacity(data.len() + 16);
        let (mut key, mut seen, mut news) = (false, false, false);
        for unit in units(data) {
            let kind = if h264 { unit[0] & 0x1f } else { unit[0] >> 1 & 0x3f };
            let set = match (h264, kind) {
                (true, 7) | (false, 33) => Some(1),
                (true, 8) | (false, 34) => Some(2),
                (false, 32) => Some(0),
                _ => None,
            };
            if let Some(set) = set {
                if self.sets[set] != unit {
                    self.sets[set] = unit.to_vec();
                    news = true;
                }
                continue;
            }
            // Marks between the frames have no meaning in an MP4.
            if h264 && matches!(kind, 9 | 10 | 11 | 12) || !h264 && matches!(kind, 35..=38) {
                continue;
            }
            key |= if h264 { kind == 5 } else { (16..=21).contains(&kind) };
            seen |= if h264 { (1..=5).contains(&kind) } else { kind < 32 };
            frame.extend((unit.len() as u32).to_be_bytes());
            frame.extend(unit);
        }
        if (news || self.format.is_none()) && !self.sets[1].is_empty() && !self.sets[2].is_empty() {
            let format = if h264 { avc(&self.sets) } else { hevc(&self.sets) }?;
            // Parameters that change in the middle of a piece would need a new entry there. That is not done in practice.
            self.format = Some(format);
        }
        if !seen || self.format.is_none() {
            // Nothing can be shown before the first parameters.
            return Ok(());
        }
        match times {
            Some((dts, shift)) => self.frames.push(Frame { dts, shift, key, data: frame }),
            // A packet without a time belongs to the frame before it.
            None => {
                if let Some(last) = self.frames.last_mut() {
                    last.data.extend(frame);
                }
            }
        }
        Ok(())
    }

    fn sound(&mut self, data: &[u8], at: Option<i64>) -> Result<()> {
        let pending = self.rest.len();
        let mut all = std::mem::take(&mut self.rest);
        all.extend(data);
        let mut place = 0;
        let mut time = at;
        while place < all.len() {
            let Some(head) = (if self.codec == Codec::Aac { adts(&all[place..]) } else { mp3(&all[place..]) }) else {
                if all.len() - place < 9 {
                    break;
                }
                place += 1;
                continue;
            };
            if place + head.size > all.len() {
                break;
            }
            // The time of a packet is that of the first frame that begins in it.
            if place >= pending && let Some(time) = time.take() {
                let time = (time as i128 * i128::from(head.rate) / i128::from(CLOCK)) as i64;
                let near = |next: i64| (next - time).abs() <= i64::from(head.rate) / 20;
                if !self.next.is_some_and(near) {
                    self.next = Some(time);
                }
            }
            if self.format.as_ref().is_none_or(|f| f.entry != head.entry) {
                self.format = Some(Format { video: false, scale: head.rate, width: 0, height: 0, entry: head.entry });
            }
            if let Some(next) = &mut self.next {
                self.frames.push(Frame { dts: *next, shift: 0, key: true, data: all[place + head.skip..place + head.size].to_vec() });
                *next += head.samples;
            }
            place += head.size;
        }
        self.rest = all[place..].to_vec();
        Ok(())
    }
}

/// Sound without a container, as in the pieces of an audio playlist.
pub struct Plain {
    stream: Stream,
    next: i64,
}

/// Whether a piece is plain sound, and what its first tag says about its time.
fn tag(data: &[u8]) -> (usize, Option<i64>) {
    let (mut at, mut time) = (0, None);
    while data.get(at..at + 3) == Some(b"ID3") && data.len() >= at + 10 {
        let size = data[at + 6..at + 10].iter().fold(0, |n, b| n << 7 | usize::from(b & 0x7f));
        let end = (at + 10 + size).min(data.len());
        let name = b"com.apple.streaming.transportStreamTimestamp\0";
        if let Some(place) = data[at..end].windows(name.len()).position(|w| w == name)
            && let Some(bytes) = data.get(at + place + name.len()..at + place + name.len() + 8)
        {
            time = Some(i64::from_be_bytes(bytes.try_into().unwrap_or_default()) & ((1 << 33) - 1));
        }
        at = end;
    }
    (at, time)
}

impl Plain {
    pub fn new(data: &[u8]) -> Option<Self> {
        let data = &data[tag(data).0..];
        let codec = if adts(data).is_some() { Codec::Aac } else if mp3(data).is_some() { Codec::Mp3 } else { return None };
        let stream = Stream { pid: 0, codec, packet: vec![], format: None, rest: vec![], frames: vec![], sets: Default::default(), next: None, clock: Clock::default() };
        Some(Self { stream, next: 0 })
    }

    pub fn read(&mut self, data: &[u8]) -> Result<Vec<Batch>> {
        let (at, time) = tag(data);
        let time = time.map_or(self.next, |t| self.stream.clock.whole(t));
        self.stream.sound(&data[at..], Some(time))?;
        let Some(format) = self.stream.format.clone() else { return Ok(vec![]) };
        if let Some(next) = self.stream.next {
            self.next = (i128::from(next) * i128::from(CLOCK) / i128::from(format.scale)) as i64;
        }
        Ok(vec![Batch { format, frames: std::mem::take(&mut self.stream.frames) }])
    }

    pub fn restart(&mut self) {
        self.stream.next = None;
        self.stream.clock = Clock::default();
        self.next = 0;
    }
}

struct Sound {
    /// The whole frame, and how much of it is its head.
    size: usize,
    skip: usize,
    rate: u32,
    samples: i64,
    entry: Vec<u8>,
}

/// The `mp4a` entry, with the description that the decoder needs.
fn mp4a(kind: u8, channels: u8, rate: u32, config: &[u8]) -> Vec<u8> {
    let part = |tag: u8, data: &[u8]| [&[tag, 0x80, 0x80, 0x80, data.len() as u8], data].concat();
    let config = if config.is_empty() { vec![] } else { part(5, config) };
    let decoder = part(4, &[&[kind, 0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &config[..]].concat());
    let esds = boxed(b"esds", &[&[0; 4], &part(3, &[&[0, 1, 0], &decoder[..], &part(6, &[2])].concat())]);
    let rate = (rate.min(0xffff)) << 16;
    boxed(b"mp4a", &[&[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, channels, 0, 16, 0, 0, 0, 0], &rate.to_be_bytes(), &esds])
}

fn adts(b: &[u8]) -> Option<Sound> {
    if b.len() < 7 || b[0] != 0xff || b[1] & 0xf6 != 0xf0 {
        return None;
    }
    const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let index = b[2] >> 2 & 15;
    let rate = *RATES.get(usize::from(index))?;
    let channels = (b[2] & 1) << 2 | b[3] >> 6;
    let size = usize::from(b[3] & 3) << 11 | usize::from(b[4]) << 3 | usize::from(b[5] >> 5);
    let skip = if b[1] & 1 == 1 { 7 } else { 9 };
    let object = (b[2] >> 6) + 1;
    let config = [object << 3 | index >> 1, index << 7 | channels << 3];
    (size > skip).then(|| Sound { size, skip, rate, samples: 1024 * i64::from((b[6] & 3) + 1), entry: mp4a(0x40, channels.max(1), rate, &config) })
}

fn mp3(b: &[u8]) -> Option<Sound> {
    if b.len() < 4 || b[0] != 0xff || b[1] & 0xe0 != 0xe0 {
        return None;
    }
    let (version, layer) = (b[1] >> 3 & 3, b[1] >> 1 & 3);
    let (rate, bits) = (usize::from(b[2] >> 2 & 3), usize::from(b[2] >> 4));
    if version == 1 || layer != 1 || rate == 3 || bits == 0 || bits == 15 {
        return None;
    }
    let first = version == 3;
    const FIRST: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const SECOND: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let rate = [44100, 48000, 32000][rate] >> match version { 3 => 0, 2 => 1, _ => 2 };
    let bits = if first { FIRST } else { SECOND }[bits] * 1000;
    let samples = if first { 1152 } else { 576 };
    let size = (samples / 8 * bits / rate + u32::from(b[2] >> 1 & 1)) as usize;
    let channels = if b[3] >> 6 == 3 { 1 } else { 2 };
    Some(Sound { size, skip: 0, rate, samples: samples.into(), entry: mp4a(if first { 0x6b } else { 0x69 }, channels, rate, &[]) })
}

/// The units between the start codes.
fn units(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i + 2] > 1 {
            i += 3;
        } else if data[i..i + 3] == [0, 0, 1] {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends = starts.iter().skip(1).map(|s| s - 3).chain([data.len()]);
    // Zeros at the end belong to the next start code, never to a unit.
    starts.iter().zip(ends).map(|(s, e)| &data[*s..e]).map(|u| &u[..u.iter().rposition(|b| *b != 0).map_or(0, |p| p + 1)]).filter(|u| u.len() > 1).collect()
}

/// Reads single bits, without the bytes that only keep start codes out of the data.
struct Bits {
    data: Vec<u8>,
    at: usize,
}

impl Bits {
    fn new(unit: &[u8]) -> Self {
        let mut data = Vec::with_capacity(unit.len());
        let mut zeros = 0;
        for b in unit {
            if zeros >= 2 && *b == 3 {
                zeros = 0;
                continue;
            }
            zeros = if *b == 0 { zeros + 1 } else { 0 };
            data.push(*b);
        }
        Self { data, at: 0 }
    }

    fn bits(&mut self, count: usize) -> u32 {
        (0..count).fold(0, |n, _| {
            let bit = self.data.get(self.at / 8).map_or(0, |b| b >> (7 - self.at % 8) & 1);
            self.at += 1;
            n << 1 | u32::from(bit)
        })
    }

    fn number(&mut self) -> u32 {
        let mut zeros = 0;
        while zeros < 31 && self.bits(1) == 0 {
            zeros += 1;
        }
        (1 << zeros) - 1 + self.bits(zeros)
    }
}

fn picture_entry(kind: &[u8; 4], width: u16, height: u16, config: &[u8]) -> Vec<u8> {
    let mut head = vec![0; 78];
    head[7] = 1;
    head[24..26].copy_from_slice(&width.to_be_bytes());
    head[26..28].copy_from_slice(&height.to_be_bytes());
    head[29] = 0x48;
    head[33] = 0x48;
    head[41] = 1;
    head[75] = 0x18;
    head[76] = 0xff;
    head[77] = 0xff;
    boxed(kind, &[&head, config])
}

fn size(width: u32, height: u32) -> (u16, u16) {
    (width.min(0xffff) as u16, height.min(0xffff) as u16)
}

fn avc(sets: &[Vec<u8>; 3]) -> Result<Format> {
    let (sps, pps) = (&sets[1], &sets[2]);
    if sps.len() < 4 {
        return Err(unknown("wrong parameters"));
    }
    let mut b = Bits::new(&sps[1..]);
    let profile = b.bits(8);
    b.bits(16);
    b.number();
    let mut chroma = 1;
    let mut depths = [0, 0];
    let high = matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135);
    if high {
        chroma = b.number();
        if chroma == 3 {
            b.bits(1);
        }
        depths = [b.number(), b.number()];
        b.bits(1);
        if b.bits(1) == 1 {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if b.bits(1) == 0 {
                    continue;
                }
                let (mut last, mut next) = (8i32, 8i32);
                for _ in 0..if i < 6 { 16 } else { 64 } {
                    if next != 0 {
                        let n = b.number();
                        let step = if n % 2 == 1 { (n / 2) as i32 + 1 } else { -((n / 2) as i32) };
                        next = (last + step).rem_euclid(256);
                    }
                    last = if next == 0 { last } else { next };
                }
            }
        }
    }
    b.number();
    match b.number() {
        0 => drop(b.number()),
        1 => {
            b.bits(1);
            b.number();
            b.number();
            for _ in 0..b.number().min(255) {
                b.number();
            }
        }
        _ => {}
    }
    b.number();
    b.bits(1);
    let width = (b.number() + 1).saturating_mul(16);
    let rows = b.number() + 1;
    let frames = b.bits(1);
    let height = rows.saturating_mul(16).saturating_mul(2 - frames);
    if frames == 0 {
        b.bits(1);
    }
    b.bits(1);
    let mut cut = [0; 4];
    if b.bits(1) == 1 {
        cut = std::array::from_fn(|_| b.number());
    }
    let (x, y) = (if matches!(chroma, 1 | 2) { 2 } else { 1 }, if chroma == 1 { 2 } else { 1 } * (2 - frames));
    let (width, height) = size(width.saturating_sub(cut[0].saturating_add(cut[1]).saturating_mul(x)), height.saturating_sub(cut[2].saturating_add(cut[3]).saturating_mul(y)));
    let mut config = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    config.extend((sps.len() as u16).to_be_bytes());
    config.extend(sps);
    config.push(1);
    config.extend((pps.len() as u16).to_be_bytes());
    config.extend(pps);
    if high && !matches!(profile, 44) {
        config.extend([0xfc | chroma as u8, 0xf8 | depths[0] as u8, 0xf8 | depths[1] as u8, 0]);
    }
    Ok(Format { video: true, scale: CLOCK, width, height, entry: picture_entry(b"avc1", width, height, &boxed(b"avcC", &[&config])) })
}

fn hevc(sets: &[Vec<u8>; 3]) -> Result<Format> {
    let sps = &sets[1];
    let mut b = Bits::new(sps);
    if b.data.len() < 16 || sets[0].is_empty() {
        return Err(unknown("wrong parameters"));
    }
    let general: Vec<u8> = b.data[3..15].to_vec();
    b.bits(16 + 4);
    let layers = b.bits(3);
    let nested = b.bits(1);
    b.bits(96);
    let present: Vec<(u32, u32)> = (0..layers).map(|_| (b.bits(1), b.bits(1))).collect();
    if layers > 0 {
        b.bits(2 * (8 - layers as usize));
    }
    for (profile, level) in present {
        b.at += 88 * profile as usize + 8 * level as usize;
    }
    b.number();
    let chroma = b.number();
    if chroma == 3 {
        b.bits(1);
    }
    let (mut width, mut height) = (b.number(), b.number());
    if b.bits(1) == 1 {
        let cut: [u32; 4] = std::array::from_fn(|_| b.number());
        let (x, y) = (if matches!(chroma, 1 | 2) { 2 } else { 1 }, if chroma == 1 { 2 } else { 1 });
        width = width.saturating_sub(cut[0].saturating_add(cut[1]).saturating_mul(x));
        height = height.saturating_sub(cut[2].saturating_add(cut[3]).saturating_mul(y));
    }
    let depths = [b.number(), b.number()];
    let (width, height) = size(width, height);
    let mut config = vec![1];
    config.extend(general);
    config.extend([0xf0, 0, 0xfc, 0xfc | chroma as u8, 0xf8 | depths[0] as u8, 0xf8 | depths[1] as u8, 0, 0, (layers as u8 + 1) << 3 | (nested as u8) << 2 | 3, 3]);
    for (kind, set) in [32u8, 33, 34].into_iter().zip(sets) {
        config.extend([0x80 | kind, 0, 1]);
        config.extend((set.len() as u16).to_be_bytes());
        config.extend(set);
    }
    Ok(Format { video: true, scale: CLOCK, width, height, entry: picture_entry(b"hvc1", width, height, &boxed(b"hvcC", &[&config])) })
}
