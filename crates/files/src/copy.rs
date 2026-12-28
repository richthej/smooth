//! Copying many files. Windows' own way takes about as long for every one of them as the disk takes
//! for ten or twenty, so what needs no questions is copied here, several at a time. As soon as
//! something would have to be asked or is out of the ordinary, it is left to Windows; see `ops`.
use crate::disk;
use crate::zip::Progress;
use smooth_core::files;
use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;

/// With fewer files than this nobody notices the difference.
const MANY: usize = 32;
/// Files up to this size are copied side by side, larger ones one after the other: there the disk is
/// what takes the time.
const SMALL: u64 = 4 << 20;
const AT_ONCE: usize = 4;
/// What a file costs besides what is in it, for the bar.
const EACH: u64 = 32 << 10;

struct One {
    from: String,
    to: String,
    size: u64,
}
pub struct Plan {
    /// The outer ones first.
    dirs: Vec<One>,
    files: Vec<One>,
    /// What was asked for, and where it goes.
    top: Vec<(String, String)>,
}
#[derive(Debug, Default, PartialEq)]
pub struct Copied {
    /// What there is now of what was asked for.
    pub made: Vec<String>,
    /// What is left for Windows: a path, and the folder it goes to.
    pub left: Vec<(String, String)>,
}

/// Links, files that are elsewhere or encrypted: these have rules of their own.
fn odd(m: &Metadata) -> bool {
    let a = FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_ENCRYPTED;
    m.file_attributes() & a.0 != 0
}
/// What there is to do, if nothing about it needs Windows. Nothing is changed yet.
pub fn plan(from: &[String], to: &str, p: &Progress) -> Option<Plan> {
    let mut plan = Plan { dirs: vec![], files: vec![], top: vec![] };
    let inside = format!("{}\\", to.trim_end_matches('\\').to_lowercase());
    let mut open = vec![];
    for f in from {
        let f = f.trim_end_matches('\\');
        let at = files::join(to, files::name(f));
        let twice = plan.top.iter().any(|t| t.1.eq_ignore_ascii_case(&at));
        if files::name(f).is_empty() || twice || disk::exists(&at) || inside.starts_with(&format!("{}\\", f.to_lowercase())) {
            return None;
        }
        open.push((f.to_string(), at.clone(), std::fs::symlink_metadata(disk::long(f)).ok()?));
        plan.top.push((f.into(), at));
    }
    while let Some((from, to, m)) = open.pop() {
        if odd(&m) || p.stop.load(SeqCst) {
            return None;
        }
        if !m.is_dir() {
            plan.files.push(One { from, to, size: m.len() });
            continue;
        }
        for e in std::fs::read_dir(disk::long(&from)).ok()? {
            let e = e.ok()?;
            // A name that is no proper text can't be kept in ours.
            let name = e.file_name().into_string().ok()?;
            open.push((files::join(&from, &name), files::join(&to, &name), e.metadata().ok()?));
        }
        plan.dirs.push(One { from, to, size: 0 });
    }
    let size: u64 = plan.files.iter().map(|f| f.size + EACH).sum();
    // Windows says it better if there is no room.
    let room = disk::room(to).is_some_and(|(free, _)| free > size + (64 << 20));
    (plan.files.len() >= MANY && room).then_some(plan)
}

struct Watcher<'a> {
    p: &'a Progress,
    told: u64,
}
unsafe extern "system" fn step(_: i64, done: i64, _: i64, _: i64, _: u32, _: LPPROGRESS_ROUTINE_CALLBACK_REASON, _: HANDLE, _: HANDLE, w: *const std::ffi::c_void) -> COPYPROGRESSROUTINE_PROGRESS {
    let w = unsafe { &mut *(w as *mut Watcher) };
    w.p.done.fetch_add((done as u64).saturating_sub(w.told), SeqCst);
    w.told = w.told.max(done as u64);
    if w.p.stop.load(SeqCst) {
        PROGRESS_CANCEL
    } else {
        PROGRESS_CONTINUE
    }
}
/// With everything that belongs to it: when it was written, attributes, where it was downloaded from.
fn file(f: &One, p: &Progress) -> Result<()> {
    let mut w = Watcher { p, told: 0 };
    let (from, to) = (HSTRING::from(disk::long(&f.from)), HSTRING::from(disk::long(&f.to)));
    // Never over something that has appeared there since.
    let r = unsafe { CopyFileExW(&from, &to, Some(step), Some(&mut w as *mut _ as _), None, COPY_FILE_FAIL_IF_EXISTS) };
    p.done.fetch_add((f.size + EACH).saturating_sub(w.told), SeqCst);
    r
}
/// With its attributes, but as new as it is. That is what Windows does.
fn folder(d: &One) -> Result<()> {
    unsafe { CreateDirectoryExW(&HSTRING::from(disk::long(&d.from)), &HSTRING::from(disk::long(&d.to)), None) }
}

pub fn run(plan: Plan, p: &Progress) -> Copied {
    p.total.store(plan.files.iter().map(|f| f.size + EACH).sum(), SeqCst);
    let stopped = || p.stop.load(SeqCst);
    let mut left: Vec<&One> = vec![];
    let mut without: Vec<String> = vec![];
    let lost = |without: &[String], o: &One| without.iter().any(|w| o.to.starts_with(w.as_str()));
    for d in &plan.dirs {
        if stopped() {
            break;
        }
        if !lost(&without, d) && folder(d).is_err() {
            without.push(format!("{}\\", d.to));
            left.push(d);
        }
    }
    let (small, large): (Vec<&One>, Vec<&One>) = plan.files.iter().filter(|f| !lost(&without, f)).partition(|f| f.size <= SMALL);
    let failed = Mutex::new(vec![]);
    let work = |all: &[&'_ One], next: &AtomicUsize| {
        while let Some(f) = all.get(next.fetch_add(1, SeqCst)).filter(|_| !stopped()) {
            if file(f, p).is_err() && !stopped() {
                failed.lock().unwrap().push(f.to.clone());
            }
        }
    };
    let next = AtomicUsize::new(0);
    std::thread::scope(|t| (0..AT_ONCE).for_each(|_| drop(t.spawn(|| work(&small, &next)))));
    work(&large, &AtomicUsize::new(0));
    let failed: std::collections::HashSet<String> = failed.into_inner().unwrap().into_iter().collect();
    left.extend(plan.files.iter().filter(|f| failed.contains(&f.to)));
    let left: Vec<(String, String)> = if stopped() { vec![] } else { left.iter().filter_map(|o| Some((o.from.clone(), files::parent(&o.to)?.to_string()))).collect() };
    let made = plan.top.iter().map(|t| &t.1).filter(|t| !without.contains(&format!("{t}\\")) && !failed.contains(*t) && disk::exists(t)).cloned().collect();
    Copied { made, left }
}
