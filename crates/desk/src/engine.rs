//! Changes the desktop picture as the scenes say.
use crate::data::{self, Papers};
use smooth_core::papers::{self, Scene, Source};
use smooth_platform::util::{data_dir, local_now, thread};
use smooth_platform::wallpaper::{self, Screen};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

/// The pictures of each folder, once it has been looked through.
static LIBRARY: Mutex<Option<HashMap<String, Arc<Vec<String>>>>> = Mutex::new(None);
/// Trying things out must not touch the real desktop: what would be shown is kept here instead.
static PRETEND: Mutex<Vec<(String, String)>> = Mutex::new(vec![]);
fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn trying() -> bool {
    std::env::var_os("SMOOTH_TEST").is_some()
}

/// More than anybody can look through.
const MOST: usize = 20_000;
fn look_in(dir: &Path, deep: usize, out: &mut Vec<String>) {
    let mut dirs = vec![];
    let mut here: Vec<String> = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            dirs.push(e.path());
        } else if wallpaper::is_picture(&e.path()) {
            here.push(e.path().to_string_lossy().into_owned());
        }
    }
    here.sort_by(|a, b| smooth_core::files::natural(a, b));
    out.append(&mut here);
    dirs.sort();
    for d in dirs {
        if deep > 0 && out.len() < MOST {
            look_in(&d, deep - 1, out);
        }
    }
    out.truncate(MOST);
}
/// Look through the folders again, in the background. All windows are told when it is done.
pub fn scan() {
    let mut dirs = data::desk(|d| d.papers.folders.clone());
    // A scene may use a folder that is not in the library.
    data::desk(|d| {
        for s in &d.papers.scenes {
            if let Source::Folder(f) = &s.source {
                if !dirs.contains(f) {
                    dirs.push(f.clone());
                }
            }
        }
    });
    thread("library", move || {
        let found = dirs
            .into_iter()
            .map(|d| {
                let mut v = vec![];
                look_in(Path::new(&d), 4, &mut v);
                (d, Arc::new(v))
            })
            .collect();
        *locked(&LIBRARY) = Some(found);
        smooth_kit::win::tell_all();
    });
}
pub fn folder(dir: &str) -> Arc<Vec<String>> {
    locked(&LIBRARY).as_ref().and_then(|l| l.get(dir).cloned()).unwrap_or_default()
}
pub fn scanned() -> bool {
    locked(&LIBRARY).is_some()
}
pub fn all(p: &Papers) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut seen = std::collections::HashSet::new();
    for f in &p.folders {
        out.extend(folder(f).iter().filter(|x| seen.insert(x.to_lowercase())).cloned());
    }
    out
}
fn pictures(p: &Papers, s: &Source) -> Vec<String> {
    match s {
        Source::All => all(p),
        Source::Starred => p.starred.iter().filter(|x| Path::new(x).is_file()).cloned().collect(),
        Source::Folder(f) => folder(f).to_vec(),
        Source::Picture(x) => vec![x.clone()],
    }
}

/// Which picture goes on which screen at this moment of a scene.
fn choose(pics: &[String], s: &Scene, began: i64, now: i64, screens: usize) -> Vec<String> {
    if pics.is_empty() {
        return vec![];
    }
    let step = papers::step(s, began, now) as u64 + s.skip as u64;
    let seed = papers::seed(s, began);
    let one = |n: u64| pics[papers::pick(pics.len(), n, seed, s.shuffle)].clone();
    (0..screens as u64).map(|m| if s.each { one(step * screens as u64 + m) } else { one(step) }).collect()
}
/// Put up what belongs to this moment, unless it has been put up already. Returns the seconds until
/// it is worth looking again.
pub fn tick() -> Option<i64> {
    let p = data::desk(|d| d.papers.clone());
    if !p.on || !scanned() {
        return None;
    }
    let now = local_now();
    let (i, began) = papers::active(&p.scenes, now)?;
    let s = &p.scenes[i];
    let key = format!("{began}/{}/{}/{:?}/{}/{}", papers::step(s, began, now), s.skip, s.source, s.each, s.every);
    if key != p.done {
        let pics = pictures(&p, &s.source);
        let screens = screens();
        let chosen = choose(&pics, s, began, now, screens.len());
        // With no pictures the old one stays, and the next look may find some.
        if !chosen.is_empty() {
            data::change(|d| d.papers.done = key);
            put(screens.into_iter().map(|s| s.id).zip(chosen).collect());
        }
    }
    papers::wait(&p.scenes, now)
}
/// The next picture of the scene, now.
pub fn next() {
    data::change(|d| {
        if let Some((i, _)) = papers::active(&d.papers.scenes, local_now()) {
            d.papers.scenes[i].skip = d.papers.scenes[i].skip.wrapping_add(1);
        }
    });
}

pub fn screens() -> Vec<Screen> {
    let mut all = wallpaper::screens();
    for s in &mut all {
        if let Some((_, p)) = locked(&PRETEND).iter().find(|x| x.0 == s.id) {
            s.picture = p.clone();
        }
    }
    all
}
/// Show pictures: which screen, which file. Windows takes a moment for it, so not on this thread.
pub fn put(what: Vec<(String, String)>) {
    if trying() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir().join("papers.log")) {
            for (s, p) in &what {
                let _ = writeln!(f, "{} {} <- {p}", smooth_core::date::stamp(local_now()), s.rsplit('#').nth(1).unwrap_or(s));
            }
        }
        let mut now = locked(&PRETEND);
        now.retain(|x| !what.iter().any(|w| w.0 == x.0));
        now.extend(what);
        smooth_kit::win::tell_all();
        return;
    }
    thread("paper", move || {
        let (_, first) = match what.first() {
            Some(w) => w,
            None => return,
        };
        // The same everywhere is one change for Windows, not one for every screen.
        if what.len() > 1 && what.iter().all(|w| w.1 == *first) && what.len() == wallpaper::screens().len() {
            wallpaper::set(first);
        } else {
            what.iter().for_each(|(s, p)| {
                wallpaper::set_on(s, p);
            });
        }
        smooth_kit::win::tell_all();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_picture_for_each_screen() {
        let pics: Vec<String> = (0..9).map(|i| i.to_string()).collect();
        let s = Scene { each: true, shuffle: false, every: 10, ..Default::default() };
        assert_eq!(choose(&pics, &s, 0, 0, 3), ["0", "1", "2"]);
        assert_eq!(choose(&pics, &s, 0, 600, 3), ["3", "4", "5"]);
        let s = Scene { each: false, ..s };
        assert_eq!(choose(&pics, &s, 0, 600, 3), ["1", "1", "1"]);
        assert!(choose(&[], &s, 0, 0, 3).is_empty());
        let s = Scene { skip: 1, ..s };
        assert_eq!(choose(&pics, &s, 0, 600, 1), ["2"]);
    }
}
