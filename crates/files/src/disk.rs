//! Reading the disk: what is in a folder, what changes there, how much is in it, and where something is.
use smooth_core::files::{self, Filter};
use smooth_platform::util::{hwnd, text, thread};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::Debug::*;
use windows::Win32::System::Threading::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: Box<str>,
    /// What it is sorted by.
    pub key: Box<[u8]>,
    pub dir: bool,
    pub hidden: bool,
    /// Leads somewhere else, or lies in a cloud.
    pub link: bool,
    pub size: u64,
    /// When it was last written, in 100 ns since 1601.
    pub time: u64,
    /// Only for what a search has found: the folder it is in, from where the search began.
    pub sub: Option<Arc<str>>,
}
impl Entry {
    pub fn ending(&self) -> &str {
        if self.dir {
            ""
        } else {
            files::split(&self.name).1
        }
    }
    /// Seconds since 1970, UTC.
    pub fn secs(&self) -> i64 {
        (self.time / 10_000_000) as i64 - 11_644_473_600
    }
}

/// Longer paths than 260 characters need to be asked for.
pub fn long(path: &str) -> String {
    if path.len() < 240 || path.starts_with(r"\\?\") {
        path.into()
    } else if let Some(net) = path.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{net}")
    } else {
        format!(r"\\?\{path}")
    }
}
/// Go through a folder. `f` says whether to go on.
fn each(path: &str, mut f: impl FnMut(&WIN32_FIND_DATAW) -> bool) -> Result<()> {
    unsafe {
        let mut d = WIN32_FIND_DATAW::default();
        let what = HSTRING::from(files::join(&long(path), "*"));
        // Without the short names and in large helpings it is about twice as quick.
        let h = match FindFirstFileExW(&what, FindExInfoBasic, &mut d as *mut _ as _, FindExSearchNameMatch, None, FIND_FIRST_EX_LARGE_FETCH) {
            Ok(h) => h,
            // An empty drive has not even `.` in it.
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(()),
            Err(e) => return Err(e),
        };
        loop {
            let dot = d.cFileName[0] == b'.' as u16 && (d.cFileName[1] == 0 || d.cFileName[1] == b'.' as u16 && d.cFileName[2] == 0);
            if !dot && !f(&d) || FindNextFileW(h, &mut d).is_err() {
                break;
            }
        }
        let _ = FindClose(h);
        Ok(())
    }
}
fn size(d: &WIN32_FIND_DATAW) -> u64 {
    (d.nFileSizeHigh as u64) << 32 | d.nFileSizeLow as u64
}
fn has(d: &WIN32_FIND_DATAW, a: FILE_FLAGS_AND_ATTRIBUTES) -> bool {
    d.dwFileAttributes & a.0 != 0
}
fn entry(d: &WIN32_FIND_DATAW, sub: Option<Arc<str>>) -> Entry {
    let name = text(&d.cFileName);
    let t = d.ftLastWriteTime;
    Entry {
        key: files::key(&name).into(),
        dir: has(d, FILE_ATTRIBUTE_DIRECTORY),
        hidden: has(d, FILE_ATTRIBUTE_HIDDEN),
        link: has(d, FILE_ATTRIBUTE_REPARSE_POINT) && !has(d, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS),
        size: size(d),
        time: (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64,
        name: name.into(),
        sub,
    }
}
/// Everything in a folder, or why that cannot be told.
pub fn list(path: &str) -> std::result::Result<Vec<Entry>, String> {
    quiet();
    let mut v = vec![];
    each(path, |d| {
        v.push(entry(d, None));
        true
    })
    .map(|_| v)
    .map_err(|e| match WIN32_ERROR::from_error(&e) {
        Some(ERROR_ACCESS_DENIED) => "Windows doesn't let you look in here.".into(),
        Some(ERROR_PATH_NOT_FOUND | ERROR_FILE_NOT_FOUND | ERROR_DIRECTORY | ERROR_INVALID_NAME) => "This folder isn't there any more.".into(),
        Some(ERROR_NOT_READY) => "There is nothing in this drive.".into(),
        Some(ERROR_BAD_NETPATH | ERROR_BAD_NET_NAME | ERROR_NETWORK_UNREACHABLE) => "This place in the network can't be reached.".into(),
        _ => e.message().trim().to_string(),
    })
}
/// The folders in a folder, by name.
pub fn folders(path: &str, hidden: bool) -> Vec<String> {
    let mut v: Vec<Entry> = list(path).unwrap_or_default().into_iter().filter(|e| e.dir && (hidden || !e.hidden)).collect();
    v.sort_by(|a, b| a.key.cmp(&b.key));
    v.into_iter().map(|e| e.name.into()).collect()
}
/// No box from Windows about a drive with nothing in it.
fn quiet() {
    unsafe {
        let _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS, None);
    }
}
pub fn is_dir(path: &str) -> bool {
    std::path::Path::new(&long(path)).is_dir()
}
pub fn exists(path: &str) -> bool {
    std::fs::symlink_metadata(long(path)).is_ok()
}

/// Ends whatever it was given to, once it is dropped.
#[derive(Default)]
pub struct Stop(Arc<AtomicBool>);
impl Stop {
    pub fn flag(&self) -> Arc<AtomicBool> {
        self.0.clone()
    }
}
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, SeqCst);
    }
}

/// Folders still to be looked at, shared by several threads.
struct Todo<T> {
    state: Mutex<(Vec<T>, usize)>,
    more: Condvar,
}
/// Go through a tree with several threads: `f` looks at one folder and gives the ones in it.
/// Returns when all is done or `stop` is set.
fn walk<T: Send + 'static>(first: T, threads: usize, stop: &Arc<AtomicBool>, f: impl Fn(T) -> Vec<T> + Send + Sync + 'static) {
    let todo = Arc::new(Todo { state: Mutex::new((vec![first], 0)), more: Condvar::new() });
    let f = Arc::new(f);
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    for _ in 0..threads {
        let (todo, f, stop, tx) = (todo.clone(), f.clone(), stop.clone(), tx.clone());
        thread("walk", move || {
            quiet();
            let _tx = tx;
            loop {
                let next = {
                    let mut s = todo.state.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if stop.load(SeqCst) || s.0.is_empty() && s.1 == 0 {
                            todo.more.notify_all();
                            return;
                        }
                        if let Some(d) = s.0.pop() {
                            s.1 += 1;
                            break d;
                        }
                        s = todo.more.wait_timeout(s, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
                    }
                };
                let found = f(next);
                let mut s = todo.state.lock().unwrap_or_else(|e| e.into_inner());
                s.0.extend(found);
                s.1 -= 1;
                todo.more.notify_all();
            }
        });
    }
    drop(tx);
    // Ends with an error once the last thread has let go.
    let _ = rx.recv();
}
fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8)
}

/// More than this nobody reads.
pub const MOST: usize = 20_000;
/// Look for names in a folder and all below it. `tell` gets what was found, bit by bit, and at last `true`.
pub fn search(root: String, f: Filter, hidden: bool, stop: Arc<AtomicBool>, tell: impl Fn(Vec<Entry>, bool) + Send + Sync + 'static) {
    thread("search", move || {
        let tell = Arc::new(tell);
        let bag = Arc::new(Mutex::new((Vec::<Entry>::new(), Instant::now(), 0usize)));
        let (b, t, s) = (bag.clone(), tell.clone(), stop.clone());
        walk(String::new(), threads(), &stop, move |sub| {
            let here: Option<Arc<str>> = Some(sub.as_str().into());
            let dir = if sub.is_empty() { root.clone() } else { files::join(&root, &sub) };
            let (mut found, mut deeper) = (vec![], vec![]);
            let _ = each(&dir, |d| {
                let hide = has(d, FILE_ATTRIBUTE_HIDDEN);
                if hide && !hidden {
                    return true;
                }
                let name = text(&d.cFileName);
                if has(d, FILE_ATTRIBUTE_DIRECTORY) && !has(d, FILE_ATTRIBUTE_REPARSE_POINT) {
                    deeper.push(if sub.is_empty() { name.clone() } else { files::join(&sub, &name) });
                }
                if f.takes(&name) {
                    found.push(entry(d, here.clone()));
                }
                !s.load(SeqCst)
            });
            let mut b = b.lock().unwrap_or_else(|e| e.into_inner());
            b.2 += found.len();
            b.0.extend(found);
            if b.2 >= MOST {
                s.store(true, SeqCst);
            }
            if !b.0.is_empty() && b.1.elapsed() > Duration::from_millis(90) {
                b.1 = Instant::now();
                let v = std::mem::take(&mut b.0);
                drop(b);
                t(v, false);
            }
            deeper
        });
        let v = std::mem::take(&mut bag.lock().unwrap_or_else(|e| e.into_inner()).0);
        tell(v, true);
    });
}

/// How much is in a folder: bytes, files, folders. `None` if it was stopped.
pub fn weigh(path: &str, stop: &Arc<AtomicBool>) -> Option<(u64, u64, u64)> {
    let sum: Arc<[AtomicU64; 3]> = Default::default();
    let s = sum.clone();
    let halt = stop.clone();
    walk(path.to_string(), threads() / 2, stop, move |dir| {
        let mut deeper = vec![];
        let _ = each(&dir, |d| {
            if has(d, FILE_ATTRIBUTE_DIRECTORY) {
                s[2].fetch_add(1, SeqCst);
                if !has(d, FILE_ATTRIBUTE_REPARSE_POINT) {
                    deeper.push(files::join(&dir, &text(&d.cFileName)));
                }
            } else {
                s[0].fetch_add(size(d), SeqCst);
                s[1].fetch_add(1, SeqCst);
            }
            !halt.load(SeqCst)
        });
        deeper
    });
    let n = |i: usize| sum[i].load(SeqCst);
    (!stop.load(SeqCst)).then(|| (n(0), n(1), n(2)))
}

/// Tells of changes in a folder until it is dropped.
pub struct Watch(HANDLE);
unsafe impl Send for Watch {}
impl Watch {
    pub fn new(path: &str, tell: impl Fn() + Send + 'static) -> Option<Watch> {
        unsafe {
            let end = CreateEventW(None, true, false, None).ok()?;
            let mut twin = HANDLE::default();
            let me = GetCurrentProcess();
            if DuplicateHandle(me, end, me, &mut twin, 0, false, DUPLICATE_SAME_ACCESS).is_err() {
                let _ = CloseHandle(end);
                return None;
            }
            let (path, twin) = (long(path), twin.0 as isize);
            thread("watch", move || {
                let twin = HANDLE(twin as _);
                let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_ATTRIBUTES;
                if let Ok(h) = FindFirstChangeNotificationW(&HSTRING::from(path), false, what) {
                    let mut told = Instant::now() - Duration::from_secs(1);
                    while WaitForMultipleObjects(&[h, twin], false, INFINITE) == WAIT_OBJECT_0 {
                        // The first change shows at once, a storm of them twice a second.
                        let rest = if told.elapsed() > Duration::from_millis(600) { 40 } else { 450 };
                        if WaitForSingleObject(twin, rest) == WAIT_OBJECT_0 || FindNextChangeNotification(h).is_err() {
                            break;
                        }
                        told = Instant::now();
                        tell();
                    }
                    let _ = FindCloseChangeNotification(h);
                }
                let _ = CloseHandle(twin);
            });
            Some(Watch(end))
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub path: String,
    pub name: String,
    pub kind: DriveKind,
    pub free: u64,
    pub total: u64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Disc,
}
/// The drives there are. One in the network may take its time, so not on the window's thread.
pub fn drives() -> Vec<Drive> {
    quiet();
    let all = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| all & (1 << i) != 0)
        .filter_map(|i| unsafe {
            let letter = (b'A' + i) as char;
            let path = format!("{letter}:\\");
            let w = HSTRING::from(&path);
            let kind = match GetDriveTypeW(&w) {
                2 => DriveKind::Removable,
                4 => DriveKind::Network,
                5 => DriveKind::Disc,
                3 | 6 => DriveKind::Fixed,
                _ => return None,
            };
            let mut b = [0u16; 261];
            let _ = GetVolumeInformationW(&w, Some(&mut b), None, None, None, None);
            let (mut free, mut total) = (0, 0);
            let _ = GetDiskFreeSpaceExW(&w, Some(&mut free), Some(&mut total), None);
            if total == 0 && kind != DriveKind::Fixed {
                // A card reader without a card.
                return None;
            }
            let label = text(&b);
            let label = match (label.is_empty(), kind) {
                (false, _) => label,
                (true, DriveKind::Fixed) => "Local disk".into(),
                (true, DriveKind::Network) => "Network drive".into(),
                (true, DriveKind::Disc) => "Disc".into(),
                (true, DriveKind::Removable) => "USB drive".into(),
            };
            Some(Drive { path, name: format!("{label} ({letter}:)"), kind, free, total })
        })
        .collect()
}
/// How much room is left where a folder is.
pub fn room(path: &str) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(files::join(path, "")), Some(&mut free), Some(&mut total), None) }.ok()?;
    Some((free, total))
}

/// What Windows calls files with this ending.
pub fn kind(ending: &str, dir: bool, known: &mut HashMap<String, String>) -> String {
    use windows::Win32::UI::Shell::*;
    let key = if dir { "\\".to_string() } else { ending.to_lowercase() };
    if let Some(k) = known.get(&key) {
        return k.clone();
    }
    let mut i = SHFILEINFOW::default();
    let what = if dir { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    unsafe { SHGetFileInfoW(&HSTRING::from(format!("x{ending}")), what, Some(&mut i), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
    let s = text(&i.szTypeName);
    known.insert(key, s.clone());
    s
}

/// The file is only in the cloud: looking into it would fetch it.
pub fn away(path: &str) -> bool {
    use windows::Win32::Storage::FileSystem::*;
    let a = unsafe { GetFileAttributesW(&HSTRING::from(long(path))) };
    a != INVALID_FILE_ATTRIBUTES && a & (FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0) != 0
}
/// What there is to say about a file besides its size and date, such as the length of a song.
pub fn facts(path: &str) -> Vec<(&'static str, String)> {
    use windows::Win32::Storage::EnhancedStorage::*;
    use windows::Win32::UI::Shell::PropertiesSystem::*;
    let wanted = [
        ("Dimensions", PKEY_Image_Dimensions),
        ("Length", PKEY_Media_Duration),
        ("Artist", PKEY_Music_Artist),
        ("Album", PKEY_Music_AlbumTitle),
        ("Title", PKEY_Title),
        ("Pages", PKEY_Document_PageCount),
        ("Taken", PKEY_Photo_DateTaken),
        ("Camera", PKEY_Photo_CameraModel),
        ("Version", PKEY_FileVersion),
        ("Company", PKEY_Company),
        ("Leads to", PKEY_Link_TargetParsingPath),
    ];
    unsafe {
        let Ok(s) = SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(&HSTRING::from(path), None, GPS_BESTEFFORT) else { return vec![] };
        wanted
            .into_iter()
            .filter_map(|(label, k)| {
                let v = s.GetValue(&k).ok()?;
                if v.is_empty() {
                    return None;
                }
                let t = smooth_platform::util::take(PSFormatForDisplayAlloc(&k, &v, PDFF_DEFAULT).ok()?);
                // Windows wraps some numbers in signs that say which way to read.
                let t: String = t.chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}')).collect();
                (!t.trim().is_empty()).then_some((label, t))
            })
            .collect()
    }
}
/// The beginning of a text file, in lines; `None` if it is not text.
pub fn peek(path: &str) -> Option<Vec<String>> {
    use std::io::Read;
    let mut b = vec![];
    std::fs::File::open(long(path)).ok()?.take(48 << 10).read_to_end(&mut b).ok()?;
    lines(&b)
}
fn lines(b: &[u8]) -> Option<Vec<String>> {
    let wide = |big: bool| b[2..].as_chunks::<2>().0.iter().map(|c| if big { u16::from_be_bytes(*c) } else { u16::from_le_bytes(*c) }).collect::<Vec<_>>();
    let s = match b {
        [0xff, 0xfe, ..] => String::from_utf16_lossy(&wide(false)),
        [0xfe, 0xff, ..] => String::from_utf16_lossy(&wide(true)),
        _ if b.contains(&0) => return None,
        _ => {
            let s = String::from_utf8_lossy(b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(b)).into_owned();
            // Some old letters are fine, nothing but strange ones is not. The last may be cut in half.
            if s.matches('\u{fffd}').count() > 3 + s.len() / 20 {
                return None;
            }
            s
        }
    };
    if s.chars().take(2000).filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{1b}' | '\u{c}')).count() > 4 {
        return None;
    }
    Some(s.lines().take(400).map(|l| l.replace('\t', "    ").chars().take(400).collect()).collect())
}

/// Open a file the way a double click does.
pub fn open(win: isize, path: &str) -> bool {
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let dir = HSTRING::from(files::parent(path).unwrap_or(path));
    let file = HSTRING::from(path);
    // A box with the reason comes from Windows.
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        hwnd: hwnd(win),
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut i) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dir(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("smooth-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().into_owned()
    }
    fn put(d: &str, name: &str, n: usize) {
        let p = std::path::Path::new(d).join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![b'x'; n]).unwrap();
    }
    #[test]
    fn a_folder_is_read() {
        let d = dir("list");
        put(&d, "b.txt", 5);
        put(&d, r"sub\deep\c.txt", 7);
        put(&d, r"sub\cat.txt", 1);
        let mut v = list(&d).unwrap();
        v.sort_by(|a, b| a.key.cmp(&b.key));
        assert_eq!(v.iter().map(|e| (&*e.name, e.dir, e.size)).collect::<Vec<_>>(), [("b.txt", false, 5), ("sub", true, 0)]);
        assert!((v[0].secs() - smooth_platform::util::now()).abs() < 60);
        assert_eq!(folders(&d, false), ["sub"]);
        assert_eq!(weigh(&d, &Default::default()), Some((13, 3, 2)));
        assert_eq!(list(&files::join(&d, "nothing")).unwrap_err(), "This folder isn't there any more.");
        assert_eq!(list(&files::join(&d, r"sub\deep")).unwrap().len(), 1);
        let (tx, rx) = std::sync::mpsc::channel();
        search(d.clone(), Filter::new("c*.txt"), false, Default::default(), move |v, end| tx.send((v, end)).unwrap());
        let mut found = vec![];
        loop {
            let (v, end) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            found.extend(v.iter().map(|e| format!("{}|{}", e.sub.as_deref().unwrap(), e.name)));
            if end {
                break;
            }
        }
        found.sort();
        assert_eq!(found, [r"sub\deep|c.txt", "sub|cat.txt"]);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn deep_folders_can_be_read() {
        let d = dir("deep");
        let mut p = d.clone();
        for _ in 0..12 {
            p = files::join(&p, &"n".repeat(30));
        }
        std::fs::create_dir_all(long(&p)).unwrap();
        std::fs::write(long(&files::join(&p, "end.txt")), "x").unwrap();
        assert!(p.len() > 300 && is_dir(&p) && exists(&files::join(&p, "end.txt")));
        assert_eq!(list(&p).unwrap().len(), 1);
        assert_eq!(weigh(&d, &Default::default()), Some((1, 1, 12)));
        std::fs::remove_dir_all(long(&d)).unwrap();
    }
    #[test]
    fn changes_are_noticed_until_nobody_cares() {
        let d = dir("watch");
        let (tx, rx) = std::sync::mpsc::channel();
        let w = Watch::new(&d, move || {
            let _ = tx.send(());
        });
        std::thread::sleep(Duration::from_millis(100));
        put(&d, "new.txt", 1);
        rx.recv_timeout(Duration::from_secs(3)).expect("a new file");
        drop(w);
        // The thread lets go of the sender.
        while rx.recv_timeout(Duration::from_secs(3)).is_ok() {}
        assert_eq!(rx.recv(), Err(std::sync::mpsc::RecvError));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn text_is_told_from_the_rest() {
        assert_eq!(lines(b"a\r\n\tb").unwrap(), ["a", "    b"]);
        assert_eq!(lines(b"\xff\xfea\0b\0").unwrap(), ["ab"]);
        assert_eq!(lines("\u{feff}ä".as_bytes()).unwrap(), ["ä"]);
        assert!(lines(b"MZ\0\0").is_none() && lines(&[0x89, 0x91, 0xa2, 0xb3, 0xc4, 0xd5, 0xe6, 0xf7, 0x1, 0x2, 0x3, 0x4, 0x5, 0x6]).is_none());
        assert_eq!(lines(b"").unwrap().len(), 0);
    }
}
