//! The files somebody worked with last: opened here, saved into one of the usual folders, or known to Windows, which often is
//! told not to remember any.
use crate::data::{self, Keep};
use smooth_core::files;
use smooth_platform::{apps, util};
use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::time::UNIX_EPOCH;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};

/// Files that were saved longer ago are not news.
const DAYS: i64 = 30;
/// Not finished, or only a way to something else.
const NOT: [&str; 8] = [".lnk", ".url", ".ini", ".tmp", ".part", ".crdownload", ".download", ".partial"];

#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub path: String,
    /// In seconds since 1970, UTC.
    pub at: i64,
}
/// Whether a file belongs here at all.
pub fn fits(path: &str) -> bool {
    let name = files::name(path);
    // Asking a network that sleeps takes long, and nobody wants to wait for it on the first page.
    !path.starts_with(r"\\") && !name.starts_with("~$") && !NOT.contains(&files::split(name).1.to_lowercase().as_str())
}
/// Each file once with its latest time, the newest first, without what somebody has taken off.
fn sorted(mut all: Vec<Recent>, k: &Keep) -> Vec<Recent> {
    all.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
    let mut seen = HashSet::new();
    all.retain(|r| {
        let off = r.at <= k.cleared || k.gone.iter().any(|g| r.at <= g.1 && g.0.eq_ignore_ascii_case(&r.path));
        !off && fits(&r.path) && seen.insert(r.path.to_lowercase())
    });
    all
}
fn saved(dir: &str, after: i64) -> Vec<Recent> {
    let secs = |t: std::io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            // Windows has already read these along with the name.
            let m = f.metadata().ok()?;
            let hidden = m.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0;
            // What comes out of an archive or a download may be old and still be new here.
            let at = secs(m.modified()).max(secs(m.created()));
            (m.is_file() && !hidden && at > after).then(|| Recent { path: f.path().to_string_lossy().into_owned(), at })
        })
        .collect()
}
/// Looks at the disk, so not for the thread of the window.
pub fn list(k: &Keep, max: usize) -> Vec<Recent> {
    let now = util::now();
    let mut all: Vec<Recent> = k.opened.iter().map(|(p, at)| Recent { path: p.clone(), at: *at }).collect();
    all.extend(apps::recent(max).into_iter().map(|(_, path, at)| Recent { path, at }));
    for dir in data::known().iter().filter(|d| !d.starts_with(r"\\")) {
        all.extend(saved(dir, now - DAYS * 86_400));
    }
    // A clock that was wrong once must not keep a file on top for good.
    all.iter_mut().for_each(|r| r.at = r.at.min(now));
    sorted(all, k).into_iter().filter(|r| Path::new(&r.path).is_file()).take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(path: &str, at: i64) -> Recent {
        Recent { path: path.into(), at }
    }
    #[test]
    fn newest_first_and_each_once() {
        let k = Keep::default();
        let v = sorted(vec![r(r"C:\a.txt", 5), r(r"C:\b.txt", 9), r(r"c:\A.TXT", 12), r(r"C:\app.lnk", 20), r(r"\\nas\x.txt", 30), r(r"C:\~$b.docx", 40)], &k);
        assert_eq!(v, [r(r"c:\A.TXT", 12), r(r"C:\b.txt", 9)]);
    }
    #[test]
    fn what_was_taken_off_comes_back_only_when_used_again() {
        let mut k = Keep::default();
        k.open(r"C:\a.txt", 10);
        k.open(r"C:\b.txt", 11);
        k.forget(r"c:\a.txt", 12);
        let all = |k: &Keep| sorted(k.opened.iter().map(|(p, t)| r(p, *t)).chain([r(r"C:\a.txt", 9), r(r"C:\c.txt", 8)]).collect(), k);
        assert_eq!(all(&k), [r(r"C:\b.txt", 11), r(r"C:\c.txt", 8)]);
        k.open(r"C:\a.txt", 13);
        assert_eq!(all(&k)[0], r(r"C:\a.txt", 13));
        k.forget_all(14);
        assert!(all(&k).is_empty() && k.opened.is_empty());
        k.open(r"C:\b.txt", 15);
        assert_eq!(all(&k), [r(r"C:\b.txt", 15)]);
    }
    #[test]
    fn files_that_were_just_saved_are_found() {
        let d = std::env::temp_dir().join(format!("smooth-files-recent-{}", std::process::id()));
        std::fs::create_dir_all(d.join("folder")).unwrap();
        std::fs::write(d.join("new.txt"), "x").unwrap();
        let v = saved(&d.to_string_lossy(), util::now() - 60);
        let later = saved(&d.to_string_lossy(), util::now() + 60);
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(v.iter().map(|r| files::name(&r.path)).collect::<Vec<_>>(), ["new.txt"]);
        assert!(later.is_empty());
    }
}
