//! One folder on the screen: what is in it, in which order, what is chosen. Nothing here touches Windows.
use crate::disk::{Entry, Stop, Watch};
use serde::{Deserialize, Serialize};
use smooth_core::files::{self, Filter};
use smooth_core::{rect, Rect};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum By {
    #[default]
    Name,
    Time,
    Kind,
    Size,
}
impl By {
    /// The newest and the largest are what people look for, so those come first.
    pub fn down(self) -> bool {
        matches!(self, By::Time | By::Size)
    }
}
/// How a folder is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub grid: bool,
    pub by: By,
    pub down: bool,
}

pub enum State {
    Loading(Instant),
    Ready,
    Failed(String),
}

/// Where somebody was in a folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stay {
    pub path: String,
    pub scroll: f64,
    pub at: Option<String>,
}

pub struct Pane {
    /// For the answers of workers.
    pub id: u32,
    /// The folder; empty for the page with drives and recent files.
    pub path: String,
    pub back: Vec<Stay>,
    pub forth: Vec<Stay>,
    pub state: State,
    /// Everything, in order.
    pub all: Vec<Entry>,
    /// What the filter leaves: places in `all`.
    pub rows: Vec<u32>,
    /// Which of `all` are chosen.
    pub marked: Vec<bool>,
    /// The row the keys are on, and the one a range starts from.
    pub at: Option<usize>,
    pub from: Option<usize>,
    pub filter: String,
    /// Hidden files are shown.
    pub hidden: bool,
    /// A row that has to be in sight.
    pub reveal: Option<usize>,
    /// Shows what was found in all folders below.
    pub deep: bool,
    pub searching: bool,
    pub view: View,
    /// Answers to older questions carry another number.
    pub token: u64,
    /// To be chosen and shown once they are there.
    pub want: Vec<String>,
    /// Where to go on once the folder is read.
    pub scroll: Option<f64>,
    pub sizes: HashMap<Box<str>, u64>,
    pub watch: Option<Watch>,
    pub stop: Option<Stop>,
    pub weigh: Option<Stop>,
}

/// Folders first, then by what was asked for, then by name: which entry belongs where.
fn order(v: &[Entry], by: By, down: bool, sizes: &HashMap<Box<str>, u64>) -> Vec<u32> {
    // The types in their order. There are few of them, however many files there are.
    let mut kinds: Vec<String> = vec![];
    if by == By::Kind {
        kinds = v.iter().map(Entry::ending).collect::<HashSet<_>>().into_iter().map(str::to_lowercase).collect();
        kinds.sort_unstable();
        kinds.dedup();
    }
    let value = |e: &Entry| match by {
        By::Name => 0,
        By::Time => e.time,
        By::Size if e.dir => sizes.get(&e.name).copied().unwrap_or(0),
        By::Size => e.size,
        By::Kind => kinds.binary_search(&e.ending().to_lowercase()).unwrap_or(0) as u64,
    };
    // Numbers side by side in memory; the names are only looked at where these are the same.
    let mut s: Vec<(bool, u64, u32)> = v.iter().enumerate().map(|(i, e)| (!e.dir, if down { !value(e) } else { value(e) }, i as u32)).collect();
    let cmp = |a: &(bool, u64, u32), b: &(bool, u64, u32)| {
        (a.0, a.1).cmp(&(b.0, b.1)).then_with(|| {
            let (a, b) = (&v[a.2 as usize], &v[b.2 as usize]);
            let o = a.key.cmp(&b.key);
            if by == By::Name && down { o.reverse() } else { o }.then_with(|| a.sub.cmp(&b.sub))
        })
    };
    const MANY: usize = 20_000;
    if s.len() > MANY {
        let part = s.len().div_ceil(std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 8));
        std::thread::scope(|t| s.chunks_mut(part).for_each(|c| drop(t.spawn(move || c.sort_unstable_by(cmp)))));
        // What is left are a few runs in order, which this one finds and joins.
        s.sort_by(cmp);
    } else {
        s.sort_unstable_by(cmp);
    }
    s.into_iter().map(|x| x.2).collect()
}
fn put<T>(v: Vec<T>, order: &[u32]) -> Vec<T> {
    let mut v: Vec<Option<T>> = v.into_iter().map(Some).collect();
    order.iter().filter_map(|i| v[*i as usize].take()).collect()
}
pub fn sort(v: &mut Vec<Entry>, by: By, down: bool, sizes: &HashMap<Box<str>, u64>) {
    let o = order(v, by, down, sizes);
    *v = put(std::mem::take(v), &o);
}

impl Pane {
    pub fn new(id: u32) -> Pane {
        Pane {
            id,
            path: String::new(),
            back: vec![],
            forth: vec![],
            state: State::Ready,
            all: vec![],
            rows: vec![],
            marked: vec![],
            at: None,
            from: None,
            filter: String::new(),
            hidden: false,
            reveal: None,
            deep: false,
            searching: false,
            view: View::default(),
            token: 0,
            want: vec![],
            scroll: None,
            sizes: HashMap::new(),
            watch: None,
            stop: None,
            weigh: None,
        }
    }
    pub fn home(&self) -> bool {
        self.path.is_empty()
    }
    pub fn title(&self) -> String {
        if self.home() {
            return "Home".into();
        }
        let n = files::name(&self.path);
        if n.is_empty() {
            self.path.trim_end_matches('\\').into()
        } else {
            n.into()
        }
    }
    pub fn entry(&self, row: usize) -> Option<&Entry> {
        self.all.get(*self.rows.get(row)? as usize)
    }
    pub fn path_of(&self, e: &Entry) -> String {
        match e.sub.as_deref() {
            Some(s) if !s.is_empty() => files::join(&files::join(&self.path, s), &e.name),
            _ => files::join(&self.path, &e.name),
        }
    }
    pub fn path_at(&self, row: usize) -> Option<String> {
        self.entry(row).map(|e| self.path_of(e))
    }
    pub fn is_marked(&self, row: usize) -> bool {
        self.rows.get(row).is_some_and(|i| self.marked[*i as usize])
    }
    /// What is chosen, in the order of the screen.
    pub fn chosen(&self) -> Vec<&Entry> {
        self.rows.iter().filter(|i| self.marked[**i as usize]).map(|i| &self.all[*i as usize]).collect()
    }
    pub fn chosen_paths(&self) -> Vec<String> {
        self.chosen().into_iter().map(|e| self.path_of(e)).collect()
    }
    /// How many are chosen, how large their files are, and whether folders are among them.
    pub fn sum(&self) -> (usize, u64, bool) {
        self.rows.iter().filter(|i| self.marked[**i as usize]).fold((0, 0, false), |s, i| {
            let e = &self.all[*i as usize];
            let n = if e.dir { self.sizes.get(&e.name).copied().unwrap_or(0) } else { e.size };
            (s.0 + 1, s.1 + n, s.2 || e.dir && !self.sizes.contains_key(&e.name))
        })
    }

    // ---- filling

    /// Take over what was read. What was chosen stays chosen, by name.
    pub fn fill(&mut self, v: Vec<Entry>) {
        let names: HashSet<(Option<std::sync::Arc<str>>, Box<str>)> = self.all.iter().zip(&self.marked).filter(|(_, m)| **m).map(|(e, _)| (e.sub.clone(), e.name.clone())).collect();
        let at = self.at.and_then(|r| self.entry(r)).map(|e| e.name.clone());
        let row = self.at;
        self.marked = if names.is_empty() { vec![false; v.len()] } else { v.iter().map(|e| names.contains(&(e.sub.clone(), e.name.clone()))).collect() };
        self.all = v;
        self.state = State::Ready;
        self.show();
        // The one that was here is gone: stay where it was.
        self.at = at.as_ref().and_then(|n| self.find(n)).or(row.map(|r| r.min(self.rows.len().saturating_sub(1)))).filter(|r| *r < self.rows.len());
        self.from = self.at;
        if !self.want.is_empty() {
            let want = std::mem::take(&mut self.want);
            let found: Vec<usize> = want.iter().filter_map(|n| self.find(n)).collect();
            if found.is_empty() {
                // Not there yet; the next reading will tell.
                self.want = want;
            } else {
                self.marked.iter_mut().for_each(|m| *m = false);
                found.iter().for_each(|r| self.marked[self.rows[*r] as usize] = true);
                self.at = found.iter().min().copied();
                self.reveal = self.at;
                self.from = self.at;
            }
        }
    }
    /// Found while searching: more to come.
    pub fn add(&mut self, v: Vec<Entry>) {
        let keep: Vec<(Option<std::sync::Arc<str>>, Box<str>)> = self.chosen().into_iter().map(|e| (e.sub.clone(), e.name.clone())).collect();
        let at = self.at.and_then(|r| self.entry(r)).map(|e| (e.sub.clone(), e.name.clone()));
        self.all.extend(v);
        sort(&mut self.all, self.view.by, self.view.down, &self.sizes);
        self.marked = if keep.is_empty() { vec![false; self.all.len()] } else { self.all.iter().map(|e| keep.iter().any(|k| k.0 == e.sub && k.1 == e.name)).collect() };
        self.rows = (0..self.all.len() as u32).collect();
        self.at = at.and_then(|k| self.all.iter().position(|e| e.sub == k.0 && e.name == k.1));
        self.from = self.at;
    }
    fn find(&self, name: &str) -> Option<usize> {
        self.rows.iter().position(|i| self.all[*i as usize].name.eq_ignore_ascii_case(name) || self.all[*i as usize].name.to_lowercase() == name.to_lowercase())
    }
    /// Work out the rows again: the filter or the setting for hidden files is another one.
    pub fn show(&mut self) {
        let f = Filter::new(&self.filter);
        let old = self.at.and_then(|r| self.rows.get(r).copied());
        let (deep, none) = (self.deep, f.is_empty());
        self.rows = (0..self.all.len() as u32)
            .filter(|i| {
                let e = &self.all[*i as usize];
                (self.hidden || !e.hidden) && (deep || none || f.takes(&e.name))
            })
            .collect();
        // What cannot be seen must not be deleted along.
        let mut seen = vec![false; self.all.len()];
        self.rows.iter().for_each(|i| seen[*i as usize] = true);
        self.marked.iter_mut().zip(seen).for_each(|(m, s)| *m &= s);
        self.at = old.and_then(|o| self.rows.iter().position(|i| *i == o));
        self.from = self.at;
    }
    pub fn resort(&mut self) {
        let o = order(&self.all, self.view.by, self.view.down, &self.sizes);
        let at = self.at.and_then(|r| self.rows.get(r)).copied();
        self.all = put(std::mem::take(&mut self.all), &o);
        self.marked = o.iter().map(|i| self.marked[*i as usize]).collect();
        (self.at, self.from) = (None, None);
        self.show();
        let at = at.and_then(|a| o.iter().position(|i| *i == a));
        self.at = at.and_then(|a| self.rows.iter().position(|r| *r as usize == a));
        self.from = self.at;
    }

    // ---- choosing

    pub fn clear(&mut self) {
        self.marked.iter_mut().for_each(|m| *m = false);
    }
    /// A click on a row, or a key that leads there.
    pub fn choose(&mut self, row: usize, ctrl: bool, shift: bool) {
        let Some(i) = self.rows.get(row).map(|i| *i as usize) else { return };
        match (shift, ctrl) {
            (true, _) => {
                let from = self.from.unwrap_or(row).min(self.rows.len() - 1);
                if !ctrl {
                    self.clear();
                }
                for r in from.min(row)..=from.max(row) {
                    self.marked[self.rows[r] as usize] = true;
                }
                self.from = Some(from);
            }
            (_, true) => {
                self.marked[i] = !self.marked[i];
                self.from = Some(row);
            }
            _ => {
                self.clear();
                self.marked[i] = true;
                self.from = Some(row);
            }
        }
        self.at = Some(row);
    }
    pub fn all_marked(&mut self, on: bool) {
        self.clear();
        self.rows.iter().for_each(|i| self.marked[*i as usize] = on);
    }
    pub fn invert(&mut self) {
        self.rows.iter().for_each(|i| self.marked[*i as usize] = !self.marked[*i as usize]);
    }
    /// The rubber band: these rows on top of what was chosen before.
    pub fn band(&mut self, before: &[bool], rows: impl Iterator<Item = usize>) {
        self.marked.copy_from_slice(before);
        for r in rows {
            if let Some(i) = self.rows.get(r) {
                self.marked[*i as usize] = !before[*i as usize];
            }
        }
    }
}

/// Where the rows or cells of a pane are, for a width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub cols: usize,
    /// Size of a cell.
    pub w: f32,
    pub h: f32,
    pub x: f32,
}
pub const ROW: f32 = 30.0;
pub const CELL: (f32, f32) = (122.0, 136.0);
/// Room above the first row.
pub const TOP: f64 = 4.0;
impl Grid {
    pub fn new(grid: bool, width: f32) -> Grid {
        if grid {
            let room = (width - 16.0).max(CELL.0);
            let cols = (room / CELL.0).floor().max(1.0) as usize;
            Grid { cols, w: room / cols as f32, h: CELL.1, x: 8.0 }
        } else {
            Grid { cols: 1, w: (width - 16.0).max(60.0), h: ROW, x: 8.0 }
        }
    }
    pub fn total(&self, n: usize) -> f64 {
        TOP * 2.0 + n.div_ceil(self.cols) as f64 * self.h as f64
    }
    /// Where a row is in the whole list.
    pub fn at(&self, row: usize) -> (f32, f64) {
        (self.x + (row % self.cols) as f32 * self.w, TOP + (row / self.cols) as f64 * self.h as f64)
    }
    pub fn rect(&self, row: usize, top: f64) -> Rect {
        let (x, y) = self.at(row);
        rect(x, (y - top) as f32, self.w, self.h)
    }
    pub fn row(&self, x: f32, y: f64, n: usize) -> Option<usize> {
        if x < self.x || x >= self.x + self.w * self.cols as f32 || y < TOP {
            return None;
        }
        let c = (((x - self.x) / self.w) as usize).min(self.cols - 1);
        let r = ((y - TOP) / self.h as f64) as usize * self.cols + c;
        (r < n).then_some(r)
    }
    /// The rows from one height to another.
    pub fn between(&self, from: f64, to: f64, n: usize) -> std::ops::Range<usize> {
        let line = |y: f64| ((y - TOP) / self.h as f64).max(0.0) as usize;
        (line(from) * self.cols).min(n)..((line(to) + 1) * self.cols).min(n)
    }
    /// The rows a rubber band touches.
    pub fn touched(&self, a: (f32, f64), b: (f32, f64), n: usize) -> Vec<usize> {
        let (l, r) = (a.0.min(b.0), a.0.max(b.0));
        let (t, u) = (a.1.min(b.1), a.1.max(b.1));
        if u < TOP {
            return vec![];
        }
        self.between(t, u, n)
            .filter(|i| {
                let (x, y) = self.at(*i);
                x < r && x + self.w > l && y < u && y + self.h as f64 > t
            })
            .collect()
    }
}

/// `Today 2:20 PM`, `Yesterday 9:05 AM`, `Dec 3, 2025`. Both in seconds of the clock on the wall.
pub fn when(t: i64, now: i64, h24: bool) -> String {
    use smooth_core::date::{clock, minutes, Date};
    if t < -5_000_000_000 {
        return String::new();
    }
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (d, today) = (Date::of(t), Date::of(now));
    let time = clock(minutes(t), h24);
    match today.days() - d.days() {
        0 => format!("Today {time}"),
        1 => format!("Yesterday {time}"),
        _ if h24 => format!("{} {} {} {time}", d.d, MONTHS[d.m as usize - 1], d.y),
        _ => format!("{} {}, {} {time}", MONTHS[d.m as usize - 1], d.d, d.y),
    }
}
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(if smooth_core::i18n::decimal_comma() { '.' } else { ',' });
        }
        out.push(c);
    }
    out
}

/// Would dropping here do what: `None` nothing, else whether it is a copy.
pub fn drop_copies(files: &[String], to: &str, ctrl: bool, shift: bool) -> Option<bool> {
    if to.is_empty() || files.is_empty() || files.iter().any(|f| files::within(to, f)) {
        return None;
    }
    let same = files.iter().all(|f| files::parent(f).is_some_and(|p| p.trim_end_matches('\\').eq_ignore_ascii_case(to.trim_end_matches('\\'))));
    if same {
        return ctrl.then_some(true);
    }
    let root = |p: &str| files::crumbs(p).first().map(|c| c.1.to_lowercase());
    Some(if ctrl {
        true
    } else if shift {
        false
    } else {
        files.iter().any(|f| root(f) != root(to))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(name: &str, dir: bool, size: u64, time: u64) -> Entry {
        Entry { name: name.into(), key: files::key(name).into(), dir, hidden: name.starts_with('.'), link: false, size, time, sub: None }
    }
    fn pane() -> Pane {
        let mut p = Pane::new(1);
        p.path = r"C:\x".into();
        let mut v = vec![e("b10.txt", false, 5, 3), e("b9.txt", false, 9, 1), e("Zoo", true, 0, 2), e("a.png", false, 7, 9), e(".git", true, 0, 1), e("Ape", true, 0, 5)];
        sort(&mut v, By::Name, false, &HashMap::new());
        p.fill(v);
        p
    }
    fn names(p: &Pane) -> Vec<&str> {
        p.rows.iter().map(|i| &*p.all[*i as usize].name).collect()
    }
    #[test]
    fn a_hundred_thousand_are_in_the_same_order_as_one_by_one() {
        let made: Vec<Entry> = (0..100_000u64).map(|i| e(&format!("Document {}.{}", i * 7919 % 100_003, ["txt", "PDF", "jpg"][i as usize % 3]), i % 50 == 0, i * 31 % 4000, i * 17 % 90_000)).collect();
        for by in [By::Name, By::Time, By::Size, By::Kind] {
            for down in [false, true] {
                let mut slow = made.clone();
                slow.sort_by(|a, b| {
                    let turn = |o: std::cmp::Ordering| if down { o.reverse() } else { o };
                    b.dir.cmp(&a.dir).then_with(|| {
                        let first = match by {
                            By::Name => return turn(a.key.cmp(&b.key)),
                            By::Time => a.time.cmp(&b.time),
                            By::Size if a.dir => std::cmp::Ordering::Equal,
                            By::Size => a.size.cmp(&b.size),
                            By::Kind => a.ending().to_lowercase().cmp(&b.ending().to_lowercase()),
                        };
                        turn(first).then_with(|| a.key.cmp(&b.key))
                    })
                });
                let mut quick = made.clone();
                let t = std::time::Instant::now();
                sort(&mut quick, by, down, &HashMap::new());
                println!("{by:?} {down} {:?}", t.elapsed());
                assert!(slow.iter().zip(&quick).all(|(a, b)| a.name == b.name), "{by:?} {down}");
            }
        }
    }
    #[test]
    fn folders_come_first() {
        let mut p = pane();
        assert_eq!(names(&p), ["Ape", "Zoo", "a.png", "b9.txt", "b10.txt"]);
        p.view = View { by: By::Size, down: true, grid: false };
        p.resort();
        assert_eq!(names(&p)[2..], ["b9.txt", "a.png", "b10.txt"]);
        p.sizes = [("Zoo".into(), 4u64), ("Ape".into(), 1)].into_iter().collect();
        p.hidden = true;
        p.resort();
        p.hidden = false;
        assert_eq!(names(&p)[..3], ["Zoo", "Ape", ".git"], "folders by what is in them, once that is known");
        p.view = View { by: By::Kind, down: false, grid: false };
        p.resort();
        assert_eq!(names(&p), ["Ape", "Zoo", "a.png", "b9.txt", "b10.txt"]);
        p.view = View { by: By::Time, down: true, grid: false };
        p.resort();
        assert_eq!(names(&p), ["Ape", "Zoo", "a.png", "b10.txt", "b9.txt"]);
    }
    #[test]
    fn choosing_works_as_everywhere() {
        let mut p = pane();
        p.choose(1, false, false);
        p.choose(3, false, true);
        assert_eq!(p.chosen().len(), 3);
        p.choose(2, false, true);
        assert_eq!(p.chosen().len(), 2, "the range starts where it did before");
        p.choose(4, true, false);
        p.choose(1, true, false);
        assert_eq!(p.chosen().iter().map(|e| &*e.name).collect::<Vec<_>>(), ["a.png", "b10.txt"]);
        assert_eq!(p.sum(), (2, 12, false));
        p.invert();
        assert_eq!(p.chosen().len(), 3);
        p.all_marked(true);
        assert_eq!(p.chosen_paths()[0], r"C:\x\Ape");
    }
    #[test]
    fn what_cannot_be_seen_is_not_chosen() {
        let mut p = pane();
        p.all_marked(true);
        p.filter = "b".into();
        p.show();
        assert_eq!((names(&p), p.chosen().len()), (vec!["b9.txt", "b10.txt"], 2));
        p.filter.clear();
        p.show();
        assert_eq!(p.chosen().len(), 2);
    }
    #[test]
    fn a_new_reading_keeps_the_place() {
        let mut p = pane();
        p.choose(3, false, false);
        let mut v = p.all.clone();
        v.insert(0, e("Aaa", true, 0, 0));
        p.fill(v.clone());
        assert_eq!((p.at, p.chosen().len()), (Some(4), 1));
        v.retain(|e| &*e.name != "b9.txt");
        p.fill(v.clone());
        assert_eq!((p.at, p.chosen().len()), (Some(4), 0), "gone, so the next one is where the keys go on");
        p.want = vec!["NEW".into()];
        p.fill(v.clone());
        assert_eq!(p.want.len(), 1);
        v.push(e("new", false, 0, 0));
        p.fill(v);
        assert_eq!((p.at, p.chosen().len(), p.want.len()), (Some(5), 1, 0));
    }
    #[test]
    fn cells_and_places_agree() {
        for g in [Grid::new(false, 700.0), Grid::new(true, 700.0), Grid::new(true, 90.0)] {
            for r in 0..40 {
                let (x, y) = g.at(r);
                assert_eq!(g.row(x + 1.0, y + 1.0, 40), Some(r));
                assert!(g.between(y + 1.0, y + 2.0, 40).contains(&r));
            }
            assert_eq!(g.row(20.0, g.total(40) - 1.0, 40), None);
        }
        let g = Grid::new(true, 700.0);
        assert_eq!(g.cols, 5);
        assert_eq!(g.touched((20.0, 10.0), (g.w + 20.0, g.h as f64 + 20.0), 40), [0, 1, 5, 6]);
        assert_eq!(g.touched((1.0, 0.0), (5.0, 900.0), 40), Vec::<usize>::new());
    }
    #[test]
    fn dates_are_short() {
        let now = 1_798_381_200; // 2026-12-27 14:20
        let now = now - now % 86_400 + 14 * 3600 + 20 * 60;
        assert_eq!(when(now - 60, now, false), "Today 2:19 PM");
        assert_eq!(when(now - 86_400, now, true), "Yesterday 14:20");
        assert_eq!(when(now - 86_400 * 300, now, true).split(' ').count(), 4);
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(999), "999");
    }
    #[test]
    fn dropping_moves_on_one_drive_and_copies_to_another() {
        let f = |s: &str| vec![s.to_string()];
        assert_eq!(drop_copies(&f(r"C:\a\x"), r"C:\b", false, false), Some(false));
        assert_eq!(drop_copies(&f(r"C:\a\x"), r"D:\", false, false), Some(true));
        assert_eq!(drop_copies(&f(r"C:\a\x"), r"D:\", false, true), Some(false));
        assert_eq!(drop_copies(&f(r"C:\a\x"), r"C:\A", false, false), None, "it is there already");
        assert_eq!(drop_copies(&f(r"C:\a\x"), r"C:\a", true, false), Some(true));
        assert_eq!(drop_copies(&f(r"C:\a"), r"C:\a\b", false, false), None, "not into itself");
        assert_eq!(drop_copies(&f(r"C:\x"), r"C:\", false, false), None);
    }
}
