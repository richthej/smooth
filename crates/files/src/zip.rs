//! Zip files: made with all processors at once, and taken apart without trusting what is in them.
use crate::disk::{self, long};
use smooth_core::{deflate, files};
use smooth_platform::util::{now, to_local};
use std::fs::File;
use std::io::{BufWriter, Error, Read, Result, Seek, SeekFrom, Write};
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Mutex;

/// How far it is, and the way to stop it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub stop: AtomicBool,
}
impl Progress {
    fn stopped(&self) -> Result<()> {
        if self.stop.load(SeqCst) {
            Err(Error::other(STOPPED))
        } else {
            Ok(())
        }
    }
    pub fn part(&self) -> f32 {
        self.done.load(SeqCst) as f32 / self.total.load(SeqCst).max(1) as f32
    }
}
/// The one failure nobody needs to be told of.
pub const STOPPED: &str = "stopped";

const PIECE: usize = 1 << 20;
const DIR: u32 = 0x10;
const LINK: u32 = 0x400;
/// Sizes from here on need the longer fields.
const LONG: u64 = 0xffff_0000;

struct Item {
    path: String,
    name: String,
    dir: bool,
    size: u64,
    /// Seconds since 1970, UTC.
    time: i64,
}
fn gather(path: String, name: String, out: &mut Vec<Item>, missing: &mut Vec<String>) {
    let Ok(m) = std::fs::symlink_metadata(long(&path)) else {
        missing.push(path);
        return;
    };
    let time = (m.last_write_time() / 10_000_000) as i64 - 11_644_473_600;
    if m.file_attributes() & DIR == 0 {
        out.push(Item { path, name, dir: false, size: m.file_size(), time });
    } else if m.file_attributes() & LINK == 0 || std::fs::read_link(long(&path)).is_err() {
        out.push(Item { path: path.clone(), name: format!("{name}/"), dir: true, size: 0, time });
        match disk::list(&path) {
            Ok(mut all) => {
                all.sort_by(|a, b| a.key.cmp(&b.key));
                for e in all {
                    gather(files::join(&path, &e.name), format!("{name}/{}", e.name), out, missing);
                }
            }
            Err(_) => missing.push(path),
        }
    }
}
/// The time as the old fields have it: local, in steps of two seconds.
fn dos(utc: i64) -> u32 {
    let t = to_local(utc);
    let d = smooth_core::date::Date::from_days(t.div_euclid(86400));
    let s = t.rem_euclid(86400) as u32;
    if !(1980..2108).contains(&d.y) {
        return 1 << 21 | 1 << 16;
    }
    ((d.y - 1980) as u32) << 25 | (d.m as u32) << 21 | (d.d as u32) << 16 | (s / 3600) << 11 | (s / 60 % 60) << 5 | (s % 60 / 2)
}
fn undos(t: u32) -> i64 {
    let d = smooth_core::date::Date { y: 1980 + (t >> 25) as i32, m: (t >> 21 & 15).clamp(1, 12) as u8, d: (t >> 16 & 31).max(1) as u8 };
    let local = d.days() * 86400 + ((t >> 11 & 31) * 3600 + (t >> 5 & 63) * 60 + (t & 31) * 2) as i64;
    local - (to_local(local) - local)
}

/// One entry of the list at the end.
struct Entry {
    name: String,
    crc: u32,
    packed: u64,
    size: u64,
    at: u64,
    time: i64,
    dir: bool,
}
impl Entry {
    fn head(&self, big: bool) -> Vec<u8> {
        let mut v = b"PK\x03\x04".to_vec();
        self.middle(&mut v, big, if big { 20 } else { 0 });
        if big {
            v.extend([1, 0, 16, 0]);
            v.extend(self.size.to_le_bytes());
            v.extend(self.packed.to_le_bytes());
        }
        v
    }
    fn middle(&self, v: &mut Vec<u8>, big: bool, more: u16) {
        let s = |n: u64| if big { u32::MAX } else { n as u32 };
        v.extend(if big { 45u16 } else { 20 }.to_le_bytes());
        v.extend(if self.name.is_ascii() { 0u16 } else { 0x800 }.to_le_bytes());
        v.extend(if self.dir { 0u16 } else { 8 }.to_le_bytes());
        v.extend(dos(self.time).to_le_bytes());
        v.extend(self.crc.to_le_bytes());
        v.extend(s(self.packed).to_le_bytes());
        v.extend(s(self.size).to_le_bytes());
        v.extend((self.name.len() as u16).to_le_bytes());
        let time = self.stamp();
        v.extend((more + time.len() as u16).to_le_bytes());
        if v.starts_with(b"PK\x03") {
            v.extend(self.name.as_bytes());
            v.extend(time);
        }
    }
    /// The time in seconds and without a time zone.
    fn stamp(&self) -> Vec<u8> {
        i32::try_from(self.time).map_or(vec![], |t| [&[0x55, 0x54, 5, 0, 1][..], &t.to_le_bytes()].concat())
    }
    fn listed(&self) -> Vec<u8> {
        let big = self.size >= LONG || self.packed >= LONG || self.at >= LONG;
        let mut v = b"PK\x01\x02".to_vec();
        v.extend(if big { 45u16 } else { 20 }.to_le_bytes());
        self.middle(&mut v, big, if big { 28 } else { 0 });
        v.extend([0; 6]);
        v.extend(if self.dir { DIR } else { 0x20 }.to_le_bytes());
        v.extend(if big { u32::MAX } else { self.at as u32 }.to_le_bytes());
        v.extend(self.name.as_bytes());
        v.extend(self.stamp());
        if big {
            v.extend([1, 0, 24, 0]);
            [self.size, self.packed, self.at].iter().for_each(|n| v.extend(n.to_le_bytes()));
        }
        v
    }
}

enum Work {
    /// Small enough to be read and packed in one go.
    Whole(String),
    /// A part of a large one: what went before it, and where it begins.
    Part(Vec<u8>, usize, bool),
}
struct Out {
    data: Vec<u8>,
    raw: u64,
    crc: u32,
}
struct Line {
    item: usize,
    first: bool,
    last: bool,
    /// Of all up to here, for parts.
    crc: u32,
    /// Nothing to wait for: a folder.
    empty: bool,
}
fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 24)
}
/// Read even what another program has open.
fn open(path: &str) -> Result<File> {
    std::fs::OpenOptions::new().read(true).share_mode(7).open(long(path))
}
/// Something to pack, and where to say what became of it.
type Order = (Work, SyncSender<Result<Out>>);
fn packer(rx: &Mutex<Receiver<Order>>) {
    loop {
        let Ok((w, tx)) = rx.lock().unwrap_or_else(|e| e.into_inner()).recv() else { return };
        let r = match w {
            Work::Whole(p) => (|| {
                let mut b = vec![];
                open(&p)?.take(8 * PIECE as u64).read_to_end(&mut b)?;
                Ok(Out { crc: deflate::crc(0, &b), raw: b.len() as u64, data: deflate::pack(&b, 0, true) })
            })(),
            Work::Part(b, from, last) => Ok(Out { crc: 0, raw: (b.len() - from) as u64, data: deflate::pack(&b, from, last) }),
        };
        let _ = tx.send(r);
    }
}
/// Hand out the work in order. Ends early if nobody wants the lines any more.
fn reader(items: &[Item], work: SyncSender<Order>, lines: SyncSender<(Line, Receiver<Result<Out>>)>) {
    let send = |l: Line, w: Option<Work>| {
        let (tx, rx) = sync_channel(1);
        lines.send((l, rx)).is_ok() && w.is_none_or(|w| work.send((w, tx)).is_ok())
    };
    for (item, i) in items.iter().enumerate() {
        if i.dir || i.size <= PIECE as u64 {
            if !send(Line { item, first: true, last: true, crc: 0, empty: i.dir }, (!i.dir).then(|| Work::Whole(i.path.clone()))) {
                return;
            }
            continue;
        }
        let Ok(mut f) = open(&i.path) else {
            // The line without work says it could not be read.
            if !send(Line { item, first: true, last: true, crc: 0, empty: false }, None) {
                return;
            }
            continue;
        };
        let (mut before, mut crc, mut first) = (vec![], 0, true);
        let read = |f: &mut File| {
            let mut b = Vec::with_capacity(PIECE);
            f.take(PIECE as u64).read_to_end(&mut b).map(|_| b)
        };
        let mut next = read(&mut f);
        loop {
            // A fault in the middle leaves a line without work, too.
            let Ok(b) = next else {
                send(Line { item, first, last: true, crc, empty: false }, None);
                break;
            };
            next = if b.len() < PIECE { Ok(vec![]) } else { read(&mut f) };
            let last = next.as_ref().is_ok_and(|n| n.is_empty());
            crc = deflate::crc(crc, &b);
            let from = before.len();
            let buf = [std::mem::take(&mut before), b].concat();
            before = buf[buf.len() - buf.len().min(deflate::WINDOW)..].to_vec();
            if !send(Line { item, first, last, crc, empty: false }, Some(Work::Part(buf, from, last))) {
                return;
            }
            first = false;
            if last {
                break;
            }
        }
    }
}
/// Pack files and folders that lie beside each other. Gives what could not be read.
pub fn pack(all: &[String], to: &str, p: &Progress) -> Result<Vec<String>> {
    let (mut items, mut missing) = (vec![], vec![]);
    all.iter().for_each(|f| gather(f.clone(), files::name(f).to_string(), &mut items, &mut missing));
    p.total.store(items.iter().map(|i| i.size).sum(), SeqCst);
    let f = File::create_new(long(to))?;
    let r = write(&items, f, &mut missing, p);
    if r.is_err() {
        let _ = std::fs::remove_file(long(to));
    }
    r.map(|()| missing)
}
fn write(items: &[Item], f: File, missing: &mut Vec<String>, p: &Progress) -> Result<()> {
    let mut f = BufWriter::with_capacity(1 << 20, f);
    let n = threads();
    let (work, todo) = sync_channel(n * 2);
    let (lines, ready) = sync_channel::<(Line, Receiver<Result<Out>>)>(n * 4);
    let todo = Mutex::new(todo);
    let mut list: Vec<Entry> = vec![];
    let mut at = 0u64;
    std::thread::scope(|s| -> Result<()> {
        // Dropped at the end of this block, also when it ends early, so all others stop as well.
        let ready = ready;
        (0..n).for_each(|_| drop(s.spawn(|| packer(&todo))));
        s.spawn(move || reader(items, work, lines));
        for (l, rx) in ready {
            p.stopped()?;
            let i = &items[l.item];
            let new = Entry { name: i.name.clone(), crc: 0, packed: 0, size: 0, at, time: i.time, dir: i.dir };
            if l.empty {
                let h = new.head(false);
                f.write_all(&h)?;
                at += h.len() as u64;
                list.push(new);
                continue;
            }
            let o = match rx.recv() {
                Ok(Ok(o)) => o,
                _ if l.first => {
                    missing.push(i.path.clone());
                    continue;
                }
                _ => return Err(Error::other(format!("“{}” could not be read to its end.", files::name(&i.path)))),
            };
            p.done.fetch_add(o.raw, SeqCst);
            let big = i.size >= LONG;
            if l.first && l.last {
                let e = Entry { crc: if o.crc > 0 { o.crc } else { l.crc }, packed: o.data.len() as u64, size: o.raw, ..new };
                let h = e.head(false);
                f.write_all(&h)?;
                f.write_all(&o.data)?;
                at += h.len() as u64 + e.packed;
                list.push(e);
                continue;
            }
            if l.first {
                // What is not known yet is written once it is.
                let h = new.head(big);
                f.write_all(&h)?;
                at += h.len() as u64;
                list.push(new);
            }
            f.write_all(&o.data)?;
            at += o.data.len() as u64;
            if let Some(e) = list.last_mut() {
                e.packed += o.data.len() as u64;
                e.size += o.raw;
                if l.last {
                    e.crc = l.crc;
                    if !big && (e.size >= u32::MAX as u64 || e.packed >= u32::MAX as u64) {
                        return Err(Error::other(format!("“{}” grew while it was being packed.", files::name(&i.path))));
                    }
                    f.seek(SeekFrom::Start(e.at))?;
                    f.write_all(&e.head(big))?;
                    f.seek(SeekFrom::Start(at))?;
                }
            }
        }
        Ok(())
    })?;
    let from = at;
    for e in &list {
        let b = e.listed();
        f.write_all(&b)?;
        at += b.len() as u64;
    }
    let (n, size) = (list.len() as u64, at - from);
    let big = n >= 0xffff || at >= LONG;
    if big {
        let mut v = b"PK\x06\x06".to_vec();
        v.extend(44u64.to_le_bytes());
        v.extend([45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        [n, n, size, from].iter().for_each(|x| v.extend(x.to_le_bytes()));
        v.extend(b"PK\x06\x07\0\0\0\0");
        v.extend(at.to_le_bytes());
        v.extend(1u32.to_le_bytes());
        f.write_all(&v)?;
    }
    let mut v = b"PK\x05\x06\0\0\0\0".to_vec();
    let few = if big { 0xffff } else { n as u16 };
    v.extend(few.to_le_bytes());
    v.extend(few.to_le_bytes());
    v.extend(if big { u32::MAX } else { size as u32 }.to_le_bytes());
    v.extend(if big { u32::MAX } else { from as u32 }.to_le_bytes());
    v.extend([0, 0]);
    f.write_all(&v)?;
    f.flush()
}

/// What the list says about one file in there.
struct Found {
    name: String,
    method: u16,
    secret: bool,
    crc: u32,
    packed: u64,
    size: u64,
    at: u64,
    time: i64,
}
fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*b.get(i..)?.first_chunk()?))
}
fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*b.get(i..)?.first_chunk()?))
}
fn u64_at(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*b.get(i..)?.first_chunk()?))
}
fn read_at(f: &File, at: u64, n: usize) -> Option<Vec<u8>> {
    let mut b = vec![0; n];
    let mut have = 0;
    while have < n {
        match f.seek_read(&mut b[have..], at + have as u64) {
            Ok(k) if k > 0 => have += k,
            _ => return None,
        }
    }
    Some(b)
}
/// Letters from before there was one alphabet for all.
fn old_text(b: &[u8]) -> String {
    use windows::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    let mut w = vec![0u16; b.len() + 1];
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut w)) };
    String::from_utf16_lossy(&w[..n.max(0) as usize])
}
fn contents(f: &File) -> Option<Vec<Found>> {
    let len = f.metadata().ok()?.len();
    let tail = len.min(22 + 65535);
    let b = read_at(f, len - tail, tail as usize)?;
    let i = (0..=b.len().checked_sub(22)?).rev().find(|i| b[*i..].starts_with(b"PK\x05\x06") && u16_at(&b, i + 20).is_some_and(|c| i + 22 + c as usize <= b.len()))?;
    let end = len - tail + i as u64;
    let (mut n, mut size, mut from) = (u16_at(&b, i + 10)? as u64, u32_at(&b, i + 12)? as u64, u32_at(&b, i + 16)? as u64);
    let mut list_end = end;
    if let Some(l) = i.checked_sub(20).filter(|l| b[*l..].starts_with(b"PK\x06\x07")) {
        let at = u64_at(&b, l + 8)?;
        let e = read_at(f, at, 56).filter(|e| e.starts_with(b"PK\x06\x06"))?;
        (n, size, from) = (u64_at(&e, 32)?, u64_at(&e, 40)?, u64_at(&e, 48)?);
        list_end = at;
    }
    // Something may have been put in front of it, such as a program that unpacks it.
    let shift = list_end.checked_sub(size)?.checked_sub(from)?;
    let l = read_at(f, from + shift, usize::try_from(size).ok()?)?;
    let mut out = Vec::with_capacity((n as usize).min(size as usize / 46));
    let mut p = 0;
    while l.get(p..).is_some_and(|b| b.starts_with(b"PK\x01\x02")) {
        let h = &l[p..];
        let (flags, nl, el, cl) = (u16_at(h, 8)?, u16_at(h, 28)? as usize, u16_at(h, 30)? as usize, u16_at(h, 32)? as usize);
        let name = h.get(46..46 + nl)?;
        let mut x = h.get(46 + nl..46 + nl + el)?;
        let mut e = Found {
            name: if flags & 0x800 != 0 { String::from_utf8_lossy(name).into() } else { std::str::from_utf8(name).map_or_else(|_| old_text(name), String::from) },
            method: u16_at(h, 10)?,
            secret: flags & 1 != 0,
            crc: u32_at(h, 16)?,
            packed: u32_at(h, 20)? as u64,
            size: u32_at(h, 24)? as u64,
            at: u32_at(h, 42)? as u64,
            time: undos(u32_at(h, 12)?),
        };
        while let (Some(id), Some(n)) = (u16_at(x, 0), u16_at(x, 2)) {
            let Some(mut v) = x.get(4..4 + n as usize) else { break };
            if id == 1 {
                for f in [&mut e.size, &mut e.packed, &mut e.at] {
                    if *f == u32::MAX as u64 {
                        *f = u64_at(v, 0)?;
                        v = &v[8..];
                    }
                }
            } else if id == 0x5455 && v.first().is_some_and(|b| b & 1 != 0) {
                e.time = u32_at(v, 1).map_or(e.time, |t| t as i32 as i64);
            }
            x = &x[4 + n as usize..];
        }
        e.at = e.at.checked_add(shift)?;
        out.push(e);
        p += 46 + nl + el + cl;
    }
    (out.len() as u64 == n || n == 0xffff).then_some(out)
}
/// The parts of a name in an archive as this disk can have them, or nothing if it wants to go
/// somewhere it should not.
fn parts(name: &str) -> Option<Vec<String>> {
    let name = name.replace('\\', "/");
    let mut v = vec![];
    for p in name.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if p == ".." {
            return None;
        }
        let mut p: String = p.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).take(250).collect();
        while p.ends_with(['.', ' ']) {
            p.pop();
            p.push('_');
        }
        if files::wrong(&p).is_some() {
            p.insert(0, '_');
        }
        v.push(p);
    }
    Some(v)
}
struct Raw<'a> {
    f: &'a File,
    at: u64,
    left: u64,
}
impl Read for Raw<'_> {
    fn read(&mut self, b: &mut [u8]) -> Result<usize> {
        let n = (b.len() as u64).min(self.left) as usize;
        let k = self.f.seek_read(&mut b[..n], self.at)?;
        self.at += k as u64;
        self.left -= k as u64;
        Ok(k)
    }
}
fn one(f: &File, e: &Found, to: &str, zone: Option<&[u8]>, p: &Progress) -> Result<()> {
    let bad = || Error::other("damaged");
    let h = read_at(f, e.at, 30).filter(|h| h.starts_with(b"PK\x03\x04")).ok_or_else(bad)?;
    let skip = 30 + u16_at(&h, 26).unwrap_or(0) as u64 + u16_at(&h, 28).unwrap_or(0) as u64;
    let mut raw = Raw { f, at: e.at + skip, left: e.packed };
    let out = File::create_new(to)?;
    let r = (|| {
        let mut w = BufWriter::with_capacity(256 << 10, &out);
        let (mut crc, mut n) = (0, 0u64);
        let mut give = |b: &[u8]| {
            p.stopped()?;
            n += b.len() as u64;
            // It must not become more than it said, or a small archive could fill the disk.
            if n > e.size {
                return Err(bad());
            }
            crc = deflate::crc(crc, b);
            p.done.fetch_add(b.len() as u64, SeqCst);
            w.write_all(b)
        };
        if e.method == 8 {
            deflate::unpack(&mut raw, give)?;
        } else {
            let mut b = vec![0; 256 << 10];
            loop {
                match raw.read(&mut b)? {
                    0 => break,
                    k => give(&b[..k])?,
                }
            }
        }
        w.flush()?;
        if n != e.size || crc != e.crc {
            return Err(bad());
        }
        Ok(())
    })();
    if r.is_ok() {
        let _ = out.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(e.time.clamp(0, now() + 86400 * 3650) as u64));
    }
    drop(out);
    match r {
        Ok(()) => mark(to, zone),
        Err(_) => drop(std::fs::remove_file(to)),
    }
    r
}
/// The mark of files from the internet, for which Windows warns before it runs them.
pub fn zone(path: &str) -> Option<Vec<u8>> {
    std::fs::read(format!("{}:Zone.Identifier", long(path))).ok()
}
/// What comes out of a marked archive gets the same mark.
pub fn mark(path: &str, zone: Option<&[u8]>) {
    if let Some(z) = zone {
        let _ = std::fs::write(format!("{path}:Zone.Identifier"), z);
    }
}
#[derive(Debug, Default, PartialEq)]
pub struct Unpacked {
    pub to: String,
    pub files: usize,
    /// Names, and why they stayed in there.
    pub left: Vec<(String, &'static str)>,
}
/// Unpack into `dir`: into the folder that is in there if there is only one, else into a new one
/// with the name of the archive.
pub fn unpack(file: &str, dir: &str, p: &Progress) -> Result<Unpacked> {
    let f = File::open(long(file))?;
    let list = contents(&f).ok_or_else(|| Error::other("This is not a zip file, or it is damaged."))?;
    let mut u = Unpacked::default();
    let mut all: Vec<(Vec<String>, bool, &Found)> = vec![];
    for e in &list {
        match parts(&e.name) {
            _ if e.secret => u.left.push((e.name.clone(), "it needs a password")),
            _ if !matches!(e.method, 0 | 8) => u.left.push((e.name.clone(), "it is packed in a way that isn't known here")),
            None => u.left.push((e.name.clone(), "it wanted to go outside of the folder")),
            Some(v) if v.is_empty() => {}
            Some(v) => all.push((v, e.name.ends_with(['/', '\\']), e)),
        }
    }
    let total = all.iter().fold(0u64, |a, x| a.saturating_add(x.2.size));
    if disk::room(dir).is_some_and(|(free, _)| free < total) {
        return Err(Error::other("There isn't enough room for what is in it."));
    }
    let Some(first) = all.first() else {
        let why = u.left.first().map_or("There is nothing in this archive.".into(), |l| format!("Nothing could be unpacked: {}.", l.1));
        return Err(Error::other(why));
    };
    p.total.store(total, SeqCst);
    let single = all.iter().all(|x| x.0[0].eq_ignore_ascii_case(&first.0[0]));
    let is_file = single && all.len() == 1 && !first.1 && first.0.len() == 1;
    let name = if single { first.0[0].clone() } else { files::split(files::name(file)).0.to_string() };
    u.to = files::join(dir, &files::free(&name, !is_file, |n| disk::exists(&files::join(dir, n))));
    let root = long(&u.to);
    let place = |v: &[String]| v.iter().skip(single as usize).fold(root.clone(), |a, b| format!("{a}\\{b}"));
    let mark = zone(file);
    if !is_file {
        std::fs::create_dir(&root)?;
        for (v, d, _) in &all {
            std::fs::create_dir_all(place(if *d { v } else { &v[..v.len() - 1] }))?;
        }
    }
    let (next, good, left) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| {
        for _ in 0..threads().min(all.len()) {
            s.spawn(|| {
                while let Some((v, d, e)) = all.get(next.fetch_add(1, SeqCst)) {
                    if p.stop.load(SeqCst) {
                        return;
                    }
                    if *d {
                        continue;
                    }
                    let to = place(v);
                    let r = one(&f, e, &to, mark.as_deref(), p);
                    let r = if r.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists) {
                        // Two with the same name, or with one that differs only in its size of letters.
                        let (at, n) = to.rsplit_once('\\').unwrap_or(("", &to));
                        one(&f, e, &format!("{at}\\{}", files::free(n, false, |n| std::fs::symlink_metadata(format!("{at}\\{n}")).is_ok())), mark.as_deref(), p)
                    } else {
                        r
                    };
                    match r {
                        Ok(()) => _ = good.fetch_add(1, SeqCst),
                        Err(x) => {
                            let why = if matches!(x.kind(), std::io::ErrorKind::Other | std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof) {
                                "it is damaged"
                            } else {
                                "it could not be written"
                            };
                            left.lock().unwrap_or_else(|e| e.into_inner()).push((e.name.clone(), why));
                        }
                    }
                }
            });
        }
    });
    if p.stop.load(SeqCst) {
        // It made this itself a moment ago, so nothing else is in there.
        let _ = if is_file { std::fs::remove_file(&root) } else { std::fs::remove_dir_all(&root) };
        return Err(Error::other(STOPPED));
    }
    u.files = good.into_inner();
    u.left.extend(left.into_inner().unwrap_or_else(|e| e.into_inner()));
    if is_file && u.files == 0 {
        return Err(Error::other("This archive is damaged."));
    }
    Ok(u)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Dir(String);
    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().canonicalize().unwrap().join(format!("smooth-zip-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d.to_string_lossy().trim_start_matches(r"\\?\").to_string())
        }
        fn p(&self, s: &str) -> String {
            files::join(&self.0, s)
        }
        fn put(&self, s: &str, b: &[u8]) -> String {
            let p = self.p(s);
            std::fs::create_dir_all(long(files::parent(&p).unwrap())).unwrap();
            std::fs::write(long(&p), b).unwrap();
            p
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(long(&self.0));
        }
    }
    /// All files below a folder with what is in them.
    fn all(root: &str, sub: &str) -> Vec<(String, Vec<u8>)> {
        let mut v = vec![];
        for e in disk::list(&files::join(root, sub)).unwrap() {
            let n = if sub.is_empty() { e.name.to_string() } else { files::join(sub, &e.name) };
            if e.dir {
                v.push((format!("{n}\\"), vec![]));
                v.extend(all(root, &n));
            } else {
                v.push((n.clone(), std::fs::read(long(&files::join(root, &n))).unwrap()));
            }
        }
        v.sort();
        v
    }
    fn fill(d: &Dir) {
        let big: Vec<u8> = (0..5_300_000u32).map(|i| ((i / 7) ^ (i >> 9)) as u8).collect();
        d.put(r"in\big.bin", &big);
        d.put(r"in\exact.bin", &big[..2 * PIECE]);
        d.put(r"in\-ü日本.txt", "żółw".as_bytes());
        d.put(r"in\sub\deeper\none.txt", b"");
        std::fs::create_dir(d.p(r"in\empty")).unwrap();
        (0..300).for_each(|i| drop(d.put(&format!(r"in\many\{i}.txt"), format!("{i}").repeat(i).as_bytes())));
        d.put(&format!(r"in\{0}\{0}\{0}.txt", "long".repeat(25)), b"far down");
    }
    #[test]
    fn a_folder_survives() {
        let d = Dir::new("round");
        fill(&d);
        let time = std::fs::metadata(d.p(r"in\big.bin")).unwrap().modified().unwrap();
        let p = Progress::default();
        assert_eq!(pack(&[d.p("in")], &d.p("a.zip"), &p).unwrap(), Vec::<String>::new());
        assert_eq!(p.done.load(SeqCst), p.total.load(SeqCst));
        assert!(pack(&[d.p("in")], &d.p("a.zip"), &p).is_err(), "never over another");
        let u = unpack(&d.p("a.zip"), &d.0, &Progress::default()).unwrap();
        assert_eq!((u.to.as_str(), u.files, u.left.len()), (d.p("in (2)").as_str(), 305, 0));
        assert!(all(&d.p("in"), "") == all(&d.p("in (2)"), ""));
        let new = std::fs::metadata(d.p(r"in (2)\big.bin")).unwrap().modified().unwrap();
        assert!(time.duration_since(new).unwrap_or_default().as_secs() < 2);
        // For a look at it from outside: see `other_programs`.
        if let Ok(to) = std::env::var("SMOOTH_ZIP_OUT") {
            std::fs::copy(d.p("a.zip"), to).unwrap();
        }
    }
    #[test]
    fn one_file_and_several() {
        let d = Dir::new("few");
        let (a, b) = (d.put("a.txt", b"a"), d.put("b.txt", b"b"));
        pack(std::slice::from_ref(&a), &d.p("one.zip"), &Progress::default()).unwrap();
        assert_eq!(unpack(&d.p("one.zip"), &d.0, &Progress::default()).unwrap().to, d.p("a (2).txt"));
        let gone = d.p("ghost.txt");
        assert_eq!(pack(&[a, gone.clone(), b], &d.p("two.zip"), &Progress::default()).unwrap(), [gone]);
        std::fs::write(format!("{}:Zone.Identifier", d.p("two.zip")), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let u = unpack(&d.p("two.zip"), &d.0, &Progress::default()).unwrap();
        assert_eq!((u.to.as_str(), all(&u.to, "").len()), (d.p("two").as_str(), 2));
        assert!(zone(&d.p(r"two\a.txt")).unwrap().starts_with(b"[ZoneTransfer]"), "still from the internet");
    }
    #[test]
    fn it_can_be_stopped() {
        let d = Dir::new("stop");
        fill(&d);
        let p = Progress::default();
        pack(&[d.p("in")], &d.p("a.zip"), &p).unwrap();
        p.stop.store(true, SeqCst);
        assert_eq!(pack(&[d.p("in")], &d.p("b.zip"), &p).unwrap_err().to_string(), STOPPED);
        assert_eq!(unpack(&d.p("a.zip"), &d.0, &p).unwrap_err().to_string(), STOPPED);
        assert!(!disk::exists(&d.p("b.zip")) && !disk::exists(&d.p("in (2)")));
    }
    #[test]
    fn names_are_not_trusted() {
        assert_eq!(parts("a/../../b"), None);
        assert_eq!(parts(r"..\x"), None);
        assert_eq!(parts("/abs//./x").unwrap(), ["abs", "x"]);
        assert_eq!(parts(r"C:\Windows\x.dll").unwrap(), ["C_", "Windows", "x.dll"]);
        assert_eq!(parts("a:b/con.txt/end. /q?").unwrap(), ["a_b", "_con.txt", "end._", "q_"]);
    }
    #[test]
    fn damage_is_noticed() {
        let d = Dir::new("bad");
        let a = d.put("a.txt", &b"some words ".repeat(400));
        pack(&[a], &d.p("a.zip"), &Progress::default()).unwrap();
        let mut b = std::fs::read(d.p("a.zip")).unwrap();
        b[60] ^= 4;
        d.put("bad.zip", &b);
        assert_eq!(unpack(&d.p("bad.zip"), &d.0, &Progress::default()).unwrap_err().to_string(), "This archive is damaged.");
        assert!(!disk::exists(&d.p("a (2).txt")));
        d.put("no.zip", b"no");
        assert!(unpack(&d.p("no.zip"), &d.0, &Progress::default()).is_err());
        for i in 0..b.len().min(600) {
            // Anything may be wrong in there; it must never fall over.
            let mut c = std::fs::read(d.p("a.zip")).unwrap();
            let k = c.len() - 1 - i % c.len();
            c[k] ^= 0xff;
            std::fs::write(d.p("x.zip"), &c).unwrap();
            let _ = contents(&File::open(d.p("x.zip")).unwrap());
        }
    }
    #[test]
    fn times() {
        for t in [1_700_000_000, 1_720_000_000, 1_766_800_000] {
            assert_eq!(undos(dos(t)), t);
        }
        // A look at an archive another program made, if there is one.
        if let (Ok(z), Ok(to)) = (std::env::var("SMOOTH_ZIP_IN"), std::env::var("SMOOTH_ZIP_TO")) {
            println!("{:?}", unpack(&z, &to, &Progress::default()));
        }
    }
}
