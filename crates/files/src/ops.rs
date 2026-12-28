//! Changing files: copy, move, rename, delete, pack, and the way back. Windows does the work and
//! asks what it has to ask, each time on a thread of its own, so the window stays free.
use crate::zip::{self, Progress};
use crate::{copy, disk};
use smooth_core::files;
use smooth_platform::util::{hwnd, take};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Copy(Vec<String>, String),
    Move(Vec<String>, String),
    /// Paths, and the folder each of them is copied to.
    Each(Vec<(String, String)>),
    /// Into the recycle bin.
    Bin(Vec<String>),
    /// For good.
    Erase(Vec<String>),
    /// Paths, and what each is to be called.
    Rename(Vec<(String, String)>),
    Folder(String, String),
    File(String, String),
    Zip(Vec<String>, String),
    /// An archive, and the folder in which what is in it goes.
    Unzip(String, String),
    Undo(Vec<Step>),
}
/// One thing to take back.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// It is there now and was here before.
    Back {
        now: String,
        was: String,
    },
    Made(String),
    /// The file the recycle bin keeps it in, and where it was.
    Binned(String, String),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Done {
    /// What is new, to be shown.
    pub made: Vec<String>,
    pub undo: Vec<Step>,
    /// What went wrong, for people. Empty if there is nothing to tell.
    pub failed: Option<String>,
}
impl Done {
    fn bad(why: impl Into<String>) -> Done {
        Done { failed: Some(why.into()), ..Default::default() }
    }
}

pub fn start(win: isize, job: Job, p: Arc<Progress>, tell: impl FnOnce(Done) + Send + 'static) {
    let _ = std::thread::Builder::new().name("files".into()).spawn(move || {
        // Windows needs a thread like that of a window for its boxes.
        let _ = unsafe { OleInitialize(None) };
        let done = run(win, job, &p);
        unsafe { OleUninitialize() };
        tell(done);
    });
}

fn run(win: isize, job: Job, p: &Progress) -> Done {
    match job {
        Job::Copy(from, to) => copies(win, from, to, p),
        Job::Rename(all) => rename(win, all),
        Job::Undo(steps) => undo(win, steps),
        Job::Zip(files, to) => pack(&files, &to, p),
        Job::Unzip(file, to) => unpack(&file, &to, p),
        job => work(win, &job).unwrap_or_else(|e| Done::bad(why(&e))),
    }
}
/// Many files are copied by ourselves, which is far quicker. What did not work that way is up to
/// Windows, which asks what to do about it.
fn copies(win: isize, from: Vec<String>, to: String, p: &Progress) -> Done {
    let by_windows = |job: Job| work(win, &job).unwrap_or_else(|e| Done::bad(why(&e)));
    let Some(plan) = copy::plan(&from, &to, p) else {
        // Whoever has stopped it by now doesn't want it from Windows either.
        return if p.stop.load(SeqCst) { Done::default() } else { by_windows(Job::Copy(from, to)) };
    };
    let c = copy::run(plan, p);
    let mut d = Done { undo: c.made.iter().cloned().map(Step::Made).collect(), made: c.made, failed: None };
    if !c.left.is_empty() {
        let mut r = by_windows(Job::Each(c.left));
        // What lies deeper goes with the folder it is in.
        let top = |b: &str| files::parent(b).is_some_and(|u| u.trim_end_matches('\\').eq_ignore_ascii_case(to.trim_end_matches('\\')));
        r.undo.retain(|s| matches!(s, Step::Made(b) if top(b)));
        r.made.retain(|b| top(b));
        d.undo.extend(r.undo);
        d.made.extend(r.made);
        d.failed = r.failed;
    }
    d
}
fn why(e: &Error) -> String {
    let m = e.message();
    if m.trim().is_empty() {
        format!("Windows says {:#x}.", e.code().0)
    } else {
        m.trim().to_string()
    }
}

/// What has happened: from where to where, and the item it became.
#[derive(Default)]
struct Log {
    moved: Vec<(String, String)>,
    made: Vec<(String, String)>,
    binned: Vec<(String, Option<String>)>,
}
fn path(i: &Ref<IShellItem>) -> Option<String> {
    unsafe { i.as_ref()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(take) }
}
#[implement(IFileOperationProgressSink)]
struct Sink(Rc<RefCell<Log>>);
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, from: Ref<IShellItem>, _: &PCWSTR, r: HRESULT, to: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(a), Some(b)) = (r.is_ok(), path(&from), path(&to)) {
            self.0.borrow_mut().moved.push((a, b));
        }
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, from: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, r: HRESULT, to: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(a), Some(b)) = (r.is_ok(), path(&from), path(&to)) {
            self.0.borrow_mut().moved.push((a, b));
        }
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, from: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, r: HRESULT, to: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(a), Some(b)) = (r.is_ok(), path(&from), path(&to)) {
            self.0.borrow_mut().made.push((a, b));
        }
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, from: Ref<IShellItem>, r: HRESULT, to: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(a)) = (r.is_ok(), path(&from)) {
            self.0.borrow_mut().binned.push((a, path(&to)));
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, r: HRESULT, to: Ref<IShellItem>) -> Result<()> {
        if let (true, Some(b)) = (r.is_ok(), path(&to)) {
            self.0.borrow_mut().made.push((String::new(), b));
        }
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}
fn item(path: &str) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }
}

fn work(win: isize, job: &Job) -> Result<Done> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_NOCONFIRMMKDIR | FOF_ALLOWUNDO | FOFX_SHOWELEVATIONPROMPT;
        if cfg!(test) {
            flags |= FOF_NO_UI;
        }
        if win != 0 {
            op.SetOwnerWindow(hwnd(win))?;
        }
        let log = Rc::new(RefCell::new(Log::default()));
        let sink: IFileOperationProgressSink = Sink(log.clone()).into();
        // What was there before is not ours to take away again.
        let mut there: Vec<String> = vec![];
        let (mut missing, mut some) = (None, false);
        let mut add = |r: Result<()>| match r {
            Ok(()) => some = true,
            Err(e) => {
                missing.get_or_insert(e);
            }
        };
        match job {
            Job::Copy(from, to) | Job::Move(from, to) => {
                let into = item(to)?;
                let copy = matches!(job, Job::Copy(..));
                for f in from {
                    let same = files::parent(f).is_some_and(|p| p.eq_ignore_ascii_case(to.trim_end_matches('\\')) || p.eq_ignore_ascii_case(to));
                    if same && !copy {
                        continue;
                    }
                    if same {
                        // A copy beside the original gets another name.
                        flags |= FOF_RENAMEONCOLLISION;
                    }
                    let at = files::join(to, files::name(f));
                    if disk::exists(&at) {
                        there.push(at.to_lowercase());
                    }
                    add(item(f).and_then(|i| if copy { op.CopyItem(&i, &into, None, &sink) } else { op.MoveItem(&i, &into, None, &sink) }));
                }
            }
            Job::Each(all) => {
                for (f, to) in all {
                    let at = files::join(to, files::name(f));
                    if disk::exists(&at) {
                        there.push(at.to_lowercase());
                    }
                    add(item(f).and_then(|i| op.CopyItem(&i, &item(to)?, None, &sink)));
                }
            }
            Job::Bin(all) => {
                // It asks only if something is too large for the bin or lies where there is none.
                flags |= FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING;
                all.iter().for_each(|f| add(item(f).and_then(|i| op.DeleteItem(&i, &sink))));
            }
            Job::Erase(all) => {
                flags = (flags & !FOF_ALLOWUNDO) | FOF_NOCONFIRMATION;
                all.iter().for_each(|f| add(item(f).and_then(|i| op.DeleteItem(&i, &sink))));
            }
            Job::Rename(all) => all.iter().for_each(|(f, n)| add(item(f).and_then(|i| op.RenameItem(&i, &HSTRING::from(n), &sink)))),
            Job::Folder(dir, name) => add(item(dir).and_then(|d| op.NewItem(&d, FILE_ATTRIBUTE_DIRECTORY.0, &HSTRING::from(name), None, &sink))),
            Job::File(dir, name) => add(item(dir).and_then(|d| op.NewItem(&d, FILE_ATTRIBUTE_NORMAL.0, &HSTRING::from(name), None, &sink))),
            Job::Zip(..) | Job::Unzip(..) | Job::Undo(_) => {}
        }
        if !some {
            // Windows calls it a catastrophe to be asked for nothing.
            return Ok(Done { failed: missing.map(|e| why(&e)), ..Default::default() });
        }
        op.SetOperationFlags(flags)?;
        let result = op.PerformOperations();
        let halted = op.GetAnyOperationsAborted().is_ok_and(|b| b.as_bool());
        let log = log.take();
        let ours = |to: &String| !there.contains(&to.to_lowercase());
        let wanted = |from: &String| match job {
            Job::Copy(v, _) | Job::Move(v, _) | Job::Bin(v) => v.iter().any(|f| f.eq_ignore_ascii_case(from)),
            Job::Each(v) => v.iter().any(|f| f.0.eq_ignore_ascii_case(from)),
            _ => true,
        };
        let mut d = Done::default();
        for (a, b) in log.moved.into_iter().filter(|(a, _)| wanted(a)) {
            if ours(&b) {
                d.undo.push(Step::Back { now: b.clone(), was: a });
            }
            d.made.push(b);
        }
        for (_, b) in log.made.into_iter().filter(|(a, _)| a.is_empty() || wanted(a)) {
            if ours(&b) {
                d.undo.push(Step::Made(b.clone()));
            }
            d.made.push(b);
        }
        d.undo.extend(log.binned.into_iter().filter(|(a, _)| wanted(a)).filter_map(|(a, i)| Some(Step::Binned(i?, a))));
        // Windows has shown its own box for what went wrong on the way, and stopping is no mistake.
        d.failed = match (missing, result) {
            (Some(e), _) => Some(why(&e)),
            (None, Err(e)) if !halted && d.made.is_empty() && d.undo.is_empty() => Some(why(&e)),
            _ => None,
        };
        Ok(d)
    }
}

/// New names, also if two files swap theirs.
fn rename(win: isize, all: Vec<(String, String)>) -> Done {
    let new = |(p, n): &(String, String)| files::parent(p).map_or_else(|| n.clone(), |d| files::join(d, n));
    let all: Vec<(String, String)> = all.into_iter().filter(|x| new(x) != x.0).collect();
    let taken = |x: &(String, String)| all.iter().any(|o| o.0 != x.0 && o.0.eq_ignore_ascii_case(&new(x)));
    if !all.iter().any(taken) {
        return if all.is_empty() { Done::default() } else { run_work(win, &Job::Rename(all)) };
    }
    // First out of each other's way.
    let mark = std::process::id();
    let aside: Vec<(String, String)> = all.iter().enumerate().map(|(i, x)| (x.0.clone(), format!("~{mark}-{i}{}", files::split(files::name(&x.0)).1))).collect();
    let first = run_work(win, &Job::Rename(aside.clone()));
    let moved: Vec<(String, String)> = all.iter().zip(&aside).filter(|(_, a)| disk::exists(&new(a))).map(|(x, a)| (new(a), x.1.clone())).collect();
    let mut second = run_work(win, &Job::Rename(moved));
    // Taken back in one go, from the last name to the first.
    let old = |p: &String| all.iter().zip(&aside).find(|(_, a)| new(a).eq_ignore_ascii_case(p)).map(|(x, _)| x.0.clone());
    for s in &mut second.undo {
        if let Step::Back { was, .. } = s {
            if let Some(o) = old(was) {
                *was = o;
            }
        }
    }
    second.failed = second.failed.or(first.failed);
    second
}
fn run_work(win: isize, job: &Job) -> Done {
    work(win, job).unwrap_or_else(|e| Done::bad(why(&e)))
}

fn undo(win: isize, steps: Vec<Step>) -> Done {
    let mut d = Done::default();
    let (mut names, mut made, mut binned) = (vec![], vec![], vec![]);
    // Several moves to the same place go together, so that Windows asks once.
    let mut moves: Vec<(String, Vec<(String, String)>)> = vec![];
    for s in steps {
        match s {
            Step::Back { now, was } => {
                let (a, b) = (files::parent(&now).unwrap_or(""), files::parent(&was).unwrap_or(""));
                if a.eq_ignore_ascii_case(b) {
                    names.push((now, files::name(&was).to_string()));
                } else {
                    match moves.iter_mut().find(|m| m.0 == b) {
                        Some(m) => m.1.push((now, was)),
                        None => moves.push((b.to_string(), vec![(now, was)])),
                    }
                }
            }
            Step::Made(p) => made.push(p),
            Step::Binned(kept, was) => binned.push((kept, was)),
        }
    }
    if !binned.is_empty() {
        if let Err(e) = restore(win, &binned) {
            d.failed = Some(why(&e));
        }
        d.made.extend(binned.into_iter().map(|b| b.1));
        if d.failed.is_none() && !d.made.iter().any(|p| disk::exists(p)) {
            d.failed = Some("It is no longer in the recycle bin.".into());
        }
    }
    let mut take = |x: Done| {
        d.made.extend(x.made);
        if let Some(f) = x.failed {
            d.failed = Some(f);
        }
    };
    if !names.is_empty() {
        take(rename(win, names));
    }
    for (to, all) in moves {
        take(run_work(win, &Job::Move(all.iter().map(|m| m.0.clone()).collect(), to.clone())));
        // On the way there it may have got another name.
        let back: Vec<(String, String)> =
            all.iter().filter(|(now, was)| files::name(now) != files::name(was)).map(|(now, was)| (files::join(&to, files::name(now)), files::name(was).to_string())).collect();
        if !back.is_empty() {
            take(rename(win, back));
        }
    }
    if !made.is_empty() {
        take(run_work(win, &Job::Bin(made)));
    }
    d.made.retain(|p| disk::exists(p));
    d
}
/// Out of the recycle bin again, the way its own menu does it.
fn restore(win: isize, all: &[(String, String)]) -> Result<()> {
    unsafe {
        // Only the bin itself knows where its files came from.
        let bin: IShellItem = SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        let inside: IEnumShellItems = bin.BindToHandler(None, &BHID_EnumItems)?;
        let mut left = all.len();
        let mut one = [None];
        while left > 0 && inside.Next(&mut one, None).is_ok() {
            let Some(i) = one[0].take() else { break };
            let Ok(kept) = i.GetDisplayName(SIGDN_FILESYSPATH).map(take) else { continue };
            if !all.iter().any(|(k, _)| k.eq_ignore_ascii_case(&kept)) {
                continue;
            }
            left -= 1;
            let m: IContextMenu = i.BindToHandler(None, &BHID_SFUIObject)?;
            let h = CreatePopupMenu()?;
            let r = m.QueryContextMenu(h, 0, 1, 0x7fff, CMF_NORMAL).ok().and_then(|()| {
                let quiet = if cfg!(test) { SEE_MASK_FLAG_NO_UI } else { 0 };
                m.InvokeCommand(&CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    fMask: SEE_MASK_NOASYNC | quiet,
                    hwnd: hwnd(win),
                    lpVerb: s!("undelete"),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                })
            });
            let _ = DestroyMenu(h);
            r?;
        }
        Ok(())
    }
}

fn made(to: String, failed: Option<String>) -> Done {
    Done { undo: vec![Step::Made(to.clone())], made: vec![to], failed }
}
fn oops(e: std::io::Error) -> Done {
    let s = e.to_string();
    // What Windows says ends with a number nobody needs.
    Done::bad(if s == zip::STOPPED { "" } else { s.split(" (os error").next().unwrap_or_default() })
}
fn few(names: &[String]) -> String {
    let more = if names.len() > 3 { format!(" and {} more", names.len() - 3) } else { String::new() };
    format!("{}{more}", names[..names.len().min(3)].iter().map(|n| format!("“{}”", files::name(n.trim_end_matches('/').rsplit('/').next().unwrap_or(n)))).collect::<Vec<_>>().join(", "))
}
fn pack(all: &[String], to: &str, p: &Progress) -> Done {
    match zip::pack(all, to, p) {
        Ok(missing) => made(to.into(), (!missing.is_empty()).then(|| format!("{} could not be read and {} not in the archive.", few(&missing), if missing.len() == 1 { "is" } else { "are" }))),
        Err(e) => oops(e),
    }
}
fn unpack(file: &str, dir: &str, p: &Progress) -> Done {
    if files::split(file).1.eq_ignore_ascii_case(".zip") {
        return match zip::unpack(file, dir, p) {
            Ok(u) => {
                let names: Vec<String> = u.left.iter().map(|l| l.0.clone()).collect();
                made(u.to, (!names.is_empty()).then(|| format!("{} stayed in the archive: {}.", few(&names), u.left[0].1)))
            }
            Err(e) => oops(e),
        };
    }
    let name = files::split(files::name(file)).0;
    let name = name.strip_suffix(".tar").unwrap_or(name);
    let to = files::join(dir, &files::free(name, true, |n| disk::exists(&files::join(dir, n))));
    if let Err(e) = std::fs::create_dir(&to) {
        return oops(e);
    }
    let failed = tar(file, &to);
    // Whatever came out of it stays, but nothing at all is no success.
    if std::fs::remove_dir(&to).is_ok() {
        return Done::bad(failed.unwrap_or("There is nothing in this archive.".into()));
    }
    if let Some(z) = zip::zone(file) {
        mark(&to, &z);
    }
    made(to, failed)
}
fn mark(dir: &str, z: &[u8]) {
    for e in disk::list(dir).unwrap_or_default() {
        let p = files::join(dir, &e.name);
        if !e.dir {
            zip::mark(&disk::long(&p), Some(z));
        } else if !e.link {
            mark(&p, z);
        }
    }
}
/// For the other kinds there is a program in Windows. It is not used for zip files: names with
/// letters from other alphabets make it skip a file or fall over.
fn tar(file: &str, to: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    // It can't open an archive with such a name either, so that gets a plain one for the time.
    let name = format!("~{}{}", std::process::id(), files::split(file).1);
    let plain = files::join(to, &name);
    let aside = !file.is_ascii() && (std::fs::hard_link(file, &plain).is_ok() || std::fs::copy(file, &plain).is_ok());
    let o = std::process::Command::new(format!(r"{sys}\System32\tar.exe")).args(["-x", "-f", if aside { &name } else { file }]).current_dir(to).creation_flags(NO_WINDOW).output();
    if aside {
        let _ = std::fs::remove_file(&plain);
    }
    match o {
        Ok(o) if o.status.success() => None,
        Ok(o) => Some(match String::from_utf8_lossy(&o.stderr).lines().next() {
            Some(l) => format!("Not everything could be unpacked: {}", l.trim_start_matches("tar.exe: ")),
            None => "Windows could not unpack this archive.".into(),
        }),
        Err(e) => Some(e.to_string()),
    }
}
/// Can it be unpacked here?
pub fn is_archive(name: &str) -> bool {
    matches!(files::split(name).1.to_lowercase().as_str(), ".zip" | ".7z" | ".rar" | ".tar" | ".gz" | ".tgz" | ".bz2" | ".xz" | ".zst" | ".cab")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(win: isize, job: Job) -> Done {
        super::run(win, job, &Progress::default())
    }
    /// Every test has a folder of its own, and it is the only place they touch.
    struct Dir(String);
    impl Dir {
        fn new(name: &str) -> Dir {
            let _ = unsafe { OleInitialize(None) };
            let d = std::env::temp_dir().canonicalize().unwrap().join(format!("smooth-ops-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(d.join("to")).unwrap();
            Dir(d.to_string_lossy().trim_start_matches(r"\\?\").to_string())
        }
        fn p(&self, s: &str) -> String {
            files::join(&self.0, s)
        }
        fn put(&self, s: &str, text: &str) -> String {
            std::fs::write(self.p(s), text).unwrap();
            self.p(s)
        }
        fn read(&self, s: &str) -> String {
            std::fs::read_to_string(self.p(s)).unwrap_or_else(|_| "-".into())
        }
        fn names(&self, s: &str) -> Vec<String> {
            let mut v: Vec<String> = disk::list(&self.p(s)).unwrap().into_iter().map(|e| e.name.into()).collect();
            v.sort();
            v
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    /// Everything below a folder: path, attributes, when it was written, what is in it.
    fn below(root: &str) -> Vec<(String, u32, u64, Vec<u8>)> {
        use std::os::windows::fs::MetadataExt;
        let (mut v, mut open) = (vec![], vec![root.to_string()]);
        while let Some(d) = open.pop() {
            let m = std::fs::metadata(disk::long(&d)).unwrap();
            v.push((d[root.len()..].to_string(), m.file_attributes(), m.last_write_time(), if m.is_dir() { vec![] } else { std::fs::read(disk::long(&d)).unwrap() }));
            if m.is_dir() {
                open.extend(std::fs::read_dir(disk::long(&d)).unwrap().map(|e| files::join(&d, e.unwrap().file_name().to_str().unwrap())));
            }
        }
        v.sort();
        v
    }
    fn many(d: &Dir, name: &str, n: usize) -> String {
        std::fs::create_dir_all(d.p(name)).unwrap();
        (0..n).for_each(|i| drop(d.put(&format!(r"{name}\{i}.txt"), &format!("number {i}"))));
        d.p(name)
    }
    #[test]
    fn many_files_are_copied_the_way_windows_does_it() {
        let d = Dir::new("many");
        let a = many(&d, "a", 60);
        let deep = format!(r"{a}\{0}\{0}\{0}", format!("a long name for a folder that has only one purpose, to be long {}", "x".repeat(40)));
        std::fs::create_dir_all(disk::long(&deep)).unwrap();
        std::fs::write(disk::long(&files::join(&deep, "Größe 漢字 😀.txt")), "deep").unwrap();
        assert!(deep.len() > 260);
        std::fs::create_dir_all(d.p(r"a\empty\in it")).unwrap();
        d.put(r"a\nothing.txt", "");
        d.put(r"a\from the web.txt:Zone.Identifier", "[ZoneTransfer]\r\nZoneId=3\r\n");
        std::fs::write(d.p(r"a\large.bin"), vec![7u8; 9 << 20]).unwrap();
        let set = |p: &str, a| unsafe { SetFileAttributesW(&HSTRING::from(d.p(p)), a).unwrap() };
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "(Get-Item '{0}').LastWriteTime='2001-02-03 04:05:06'; (Get-Item '{0}\\empty').LastWriteTime='2002-02-03 04:05:06'; (Get-Item '{0}\\1.txt').LastWriteTime='2003-02-03 04:05:06'",
                    a
                ),
            ])
            .status()
            .unwrap();
        set(r"a\2.txt", FILE_ATTRIBUTE_HIDDEN);
        set(r"a\3.txt", FILE_ATTRIBUTE_READONLY);
        set(r"a\empty", FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM);
        let was = below(&a);
        std::fs::create_dir(d.p("windows")).unwrap();
        work(0, &Job::Copy(vec![a.clone()], d.p("windows"))).unwrap();
        let p = Progress::default();
        let r = super::run(0, Job::Copy(vec![a.clone()], d.p("to")), &p);
        assert_eq!((r.failed.clone(), r.made.clone(), r.undo.clone()), (None, vec![d.p(r"to\a")], vec![Step::Made(d.p(r"to\a"))]));
        assert_eq!(p.part(), 1.0, "not copied by ourselves");
        let (ours, theirs) = (below(&d.p(r"to\a")), below(&d.p(r"windows\a")));
        for (o, t) in ours.iter().zip(&theirs) {
            let dir = o.1 & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
            assert_eq!((&o.0, o.1, o.3.len()), (&t.0, t.1, t.3.len()), "ours, that of Windows");
            // Folders are as new as the copy, in both.
            assert!(o.2 == t.2 || dir && o.2.abs_diff(t.2) < 600_000_000, "{o:?} {t:?}");
            assert_eq!(o.3, t.3);
        }
        assert_eq!(ours.len(), theirs.len());
        assert_eq!(was, below(&a));
        assert!(d.read(r"to\a\from the web.txt:Zone.Identifier").contains("ZoneId=3"));
        [r"a\3.txt", r"to\a\3.txt", r"windows\a\3.txt"].iter().for_each(|f| set(f, FILE_ATTRIBUTE_NORMAL));
    }
    #[test]
    fn what_is_out_of_the_ordinary_is_left_to_windows() {
        let d = Dir::new("odd");
        let p = Progress::default();
        let a = many(&d, "a", 40);
        assert!(copy::plan(std::slice::from_ref(&a), &d.p("to"), &p).is_some());
        // Few files, itself, a folder in itself, one that is there, twice the same name.
        assert!(copy::plan(&[many(&d, "few", 5)], &d.p("to"), &p).is_none());
        assert!(copy::plan(std::slice::from_ref(&a), &d.0, &p).is_none());
        std::fs::create_dir_all(d.p(r"a\in")).unwrap();
        assert!(copy::plan(&[a.to_uppercase()], &d.p(r"a\in"), &p).is_none());
        std::fs::create_dir_all(d.p(r"b\a")).unwrap();
        assert!(copy::plan(std::slice::from_ref(&a), &d.p("b"), &p).is_none());
        assert!(copy::plan(&[a.clone(), many(&d, r"few\a", 40)], &d.p("to"), &p).is_none());
        // A link in it.
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J", &d.p(r"a\link"), &d.p("few")]).stdout(std::process::Stdio::null()).status().unwrap().success());
        assert!(copy::plan(std::slice::from_ref(&a), &d.p("to"), &p).is_none());
        std::fs::remove_dir(d.p(r"a\link")).unwrap();
        // Stopped before it began.
        p.stop.store(true, SeqCst);
        assert_eq!(super::run(0, Job::Copy(vec![a], d.p("to")), &p), Done::default());
        assert!(d.names("to").is_empty());
    }
    #[test]
    fn a_file_in_use_does_not_stop_the_others() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = Dir::new("busy");
        let a = many(&d, "a", 50);
        let busy = std::fs::OpenOptions::new().read(true).share_mode(0).open(d.p(r"a\7.txt")).unwrap();
        let r = run(0, Job::Copy(vec![a.clone()], d.p("to")));
        assert_eq!(d.names(r"to\a").len(), 49);
        assert_eq!(r.made, [d.p(r"to\a")]);
        drop(busy);
        // One that appears while it is copied is not written over.
        std::fs::remove_dir_all(d.p(r"to\a")).unwrap();
        let plan = copy::plan(&[a], &d.p("to"), &Progress::default()).unwrap();
        std::fs::create_dir_all(d.p(r"to\a")).unwrap();
        d.put(r"to\a\7.txt", "of somebody else");
        let c = copy::run(plan, &Progress::default());
        assert_eq!((c.made.len(), c.left), (0, vec![(d.p("a"), d.p("to"))]));
        assert_eq!((d.names(r"to\a").len(), d.read(r"to\a\7.txt")), (1, "of somebody else".into()));
    }
    #[test]
    fn copies_and_moves_can_be_taken_back() {
        let d = Dir::new("move");
        let (a, b) = (d.put("a.txt", "a"), d.put("b.txt", "b"));
        let r = run(0, Job::Move(vec![a.clone(), b.clone()], d.p("to")));
        assert_eq!((r.failed, d.names("to")), (None, vec!["a.txt".to_string(), "b.txt".into()]));
        assert_eq!(r.made, [d.p(r"to\a.txt"), d.p(r"to\b.txt")]);
        let r = run(0, Job::Undo(r.undo));
        assert_eq!((r.failed, d.names("to").len(), d.read("a.txt"), d.read("b.txt")), (None, 0, "a".into(), "b".into()));
        let r = run(0, Job::Copy(vec![a.clone()], d.0.clone()));
        assert_eq!(r.made.len(), 1, "a copy beside the original");
        assert!(r.made[0] != a && std::fs::read_to_string(&r.made[0]).unwrap() == "a", "{:?}", r.made);
        let _ = std::fs::remove_file(&r.made[0]);
        assert_eq!(run(0, Job::Move(vec![a], d.0.clone())), Done::default(), "to where it already is");
    }
    #[test]
    fn what_was_there_before_stays_when_taken_back() {
        let d = Dir::new("over");
        let a = d.put("a.txt", "new");
        d.put(r"to\a.txt", "old");
        let r = run(0, Job::Copy(vec![a], d.p("to")));
        assert_eq!(r.undo, [], "the old one is gone, so there is no way back");
        assert_eq!(d.names("to"), ["a.txt"]);
    }
    #[test]
    fn the_bin_gives_back() {
        let d = Dir::new("bin");
        let a = d.put("precious.txt", "a");
        let r = run(0, Job::Bin(vec![a.clone()]));
        assert_eq!((r.failed, disk::exists(&a), r.undo.len()), (None, false, 1));
        let r = run(0, Job::Undo(r.undo));
        assert_eq!((r.failed, r.made, d.read("precious.txt")), (None, vec![a.clone()], "a".into()));
        let r = run(0, Job::Erase(vec![a.clone()]));
        assert_eq!((r.failed, r.undo.len(), disk::exists(&a)), (None, 0, false));
    }
    #[test]
    fn names_can_be_swapped() {
        let d = Dir::new("names");
        let (a, b, c) = (d.put("a.txt", "a"), d.put("b.txt", "b"), d.put("c.txt", "c"));
        let r = run(0, Job::Rename(vec![(a.clone(), "b.txt".into()), (b, "a.txt".into()), (c, "x.txt".into())]));
        assert_eq!((r.failed, d.read("a.txt"), d.read("b.txt"), d.read("x.txt")), (None, "b".into(), "a".into(), "c".into()));
        let r = run(0, Job::Undo(r.undo));
        assert_eq!((r.failed, d.read("a.txt"), d.read("b.txt"), d.read("c.txt")), (None, "a".into(), "b".into(), "c".into()));
        let r = run(0, Job::Rename(vec![(a, "A.txt".into())]));
        assert_eq!((r.failed, d.names("")), (None, vec!["A.txt".to_string(), "b.txt".into(), "c.txt".into(), "to".into()]));
    }
    #[test]
    fn new_things() {
        let d = Dir::new("new");
        let r = run(0, Job::Folder(d.0.clone(), "New folder".into()));
        assert_eq!((r.failed, r.made), (None, vec![d.p("New folder")]));
        let r = run(0, Job::File(d.0.clone(), "note.txt".into()));
        assert_eq!((r.failed, d.read("note.txt")), (None, String::new()));
        assert!(run(0, Job::Folder(d.p("nowhere"), "x".into())).failed.is_some());
        assert!(run(0, Job::Copy(vec![d.p("ghost.txt")], d.p("to"))).failed.is_some());
    }
    #[test]
    fn archives_there_and_back() {
        let d = Dir::new("zip");
        let (a, b) = (d.put("-a ü日本.txt", "a"), d.put("@b.txt", "b"));
        std::fs::create_dir(d.p("in")).unwrap();
        d.put(r"in\c.txt", "c");
        let r = run(0, Job::Zip(vec![a, b, d.p("in")], d.p("x.zip")));
        assert_eq!((r.failed, r.made), (None, vec![d.p("x.zip")]));
        let r = run(0, Job::Unzip(d.p("x.zip"), d.0.clone()));
        assert_eq!((r.failed, r.made, r.undo.len()), (None, vec![d.p("x")], 1));
        assert_eq!((d.read(r"x\-a ü日本.txt"), d.read(r"x\@b.txt"), d.read(r"x\in\c.txt")), ("a".into(), "b".into(), "c".into()));
        assert!(run(0, Job::Zip(vec![d.p("in")], d.p("x.zip"))).failed.is_some(), "never over another");
        // The same with the program for the other kinds.
        let tar = std::process::Command::new(r"C:\Windows\System32\tar.exe").args(["-czf", "t.tgz", "in"]).current_dir(&d.0).status().unwrap();
        assert!(tar.success() && std::fs::rename(d.p("t.tgz"), d.p("日.tgz")).is_ok());
        std::fs::write(d.p("日.tgz:Zone.Identifier"), "[ZoneTransfer]").unwrap();
        let r = run(0, Job::Unzip(d.p("日.tgz"), d.0.clone()));
        assert_eq!((r.failed, d.read(r"日\in\c.txt"), d.names("日")), (None, "c".into(), vec!["in".to_string()]));
        assert!(zip::zone(&d.p(r"日\in\c.txt")).is_some());
        d.put("broken.zip", "no");
        d.put("broken.7z", "no");
        for n in ["broken.zip", "broken.7z"] {
            assert!(run(0, Job::Unzip(d.p(n), d.0.clone())).failed.is_some_and(|f| !f.is_empty()) && !disk::exists(&d.p("broken")));
        }
        assert!(is_archive("a.ZIP") && !is_archive("a.txt"));
        assert_eq!(few(&["a/b/c.txt".into(), "d/".into()]), "“c.txt”, “d”");
    }
}
