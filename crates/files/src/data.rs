//! What is kept between two starts: pinned folders, how each folder is shown, where the window was.
use crate::pane::View;
use serde::{Deserialize, Serialize};
use smooth_core::files;
use smooth_core::store;
use smooth_platform::util::{data_dir, now, take};
use std::cell::RefCell;
use windows::Win32::UI::Shell::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keep {
    pub begun: bool,
    pub pins: Vec<String>,
    /// Only folders that are shown otherwise than usual, the latest at the end.
    pub views: Vec<(String, View)>,
    /// How folders are shown that nobody has changed.
    pub usual: View,
    pub hidden: bool,
    /// Work out how much is in every folder of a list.
    pub sizes: bool,
    pub preview: bool,
    pub side: f32,
    /// Go on with the tabs of the last time.
    pub resume: bool,
    pub tabs: Vec<String>,
    /// Position in pixels, size in units of the interface.
    pub window: Option<(i32, i32, f32, f32)>,
    pub maximized: bool,
    /// Folder, how often, when last.
    pub visited: Vec<(String, u32, i64)>,
    /// Files that were opened here and when last, the latest at the end.
    pub opened: Vec<(String, i64)>,
    /// Files somebody has taken off the recent ones, and when. They come back if they are used again.
    pub gone: Vec<(String, i64)>,
    /// When all of them were taken off.
    pub cleared: i64,
}
impl Default for Keep {
    fn default() -> Self {
        Keep {
            begun: false,
            pins: vec![],
            views: vec![],
            usual: View::default(),
            hidden: false,
            sizes: false,
            preview: true,
            side: 200.0,
            resume: false,
            tabs: vec![],
            window: None,
            maximized: false,
            visited: vec![],
            opened: vec![],
            gone: vec![],
            cleared: 0,
        }
    }
}
impl Keep {
    pub fn view(&self, path: &str) -> View {
        self.views.iter().find(|v| v.0.eq_ignore_ascii_case(path)).map_or(self.usual, |v| v.1)
    }
    pub fn set_view(&mut self, path: &str, v: View) {
        self.views.retain(|x| !x.0.eq_ignore_ascii_case(path));
        if v != self.usual {
            self.views.push((path.into(), v));
        }
        let n = self.views.len();
        self.views.drain(..n.saturating_sub(500));
    }
    pub fn visit(&mut self, path: &str, now: i64) {
        match self.visited.iter_mut().find(|v| v.0.eq_ignore_ascii_case(path)) {
            Some(v) => (v.1, v.2) = (v.1.saturating_add(1), now),
            None => self.visited.push((path.into(), 1, now)),
        }
        if self.visited.len() > 200 {
            self.visited.sort_by_key(|v| std::cmp::Reverse(v.2));
            self.visited.truncate(150);
        }
    }
    pub fn open(&mut self, path: &str, now: i64) {
        Self::latest(&mut self.opened, path, now);
    }
    /// Take a file off the recent ones.
    pub fn forget(&mut self, path: &str, now: i64) {
        self.opened.retain(|o| !o.0.eq_ignore_ascii_case(path));
        Self::latest(&mut self.gone, path, now);
    }
    pub fn forget_all(&mut self, now: i64) {
        self.opened.clear();
        self.gone.clear();
        self.cleared = now;
    }
    fn latest(v: &mut Vec<(String, i64)>, path: &str, now: i64) {
        v.retain(|x| !x.0.eq_ignore_ascii_case(path));
        v.push((path.into(), now));
        let n = v.len();
        v.drain(..n.saturating_sub(100));
    }
    /// The folders somebody works in, not counting those that are pinned.
    pub fn often(&self, now: i64, max: usize) -> Vec<String> {
        let worth = |v: &(String, u32, i64)| v.1 as f64 / (1.0 + (now - v.2).max(0) as f64 / 86_400.0 / 4.0);
        let mut v: Vec<_> = self.visited.iter().filter(|v| v.1 > 1 && files::parent(&v.0).is_some() && !self.pins.iter().any(|p| p.eq_ignore_ascii_case(&v.0))).collect();
        v.sort_by(|a, b| worth(b).total_cmp(&worth(a)));
        v.into_iter().take(max).map(|v| v.0.clone()).collect()
    }
}

/// The folders Windows keeps for everybody, where they are for this user.
pub fn known() -> Vec<String> {
    [FOLDERID_Desktop, FOLDERID_Downloads, FOLDERID_Documents, FOLDERID_Pictures, FOLDERID_Music, FOLDERID_Videos]
        .iter()
        .filter_map(|f| unsafe { SHGetKnownFolderPath(f, KF_FLAG_DEFAULT, None) }.ok().map(take))
        .filter(|p| !p.is_empty())
        .collect()
}

thread_local! {
    static KEEP: RefCell<Keep> = RefCell::default();
}
fn file() -> std::path::PathBuf {
    data_dir().join("files.json")
}
pub fn load() {
    let mut k: Keep = store::load(&file());
    if !k.begun {
        k.begun = true;
        k.pins = known();
        if let Some(one) = std::env::var("OneDrive").ok().filter(|p| crate::disk::is_dir(p)) {
            k.pins.push(one);
        }
    }
    KEEP.set(k);
}
pub fn keep<R>(f: impl FnOnce(&Keep) -> R) -> R {
    KEEP.with_borrow(f)
}
/// Change something and write it down.
pub fn change(f: impl FnOnce(&mut Keep)) {
    let new = KEEP.with_borrow_mut(|k| {
        let old = k.clone();
        f(k);
        (*k != old).then(|| k.clone())
    });
    if let Some(k) = new {
        if let Err(e) = store::save(&file(), &k) {
            eprintln!("cannot save: {e}");
        }
    }
}
pub fn visit(path: &str) {
    let t = now();
    KEEP.with_borrow_mut(|k| k.visit(path, t));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::By;
    #[test]
    fn a_folder_keeps_its_view() {
        let mut k = Keep::default();
        let v = View { grid: true, by: By::Time, down: true };
        k.set_view(r"C:\Pics", v);
        assert_eq!((k.view(r"c:\pics"), k.view(r"C:\")), (v, View::default()));
        k.set_view(r"C:\pics", View::default());
        assert!(k.views.is_empty(), "nothing to keep about what is as usual");
        (0..700).for_each(|i| k.set_view(&format!("C:\\{i}"), v));
        assert_eq!((k.views.len(), k.view(r"C:\699"), k.view(r"C:\0")), (500, v, View::default()));
    }
    #[test]
    fn what_was_used_lately_counts_more() {
        let mut k = Keep::default();
        let day = 86_400;
        (0..9).for_each(|_| k.visit(r"C:\old", 0));
        (0..4).for_each(|_| k.visit(r"C:\new", 90 * day));
        k.visit(r"C:\once", 90 * day);
        (0..99).for_each(|_| k.visit(r"C:\", 90 * day));
        assert_eq!(k.often(90 * day, 5), [r"C:\new", r"C:\old"]);
        k.pins.push(r"c:\NEW".into());
        assert_eq!(k.often(90 * day, 5), [r"C:\old"]);
    }
}
