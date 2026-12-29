//! The window: tabs, one or two folders side by side, and everything that can be done in them.
use crate::data::{self, keep};
use crate::disk::{self, Drive, DriveKind, Entry, Stop, Watch};
use crate::ops::{self, Done, Job, Step};
use crate::pane::{self, By, Grid, Pane, State, Stay, View};
use crate::recent::{self, Recent};
use crate::shell;
use crate::zip::Progress;
use smooth_core::files::{self, Filter, Rename};
use smooth_kit::{drag, g, rect, win, App, Cx, Item, Key, Mouse, MouseKind, Rect, Spec, Ui, Waker};
use smooth_platform::clipboard::{self, Clip};
use smooth_platform::{apps, image, util};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

/// The parts that scroll. The folders are `PANE` and `PANE + 1`.
pub const SIDE: u32 = 1;
pub const PEEK: u32 = 2;
pub const OVER: u32 = 3;
pub const PANE: u32 = 10;

/// The fields.
pub const PATH: u32 = 1;
pub const FILTER: u32 = 2;
pub const NAME: u32 = 3;
pub const FIND: u32 = 4;
pub const WITH: u32 = 5;
pub const FORM: u32 = 6;
pub const FIRST: u32 = 7;

const T_WAIT: usize = 1;
const T_PEEK: usize = 2;
const T_NOTE: usize = 3;
const T_SEARCH: usize = 4;
const T_BAND: usize = 5;
const T_HOVER: usize = 6;
const T_WORK: usize = 7;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Tab(usize),
    CloseTab(usize),
    CloseOthers(usize),
    NewTab,
    Reopen,
    Window(String),
    Go(String),
    GoNew(String),
    GoOther(String),
    Back,
    Forth,
    Up,
    Refresh,
    /// Which of the two folders, and the row in it.
    Row(usize, usize),
    EditPath,
    Suggest(usize),
    Beside(String),
    By(usize, By),
    Order(bool),
    View(bool),
    Split,
    Preview,
    More,
    New,
    Deep,
    ClearFilter,
    Open,
    OpenWith,
    File(String),
    /// It has been opened.
    Opened(String),
    /// Take it off the recent files. The file itself stays.
    Forget(String),
    ForgetAll,
    Reveal(String),
    Cut,
    Copy,
    CopyPath(Vec<String>),
    Paste,
    PasteInto(String),
    Rename,
    Delete,
    Erase,
    EraseNow(Vec<String>),
    OpenAll(Vec<String>),
    Zip,
    Unzip,
    Pin(String),
    Unpin(String),
    Terminal(String),
    Props(Vec<String>),
    Native,
    Explorer(String),
    NewFolder,
    NewFile,
    All,
    Invert,
    Look,
    Hidden,
    Sizes,
    Resume,
    Usual,
    Keys,
    Stop(u32),
    Undo,
    Dismiss,
    Shut,
    Do,
    Drop(Vec<String>, String, bool),
    Min,
    Max,
    Close,
}

/// What the workers have to say.
pub enum News {
    List { pane: u32, token: u64, got: Result<Vec<Entry>, String> },
    Found { pane: u32, token: u64, v: Vec<Entry>, end: bool },
    Size { pane: u32, token: u64, name: Box<str>, n: u64 },
    Room { pane: u32, path: String, room: Option<(u64, u64)> },
    Changed(u32),
    Drives(Vec<Drive>),
    Recent(Vec<Recent>),
    Done(u32, Done),
    Peek(u64, Peek),
    Below(String, Vec<String>),
    Beside(f32, f32, String, Vec<String>),
}
#[derive(Clone)]
struct Tell(Sender<News>, Waker);
impl Tell {
    fn say(&self, n: News) {
        let _ = self.0.send(n);
        self.1.wake();
    }
}

pub struct Tab {
    pub panes: Vec<Pane>,
    pub on: usize,
}
/// Something that takes a while.
pub struct Work {
    pub id: u32,
    pub label: String,
    pub progress: Arc<Progress>,
    pub since: Instant,
    pane: u32,
    kind: What,
}
#[derive(Clone, Copy, PartialEq)]
enum What {
    Bin(usize),
    Pack,
    Undo,
    Other,
}
/// What is known about the one thing that is chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peek {
    pub path: String,
    pub facts: Vec<(&'static str, String)>,
    pub lines: Option<Vec<String>>,
    /// Bytes, files and folders in a folder.
    pub inside: Option<(u64, u64, u64)>,
}
pub struct Note {
    pub text: String,
    pub bad: bool,
    pub undo: bool,
}
/// What lies above everything else.
pub enum Over {
    /// The path is being typed.
    Path,
    Rename(Batch),
    Look,
    Keys,
    Sure {
        title: String,
        text: String,
        label: &'static str,
        act: Act,
    },
}
#[derive(Default)]
pub struct Batch {
    /// Path, name, and whether it is a folder.
    pub of: Vec<(String, String, bool)>,
    pub new: Vec<String>,
    pub bad: Vec<Option<&'static str>>,
}
enum Press {
    Row { side: usize, row: usize, x: f32, y: f32, only: bool },
    Tab(usize),
    Side,
}
pub struct Band {
    pub side: usize,
    pub a: (f32, f64),
    pub b: (f32, f64),
    before: Vec<bool>,
}
/// Where files would land.
#[derive(Clone, Debug, PartialEq)]
pub enum At {
    Row(usize, usize),
    Pane(usize),
    Side(usize),
    Pins,
    Tab(usize),
    Crumb(usize),
}

pub enum SideItem {
    Head(&'static str),
    Place { path: String, label: String, glyph: char },
    Drive(usize),
}
#[derive(Clone, Debug, PartialEq)]
pub enum HomeItem {
    Head(&'static str),
    Drive(usize),
    Folder(String),
    File(Recent),
    /// Why there is nothing.
    Hint(&'static str),
}
impl HomeItem {
    /// Something to click on.
    pub fn live(&self) -> bool {
        !matches!(self, HomeItem::Head(_) | HomeItem::Hint(_))
    }
}

thread_local! {
    /// What can be taken back, in all windows.
    static UNDO: RefCell<Vec<Vec<Step>>> = const { RefCell::new(vec![]) };
}

pub struct Files {
    pub tabs: Vec<Tab>,
    pub tab: usize,
    closed: Vec<String>,
    count: u32,
    tx: Sender<News>,
    rx: Receiver<News>,
    tell: Option<Tell>,
    pub drives: Vec<Drive>,
    /// Nothing until somebody has looked.
    pub recent: Option<Vec<Recent>>,
    pub rooms: HashMap<u32, (u64, u64)>,
    pub kinds: RefCell<HashMap<String, String>>,
    /// The pane and the path of what gets another name.
    pub rename: Option<(u32, String)>,
    /// To be renamed as soon as it is there.
    rename_next: bool,
    /// Undo was asked for while something was still being done.
    undo_next: bool,
    pub over: Option<Over>,
    press: Option<Press>,
    pub band: Option<Band>,
    pub drop: Option<At>,
    /// Where files can be dropped in the bar at the top.
    pub crumbs: RefCell<Vec<(Rect, String)>>,
    pub cut: Vec<String>,
    pub works: Vec<Work>,
    pub note: Option<Note>,
    pub offers: Vec<String>,
    pub offer: Option<usize>,
    below: Option<(String, Vec<String>)>,
    pub peek: Peek,
    peek_stop: Option<Stop>,
    subject: String,
    token: u64,
    /// The pane whose filter is in the field.
    shown: u32,
    pub home_at: Option<usize>,
    pub side: f32,
    leaving: bool,
    pub now: i64,
}

impl Files {
    pub fn new(paths: Vec<String>) -> Files {
        let (tx, rx) = channel();
        let mut f = Files {
            tabs: vec![],
            tab: 0,
            closed: vec![],
            count: 0,
            tx,
            rx,
            tell: None,
            drives: vec![],
            recent: None,
            rooms: HashMap::new(),
            kinds: RefCell::default(),
            rename: None,
            rename_next: false,
            undo_next: false,
            over: None,
            press: None,
            band: None,
            drop: None,
            crumbs: RefCell::default(),
            cut: vec![],
            works: vec![],
            note: None,
            offers: vec![],
            offer: None,
            below: None,
            peek: Peek::default(),
            peek_stop: None,
            subject: "?".into(),
            token: 0,
            shown: 0,
            home_at: None,
            side: keep(|k| k.side),
            leaving: false,
            now: util::local_now(),
        };
        let paths = if paths.is_empty() { vec![String::new()] } else { paths };
        for p in paths {
            f.add_tab(&p);
        }
        f.tab = 0;
        f
    }
    /// A window with these folders, where the last one was.
    pub fn show(paths: Vec<String>) {
        let (place, big) = keep(|k| (k.window, k.maximized));
        let many = !win::windows().is_empty();
        let on = |x: i32, y: i32| util::monitors().iter().any(|m| x >= m.x - 40 && x < m.x + m.w - 80 && y >= m.y - 10 && y < m.y + m.h - 60);
        let at = place.map(|p| (p.0, p.1)).filter(|p| on(p.0, p.1)).map(|p| if many { (p.0 + 36, p.1 + 36) } else { p });
        let size = place.map_or((1120.0, 720.0), |p| (p.2.clamp(620.0, 4000.0), p.3.clamp(400.0, 3000.0)));
        let spec = Spec { title: "Files".into(), size, min: (560.0, 380.0), at, maximized: big && !many, ..Default::default() };
        if let Err(e) = win::open(Files::new(paths), spec) {
            eprintln!("cannot open a window: {e}");
        }
    }
    fn next(&mut self) -> u32 {
        self.count += 1;
        self.count
    }
    fn add_tab(&mut self, path: &str) -> usize {
        let p = self.fresh(path);
        self.tabs.push(Tab { panes: vec![p], on: 0 });
        self.tabs.len() - 1
    }
    /// A pane that has yet to read its folder.
    fn fresh(&mut self, path: &str) -> Pane {
        let mut p = Pane::new(self.next());
        p.path = path.into();
        p.view = keep(|k| k.view(path));
        p.hidden = keep(|k| k.hidden);
        p.state = State::Loading(Instant::now());
        p
    }

    // ---- who is who

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.tab]
    }
    pub fn pane(&self) -> &Pane {
        let t = self.tab();
        &t.panes[t.on]
    }
    fn now(&mut self) -> &mut Pane {
        let t = &mut self.tabs[self.tab];
        &mut t.panes[t.on]
    }
    fn by_id(&mut self, id: u32) -> Option<&mut Pane> {
        self.tabs.iter_mut().flat_map(|t| &mut t.panes).find(|p| p.id == id)
    }
    pub fn grid(&self, side: usize, w: f32) -> Grid {
        Grid::new(self.tab().panes[side].view.grid, w)
    }
    fn on(&self) -> usize {
        self.tab().on
    }

    // ---- reading

    fn load(&mut self, id: u32) {
        self.token += 1;
        let token = self.token;
        let hidden = keep(|k| k.hidden);
        let Some(p) = self.by_id(id) else { return };
        p.token = token;
        p.stop = None;
        p.hidden = hidden;
        if p.home() {
            p.state = State::Ready;
            p.searching = false;
            return self.look_around();
        }
        if p.deep && !p.filter.trim().is_empty() {
            return self.seek(id);
        }
        p.searching = false;
        let (path, by, down, sizes) = (p.path.clone(), p.view.by, p.view.down, p.sizes.clone());
        let read = {
            let path = path.clone();
            move || {
                disk::list(&path).map(|mut v| {
                    pane::sort(&mut v, by, down, &sizes);
                    v
                })
            }
        };
        let Some(tell) = self.tell.clone() else {
            let got = read();
            self.hear(News::List { pane: id, token, got });
            return self.hear(News::Room { pane: id, room: disk::room(&path), path });
        };
        util::thread("list", move || {
            tell.say(News::List { pane: id, token, got: read() });
            tell.say(News::Room { pane: id, room: disk::room(&path), path });
        });
        // Most folders are there before anybody could see that they were not.
        let end = Instant::now() + Duration::from_millis(12);
        while let Ok(n) = self.rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            let mine = matches!(&n, News::List { token: t, .. } if *t == token);
            self.hear(n);
            if mine {
                break;
            }
        }
    }
    /// Look for the filter in all folders below.
    fn seek(&mut self, id: u32) {
        let tell = self.tell.clone();
        let Some(p) = self.by_id(id) else { return };
        let stop = Stop::default();
        let (token, flag) = (p.token, stop.flag());
        p.stop = Some(stop);
        p.searching = true;
        p.all.clear();
        p.rows.clear();
        p.marked.clear();
        (p.at, p.from) = (None, None);
        p.state = State::Ready;
        if let Some(t) = tell {
            disk::search(p.path.clone(), Filter::new(&p.filter), p.hidden, flag, move |v, end| t.say(News::Found { pane: id, token, v, end }));
        }
    }
    /// Drives and recent files, for the sidebar and the first page.
    fn look_around(&self) {
        let known = keep(Clone::clone);
        match self.tell.clone() {
            Some(t) => {
                let u = t.clone();
                util::thread("drives", move || t.say(News::Drives(disk::drives())));
                util::thread("recent", move || u.say(News::Recent(recent::list(&known, 24))));
            }
            None => {
                let _ = self.tx.send(News::Drives(disk::drives()));
                let _ = self.tx.send(News::Recent(recent::list(&known, 24)));
            }
        }
    }
    /// Work out how much is in the folders of a list, one after the other.
    fn weigh(&mut self, id: u32) {
        let (on, tell) = (keep(|k| k.sizes), self.tell.clone());
        let Some(p) = self.by_id(id) else { return };
        p.weigh = None;
        let Some(tell) = tell.filter(|_| on && !p.deep) else { return };
        let names: Vec<(Box<str>, String)> = p.all.iter().filter(|e| e.dir && !e.link && !p.sizes.contains_key(&e.name)).map(|e| (e.name.clone(), p.path_of(e))).collect();
        if names.is_empty() {
            return;
        }
        let stop = Stop::default();
        let (flag, token) = (stop.flag(), p.token);
        p.weigh = Some(stop);
        util::thread("weigh", move || {
            for (name, path) in names {
                match disk::weigh(&path, &flag) {
                    Some((n, ..)) => tell.say(News::Size { pane: id, token, name, n }),
                    None => return,
                }
            }
        });
    }
    fn hear(&mut self, n: News) {
        match n {
            News::List { pane, token, got } => {
                let lost = {
                    let Some(p) = self.by_id(pane).filter(|p| p.token == token) else { return };
                    match got {
                        Ok(v) => {
                            p.fill(v);
                            None
                        }
                        Err(e) => {
                            let was = matches!(p.state, State::Ready);
                            p.fill(vec![]);
                            p.state = State::Failed(e);
                            (was && !p.path.is_empty()).then(|| p.path.clone())
                        }
                    }
                };
                // Somebody has deleted the folder under us.
                if let Some(path) = lost.filter(|p| !disk::exists(p)) {
                    let mut up = files::parent(&path);
                    while let Some(u) = up.filter(|u| !disk::exists(u)) {
                        up = files::parent(u);
                    }
                    let up = up.unwrap_or("").to_string();
                    if let Some(p) = self.by_id(pane) {
                        (p.path, p.watch) = (up, None);
                        self.look_at(pane);
                    }
                    return;
                }
                self.weigh(pane);
            }
            News::Found { pane, token, v, end } => {
                if let Some(p) = self.by_id(pane).filter(|p| p.token == token) {
                    if !v.is_empty() {
                        p.add(v);
                    }
                    p.searching = !end;
                }
            }
            News::Size { pane, token, name, n } => {
                if let Some(p) = self.by_id(pane).filter(|p| p.token == token) {
                    p.sizes.insert(name, n);
                }
            }
            News::Room { pane, path, room } => {
                if self.by_id(pane).is_some_and(|p| p.path == path) {
                    match room {
                        Some(r) => self.rooms.insert(pane, r),
                        None => self.rooms.remove(&pane),
                    };
                }
            }
            News::Changed(id) => {
                if self.by_id(id).is_some_and(|p| !p.deep) {
                    self.load(id);
                }
            }
            News::Drives(v) => self.drives = v,
            News::Recent(v) => self.recent = Some(v),
            News::Done(id, d) => self.finished(id, d),
            News::Peek(token, p) => {
                if token == self.token_of_peek() {
                    self.peek = p;
                }
            }
            News::Below(dir, v) => self.below = Some((dir, v)),
            News::Beside(..) => {}
        }
    }
    fn token_of_peek(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.subject.hash(&mut h);
        h.finish()
    }
    /// Begin with the folder a pane is at: watch it and read it.
    fn look_at(&mut self, id: u32) {
        let tell = self.tell.clone();
        let loose: Vec<String> = self.drives.iter().filter(|d| d.kind != DriveKind::Fixed).map(|d| d.path.to_lowercase()).collect();
        if let Some(p) = self.by_id(id) {
            p.weigh = None;
            // Watching a stick would keep it from being taken out.
            let fixed = !p.home() && !loose.iter().any(|d| p.path.to_lowercase().starts_with(d));
            p.watch = tell.filter(|_| fixed).and_then(|t| Watch::new(&p.path, move || t.say(News::Changed(id))));
        }
        self.load(id);
    }

    // ---- going somewhere

    fn stay(&self, cx: &Cx<Act>, side: usize) -> Stay {
        let p = &self.tab().panes[side];
        Stay { path: p.path.clone(), scroll: cx.view(PANE + side as u32).map_or(0.0, |v| v.1), at: p.at.and_then(|r| p.entry(r)).map(|e| e.name.to_string()) }
    }
    /// Keep in mind how far the folders are scrolled before others take their place.
    fn stash(&mut self, cx: &Cx<Act>) {
        let t = &mut self.tabs[self.tab];
        for (i, p) in t.panes.iter_mut().enumerate() {
            p.scroll = cx.view(PANE + i as u32).map(|v| v.1);
        }
    }
    fn enter(&mut self, cx: &mut Cx<Act>, side: usize, to: Stay) {
        self.forget_name(cx);
        let hidden = keep(|k| k.hidden);
        let p = &mut self.tabs[self.tab].panes[side];
        p.path = to.path;
        p.filter.clear();
        (p.deep, p.searching) = (false, false);
        p.hidden = hidden;
        p.view = keep(|k| k.view(&p.path));
        p.all.clear();
        p.rows.clear();
        p.marked.clear();
        p.sizes.clear();
        (p.at, p.from, p.reveal) = (None, None, None);
        p.want = to.at.into_iter().collect();
        p.scroll = Some(to.scroll);
        p.state = State::Loading(Instant::now());
        let id = p.id;
        let path = p.path.clone();
        self.shown = 0;
        self.home_at = None;
        self.note = None;
        if !path.is_empty() {
            data::visit(&path);
        }
        cx.turn(PANE + side as u32);
        self.look_at(id);
        // Coming back means the place that was left, not the row in the middle.
        let p = &mut self.tabs[self.tab].panes[side];
        if to.scroll > 0.0 {
            p.reveal = None;
        }
        if matches!(p.state, State::Loading(_)) {
            cx.after(T_WAIT, 300);
        }
    }
    pub fn go(&mut self, cx: &mut Cx<Act>, side: usize, path: &str, at: Option<String>) {
        if self.tab().panes[side].path.eq_ignore_ascii_case(path) {
            if let Some(n) = at {
                let p = &mut self.tabs[self.tab].panes[side];
                p.want = vec![n];
                let id = p.id;
                self.load(id);
            }
            return;
        }
        let stay = self.stay(cx, side);
        let p = &mut self.tabs[self.tab].panes[side];
        p.back.push(stay);
        if p.back.len() > 100 {
            p.back.remove(0);
        }
        p.forth.clear();
        self.enter(cx, side, Stay { path: path.into(), scroll: 0.0, at });
    }
    fn step(&mut self, cx: &mut Cx<Act>, back: bool) {
        let side = self.on();
        let stay = self.stay(cx, side);
        let p = &mut self.tabs[self.tab].panes[side];
        let Some(to) = (if back { p.back.pop() } else { p.forth.pop() }) else { return };
        if back { &mut p.forth } else { &mut p.back }.push(stay);
        self.enter(cx, side, to);
    }
    fn up(&mut self, cx: &mut Cx<Act>) {
        let p = self.pane();
        if p.home() {
            return;
        }
        let (up, name) = (files::parent(&p.path).unwrap_or("").to_string(), files::name(&p.path).to_string());
        self.go(cx, self.on(), &up, Some(name).filter(|n| !n.is_empty()));
    }
    /// Go where somebody has typed.
    fn go_typed(&mut self, cx: &mut Cx<Act>, typed: &str) {
        let t = files::tidy(typed, |v| std::env::var(v).ok());
        let here = self.pane().path.clone();
        if matches!(t.to_lowercase().as_str(), "cmd" | "wt" | "powershell" | "pwsh") && !here.is_empty() {
            return cx.job(move |_| {
                shell::terminal(&here);
                None
            });
        }
        let full = if t.contains(':') || t.starts_with(r"\\") || here.is_empty() { t.clone() } else { files::join(&here, &t) };
        let side = self.on();
        if t.is_empty() || disk::is_dir(&full) {
            self.go(cx, side, &full, None);
        } else if disk::exists(&full) {
            let (dir, name) = (files::parent(&full).unwrap_or("").to_string(), files::name(&full).to_string());
            self.go(cx, side, &dir, Some(name));
        } else {
            self.say(cx, format!("There is no “{typed}”."), true);
        }
    }
    fn turn_to(&mut self, cx: &mut Cx<Act>, i: usize) {
        if i == self.tab || i >= self.tabs.len() {
            return;
        }
        self.forget_name(cx);
        self.stash(cx);
        self.tab = i;
        self.wake_tab(cx);
    }
    /// The folders of the tab in front, which may never have been read.
    fn wake_tab(&mut self, cx: &mut Cx<Act>) {
        self.shown = 0;
        self.home_at = None;
        for i in 0..self.tab().panes.len() {
            cx.turn(PANE + i as u32);
            let p = &self.tab().panes[i];
            if p.token == 0 {
                self.look_at(p.id);
            }
        }
        cx.after(T_WAIT, 300);
    }
    fn new_tab(&mut self, cx: &mut Cx<Act>, path: &str, front: bool) {
        self.forget_name(cx);
        let i = self.add_tab(path);
        // Beside the one it comes from.
        let to = (self.tab + 1).min(i);
        let t = self.tabs.remove(i);
        self.tabs.insert(to, t);
        if front {
            self.stash(cx);
            self.tab = to;
            self.wake_tab(cx);
            if !path.is_empty() {
                data::visit(path);
            }
        }
    }
    fn close_tab(&mut self, cx: &mut Cx<Act>, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            return cx.close();
        }
        self.forget_name(cx);
        self.stash(cx);
        let t = self.tabs.remove(i);
        self.closed.push(t.panes[t.on].path.clone());
        let was = self.tab;
        if self.tab > i || self.tab == self.tabs.len() {
            self.tab -= 1;
        }
        if was == i {
            self.wake_tab(cx);
        }
    }
    fn split(&mut self, cx: &mut Cx<Act>, path: Option<String>) {
        self.forget_name(cx);
        self.stash(cx);
        if self.tab().panes.len() == 2 {
            match path {
                Some(p) => {
                    let other = 1 - self.on();
                    self.go(cx, other, &p, None);
                }
                None => {
                    let t = &mut self.tabs[self.tab];
                    // The one in use stays.
                    t.panes.remove(1 - t.on);
                    t.on = 0;
                }
            }
        } else {
            let path = path.unwrap_or_else(|| self.pane().path.clone());
            let p = self.fresh(&path);
            let id = p.id;
            self.tabs[self.tab].panes.push(p);
            self.look_at(id);
        }
        self.shown = 0;
    }

    // ---- doing something with files

    fn say(&mut self, cx: &mut Cx<Act>, text: impl Into<String>, bad: bool) {
        self.note = Some(Note { text: text.into(), bad, undo: false });
        cx.after(T_NOTE, 7000);
        cx.draw();
    }
    fn run(&mut self, cx: &mut Cx<Act>, label: impl Into<String>, kind: What, job: Job) {
        let (id, progress) = (self.next(), Arc::new(Progress::default()));
        let Some(tell) = self.tell.clone() else { return };
        self.works.push(Work { id, label: label.into(), progress: progress.clone(), since: Instant::now(), pane: self.pane().id, kind });
        ops::start(cx.window, job, progress, move |d| tell.say(News::Done(id, d)));
        cx.after(T_WORK, 250);
    }
    fn finished(&mut self, id: u32, d: Done) {
        let Some(i) = self.works.iter().position(|w| w.id == id) else { return };
        let w = self.works.remove(i);
        let failed = d.failed.filter(|f| !f.is_empty());
        let mut note = failed.map(|text| Note { text, bad: true, undo: false });
        if let (None, What::Bin(n), false) = (&note, w.kind, d.undo.is_empty()) {
            note = Some(Note { text: if n == 1 { "Moved to the Recycle Bin".into() } else { format!("{n} items moved to the Recycle Bin") }, bad: false, undo: true });
        }
        if note.is_some() {
            self.note = note;
        }
        if w.kind != What::Undo && !d.undo.is_empty() {
            UNDO.with_borrow_mut(|u| {
                u.push(d.undo);
                if u.len() > 60 {
                    u.remove(0);
                }
            });
        }
        // Whoever shows the folder it happened in chooses what is new.
        let made: Vec<(String, String)> = d.made.iter().filter_map(|m| Some((files::parent(m)?.trim_end_matches('\\').to_lowercase(), files::name(m).to_string()))).collect();
        let mut again = vec![];
        for p in self.tabs.iter_mut().flat_map(|t| &mut t.panes).filter(|p| !p.home() && !p.deep) {
            let here = p.path.trim_end_matches('\\').to_lowercase();
            let names: Vec<String> = made.iter().filter(|m| m.0 == here).map(|m| m.1.clone()).collect();
            if p.id == w.pane && !names.is_empty() {
                p.want = names;
            }
            // Those that are watched hear of it anyway, but later.
            if p.id == w.pane || p.watch.is_none() && p.token > 0 {
                again.push(p.id);
            }
        }
        again.into_iter().for_each(|id| self.load(id));
    }
    fn chosen(&self) -> Vec<String> {
        if self.pane().home() {
            vec![]
        } else {
            self.pane().chosen_paths()
        }
    }
    fn many(n: usize) -> String {
        if n == 1 {
            "1 item".into()
        } else {
            format!("{n} items")
        }
    }
    fn open(&mut self, cx: &mut Cx<Act>) {
        let side = self.on();
        let p = self.pane();
        let v: Vec<(String, bool, bool)> = p.chosen().iter().map(|e| (p.path_of(e), e.dir, e.ending().eq_ignore_ascii_case(".lnk"))).collect();
        if let [(path, dir, link)] = &v[..] {
            let to = if *dir { Some(path.clone()) } else { link.then(|| apps::link_target(path)).flatten().filter(|t| disk::is_dir(t)) };
            if let Some(to) = to {
                return self.go(cx, side, &to, None);
            }
        }
        let all: Vec<String> = v.into_iter().map(|x| x.0).collect();
        if all.len() > 15 {
            self.over = Some(Over::Sure {
                title: format!("Open {} things at once?", all.len()),
                text: "Each of them opens in a tab or a window of its own.".into(),
                label: "Open all",
                act: Act::OpenAll(all),
            });
        } else {
            self.open_all(cx, all);
        }
    }
    fn open_all(&mut self, cx: &mut Cx<Act>, all: Vec<String>) {
        for p in all {
            if disk::is_dir(&p) {
                self.new_tab(cx, &p, false);
            } else {
                cx.job(move |w| disk::open(w, &p).then_some(Act::Opened(p)));
            }
        }
    }
    fn clip(&mut self, cx: &mut Cx<Act>, cut: bool) {
        let v = self.chosen();
        if v.is_empty() {
            return;
        }
        if !clipboard::write_files(cx.window, &v, cut) {
            return self.say(cx, "Another program is using the clipboard. Try again.", true);
        }
        self.cut = if cut { v } else { vec![] };
    }
    fn paste(&mut self, cx: &mut Cx<Act>, to: &str) {
        if to.is_empty() {
            return;
        }
        if let Some((v, cut)) = clipboard::read_files(cx.window).filter(|v| !v.0.is_empty()) {
            if v.iter().any(|f| files::within(to, f) && disk::is_dir(f)) {
                return self.say(cx, "A folder can't go into itself.", true);
            }
            let label = format!("{} {}", if cut { "Moving" } else { "Copying" }, Self::many(v.len()));
            if cut {
                clipboard::clear(cx.window);
                self.cut.clear();
            }
            return self.run(cx, label, What::Other, if cut { Job::Move(v, to.into()) } else { Job::Copy(v, to.into()) });
        }
        // Text and pictures become files.
        let stamp = smooth_core::date::stamp(util::local_now());
        let path = |kind: &str, end: &str| {
            let n = files::free(&format!("{kind} {stamp}{end}"), false, |n| disk::exists(&files::join(to, n)));
            (files::join(to, &n), n)
        };
        let done = match clipboard::read(cx.window) {
            Some(Clip::Image(p)) => {
                let (at, n) = path("Picture", ".png");
                Some((n, image::save_png(std::path::Path::new(&disk::long(&at)), &p).is_ok()))
            }
            Some(Clip::Png(b)) => {
                let (at, n) = path("Picture", ".png");
                Some((n, std::fs::write(disk::long(&at), b).is_ok()))
            }
            Some(Clip::Text(t)) => {
                let (at, n) = path("Text", ".txt");
                Some((n, std::fs::write(disk::long(&at), t).is_ok()))
            }
            _ => None,
        };
        match done {
            Some((n, true)) => {
                let p = self.now();
                if p.path.eq_ignore_ascii_case(to) {
                    p.want = vec![n];
                    let id = p.id;
                    self.load(id);
                }
            }
            Some((_, false)) => self.say(cx, "This can't be written here.", true),
            None => self.say(cx, "There is nothing to paste.", false),
        }
    }
    fn undo(&mut self, cx: &mut Cx<Act>) {
        self.note = None;
        match UNDO.with_borrow_mut(Vec::pop) {
            Some(s) => self.run(cx, "Undoing", What::Undo, Job::Undo(s)),
            None => self.say(cx, "There is nothing to undo.", false),
        }
    }
    fn land(&mut self, cx: &mut Cx<Act>, v: Vec<String>, to: String, copy: bool) {
        let label = format!("{} {}", if copy { "Copying" } else { "Moving" }, Self::many(v.len()));
        self.run(cx, label, What::Other, if copy { Job::Copy(v, to) } else { Job::Move(v, to) });
    }

    // ---- names

    fn rename(&mut self, cx: &mut Cx<Act>) {
        let p = self.pane();
        let v: Vec<(String, String, bool)> = p.chosen().iter().map(|e| (p.path_of(e), e.name.to_string(), e.dir)).collect();
        match &v[..] {
            [] => {}
            [(path, name, dir)] => {
                let (id, at) = (p.id, p.at);
                self.rename = Some((id, path.clone()));
                self.now().reveal = at;
                cx.set_text(NAME, name);
                cx.focus(Some(NAME));
                // The ending mostly stays.
                let stem = if *dir { name.as_str() } else { files::split(name).0 };
                if let Some(t) = cx.io.fields.get_mut(&NAME) {
                    (t.anchor, t.caret) = (0, stem.chars().count());
                }
            }
            _ => {
                let r = Rename::default();
                for (f, s) in [(FIND, ""), (WITH, ""), (FORM, &*r.form), (FIRST, "1")] {
                    cx.set_text(f, s);
                }
                self.over = Some(Over::Rename(Batch { of: v, ..Default::default() }));
                self.plan(cx);
                cx.focus(Some(FIND));
            }
        }
    }
    /// The new names of many files.
    fn plan(&mut self, cx: &Cx<Act>) {
        let r =
            Rename { find: cx.text(FIND), with: cx.text(WITH), form: Some(cx.text(FORM)).filter(|f| !f.trim().is_empty()).unwrap_or("*".into()), first: cx.text(FIRST).trim().parse().unwrap_or(1) };
        let names: std::collections::HashSet<String> = self.pane().all.iter().map(|e| e.name.to_lowercase()).collect();
        if let Some(Over::Rename(b)) = &mut self.over {
            b.new = b.of.iter().enumerate().map(|(i, (_, n, d))| r.of(n, *d, i)).collect();
            let own: std::collections::HashSet<String> = b.of.iter().map(|x| x.1.to_lowercase()).collect();
            b.bad = files::clashes(&b.new, |n| {
                let n = n.to_lowercase();
                names.contains(&n) && !own.contains(&n)
            });
        }
    }
    /// Take the name that was typed. False if it cannot be.
    fn take_name(&mut self, cx: &mut Cx<Act>) -> bool {
        let Some((id, path)) = self.rename.clone() else { return true };
        let new = cx.text(NAME).trim().trim_end_matches('.').to_string();
        let old = files::name(&path).to_string();
        self.rename = None;
        if new.is_empty() || new == old {
            return true;
        }
        if let Some(why) = files::wrong(&new) {
            self.say(cx, why, true);
            return false;
        }
        let there = files::parent(&path).map(|d| files::join(d, &new));
        if new.to_lowercase() != old.to_lowercase() && there.is_some_and(|t| disk::exists(&t)) {
            self.say(cx, format!("There is already something called “{new}”."), true);
            return false;
        }
        self.run(cx, "Renaming", What::Other, Job::Rename(vec![(path, new)]));
        if let Some(w) = self.works.last_mut() {
            w.pane = id;
        }
        true
    }
    fn forget_name(&mut self, cx: &mut Cx<Act>) {
        self.rename = None;
        self.rename_next = false;
        if cx.io.focus.is_some() {
            cx.focus(None);
        }
        if matches!(self.over, Some(Over::Path)) {
            self.over = None;
        }
    }
    fn make(&mut self, cx: &mut Cx<Act>, folder: bool) {
        let dir = self.pane().path.clone();
        if dir.is_empty() {
            return;
        }
        let name = files::free(if folder { "New folder" } else { "New text file.txt" }, folder, |n| disk::exists(&files::join(&dir, n)));
        if self.pane().deep || !self.pane().filter.is_empty() {
            self.filter(cx, "", false);
        }
        self.rename_next = true;
        self.run(cx, "Making it", What::Other, if folder { Job::Folder(dir, name) } else { Job::File(dir, name) });
    }

    // ---- finding

    fn filter(&mut self, cx: &mut Cx<Act>, s: &str, deep: bool) {
        let p = self.now();
        let (id, was) = (p.id, p.deep && !p.filter.trim().is_empty());
        p.filter = s.into();
        p.deep = deep;
        p.scroll = Some(0.0);
        let search = deep && !s.trim().is_empty();
        if search {
            // Not for every letter of a word.
            cx.after(T_SEARCH, 140);
        } else if was {
            p.stop = None;
            p.searching = false;
            p.all.clear();
            p.rows.clear();
            p.marked.clear();
            self.load(id);
        } else {
            p.show();
            if !p.rows.is_empty() && !s.is_empty() && p.chosen().is_empty() {
                p.at = None;
            }
        }
        if cx.io.focus != Some(FILTER) || cx.text(FILTER) != s {
            cx.set_text(FILTER, s);
        }
    }
    fn edit_path(&mut self, cx: &mut Cx<Act>, text: Option<&str>) {
        self.over = Some(Over::Path);
        cx.set_text(PATH, text.unwrap_or(&self.pane().path));
        if text.is_none() {
            if let Some(t) = cx.io.fields.get_mut(&PATH) {
                t.select_all();
            }
        }
        cx.focus(Some(PATH));
        self.offer = None;
        self.suggest(cx, text.is_some());
    }
    /// Folders that what was typed may mean.
    fn suggest(&mut self, cx: &Cx<Act>, typed: bool) {
        const MOST: usize = 9;
        let t = cx.text(PATH);
        let often = || keep(|k| k.pins.iter().cloned().chain(k.often(util::now(), 60)).collect::<Vec<_>>());
        self.offer = None;
        if !typed || t.trim().is_empty() {
            self.offers = often().into_iter().take(MOST).collect();
            return;
        }
        let full = files::tidy(&t, |v| std::env::var(v).ok());
        let Some(cut) = t.trim().ends_with('\\').then(|| full.trim_end_matches('\\').len()).or(full.rfind('\\')).filter(|_| t.contains(['\\', '/'])) else {
            let mut v: Vec<(i32, String)> = often().into_iter().chain(self.drives.iter().map(|d| d.path.clone())).filter_map(|p| Some((files::fits(&t, &p)?, p))).collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.0));
            v.dedup_by(|a, b| a.1 == b.1);
            self.offers = v.into_iter().take(MOST).map(|x| x.1).collect();
            return;
        };
        let (dir, rest) = (full[..cut].to_string() + "\\", full.get(cut + 1..).unwrap_or("").to_lowercase());
        match &self.below {
            Some((d, v)) if *d == dir => {
                let mut fit: Vec<&String> = v.iter().filter(|n| n.to_lowercase().contains(&rest)).collect();
                fit.sort_by_key(|n| !n.to_lowercase().starts_with(&rest));
                self.offers = fit.into_iter().take(MOST).map(|n| files::join(&dir, n)).collect();
            }
            _ => {
                let hidden = keep(|k| k.hidden);
                if let Some(tell) = self.tell.clone() {
                    util::thread("below", move || {
                        let v = disk::folders(&dir, hidden);
                        tell.say(News::Below(dir, v));
                    });
                }
            }
        }
    }

    // ---- menus

    fn row_menu(&self) -> Vec<Item<Act>> {
        let p = self.pane();
        let v = p.chosen();
        let Some(e) = v.first() else { return self.empty_menu() };
        let (one, path) = (v.len() == 1, p.path_of(e));
        let mut m = vec![Item::new(g::WINDOW, if one { "Open".into() } else { format!("Open {}", Self::many(v.len())) }, Act::Open).keys("Enter")];
        if one && e.dir {
            m.push(Item::new(g::ADD, "Open in a new tab", Act::GoNew(path.clone())).keys("Ctrl+Enter"));
            m.push(Item::new(g::SPLIT, "Open beside this", Act::GoOther(path.clone())));
        } else if one {
            m.push(Item::new(g::APPS, "Open with…", Act::OpenWith));
        }
        if one && p.deep {
            m.push(Item::new(g::FOLDER, "Go to its folder", Act::Reveal(path.clone())));
        }
        m.push(Item::line());
        m.push(Item::new(g::CUT, "Cut", Act::Cut).keys("Ctrl+X"));
        m.push(Item::new(g::COPY, "Copy", Act::Copy).keys("Ctrl+C"));
        if one && e.dir && clipboard::has_files() {
            m.push(Item::new(g::PASTE, "Paste into it", Act::PasteInto(path.clone())));
        }
        m.push(Item::new(g::LINK, if one { "Copy its path" } else { "Copy their paths" }, Act::CopyPath(p.chosen_paths())).keys("Ctrl+Shift+C"));
        m.push(Item::line());
        m.push(Item::new(g::RENAME, if one { "Rename" } else { "Rename all…" }, Act::Rename).keys("F2"));
        m.push(Item::new(g::DELETE, "Delete", Act::Delete).keys("Del").bad());
        m.push(Item::line());
        if one && e.dir {
            m.push(if self.pinned(&path) { Item::new(g::UNPIN, "Unpin from the sidebar", Act::Unpin(path.clone())) } else { Item::new(g::PIN, "Pin to the sidebar", Act::Pin(path.clone())) });
            m.push(Item::new(g::TERMINAL, "Open a terminal here", Act::Terminal(path.clone())));
        }
        if v.iter().any(|e| ops::is_archive(&e.name) && !e.dir) {
            m.push(Item::new(g::ZIP, "Extract here", Act::Unzip));
        }
        m.push(Item::new(g::ZIP, "Compress to a zip file", Act::Zip));
        m.push(Item::line());
        m.push(Item::new(g::INFO, "Properties", Act::Props(p.chosen_paths())).keys("Alt+Enter"));
        m.push(Item::new(g::MORE, "More from Windows…", Act::Native));
        m
    }
    fn empty_menu(&self) -> Vec<Item<Act>> {
        let p = self.pane();
        let mut m = vec![
            Item::new(g::NEW_FOLDER, "New folder", Act::NewFolder).keys("Ctrl+Shift+N"),
            Item::new(g::DOCUMENT, "New text file", Act::NewFile),
            Item::new(g::PASTE, "Paste", Act::Paste).keys("Ctrl+V"),
            Item::line(),
        ];
        m.extend(self.orders());
        m.push(Item::line());
        m.push(Item::new(g::TERMINAL, "Open a terminal here", Act::Terminal(p.path.clone())));
        m.push(if self.pinned(&p.path) { Item::new(g::UNPIN, "Unpin this folder", Act::Unpin(p.path.clone())) } else { Item::new(g::PIN, "Pin this folder", Act::Pin(p.path.clone())).keys("Ctrl+D") });
        m.push(Item::new(g::INFO, "Properties", Act::Props(vec![p.path.clone()])));
        m.push(Item::new(g::MORE, "More from Windows…", Act::Native));
        m
    }
    fn orders(&self) -> Vec<Item<Act>> {
        let (s, v) = (self.on(), self.pane().view);
        let mut m = vec![Item::heading("Sort by")];
        m.extend([(By::Name, "Name"), (By::Time, "Date"), (By::Kind, "Type"), (By::Size, "Size")].map(|(b, l)| Item::choice(l, v.by == b, Act::By(s, b))));
        m.push(Item::choice("The other way round", v.down != v.by.down(), Act::Order(!v.down)));
        m
    }
    fn place_menu(&self, path: &str) -> Vec<Item<Act>> {
        let p = path.to_string();
        let mut m = vec![
            Item::new(g::FOLDER, "Open", Act::Go(p.clone())),
            Item::new(g::ADD, "Open in a new tab", Act::GoNew(p.clone())),
            Item::new(g::SPLIT, "Open beside this", Act::GoOther(p.clone())),
            Item::new(g::WINDOW, "Open in a new window", Act::Window(p.clone())),
            Item::line(),
        ];
        if clipboard::has_files() {
            m.push(Item::new(g::PASTE, "Paste into it", Act::PasteInto(p.clone())));
        }
        m.push(Item::new(g::LINK, "Copy its path", Act::CopyPath(vec![p.clone()])));
        m.push(Item::new(g::TERMINAL, "Open a terminal here", Act::Terminal(p.clone())));
        m.push(if self.pinned(path) { Item::new(g::UNPIN, "Unpin from the sidebar", Act::Unpin(p.clone())) } else { Item::new(g::PIN, "Pin to the sidebar", Act::Pin(p.clone())) });
        m.push(Item::new(g::INFO, "Properties", Act::Props(vec![p])));
        m
    }
    pub fn pinned(&self, path: &str) -> bool {
        keep(|k| k.pins.iter().any(|p| p.eq_ignore_ascii_case(path)))
    }

    // ---- choosing with the keys

    fn walk(&mut self, cx: &mut Cx<Act>, k: Key) -> bool {
        let side = self.on();
        let Some((r, ..)) = cx.view(PANE + side as u32) else { return false };
        let gr = self.grid(side, r.w);
        let grid = self.pane().view.grid;
        if self.pane().home() {
            let n = self.home_items(r.w).0.iter().filter(|i| i.1.live()).count();
            let at = self.home_at;
            self.home_at = match k.vk {
                VK_DOWN | VK_RIGHT => Some(at.map_or(0, |a| (a + 1).min(n.saturating_sub(1)))),
                VK_UP | VK_LEFT => Some(at.map_or(0, |a| a.saturating_sub(1))),
                _ => return false,
            };
            return true;
        }
        let p = self.now();
        let n = p.rows.len();
        if n == 0 {
            return false;
        }
        let at = p.at.filter(|a| *a < n);
        let page = ((r.h / gr.h) as usize).max(1) * gr.cols;
        let last = n - 1;
        let to = match (k.vk, at) {
            (VK_LEFT | VK_RIGHT, _) if !grid => return false,
            (VK_DOWN | VK_UP | VK_RIGHT | VK_LEFT, None) => 0,
            (VK_DOWN, Some(a)) if a + gr.cols <= last => a + gr.cols,
            (VK_DOWN, Some(a)) => {
                if a / gr.cols < last / gr.cols {
                    last
                } else {
                    a
                }
            }
            (VK_UP, Some(a)) => {
                if a >= gr.cols {
                    a - gr.cols
                } else {
                    a
                }
            }
            (VK_RIGHT, Some(a)) => (a + 1).min(last),
            (VK_LEFT, Some(a)) => a.saturating_sub(1),
            (VK_NEXT, a) => (a.unwrap_or(0) + page).min(last),
            (VK_PRIOR, a) => a.unwrap_or(0).saturating_sub(page),
            (VK_HOME, _) => 0,
            (VK_END, _) => last,
            _ => return false,
        };
        if k.ctrl && !k.shift {
            p.at = Some(to);
        } else {
            p.choose(to, false, k.shift);
        }
        p.reveal = Some(to);
        // From the filter into the list: from now on the keys are about the files. Typing goes back.
        if cx.io.focus == Some(FILTER) {
            cx.focus(None);
        }
        true
    }

    // ---- where things are

    pub fn lay(&self, (w, h): (f32, f32)) -> Lay {
        let status = rect(0.0, h - 32.0, w, 32.0);
        let (top, end) = (TABS + BAR, status.y);
        let side = if w >= 640.0 { rect(0.0, top, self.side.clamp(150.0, (w * 0.4).max(150.0)), end - top) } else { rect(0.0, top, 0.0, end - top) };
        let mut mid = rect(side.right(), top, w - side.right() - 8.0, end - top);
        let two = self.tab().panes.len() == 2;
        let peek = (keep(|k| k.preview) && !self.pane().home() && mid.w >= if two { 900.0 } else { 600.0 }).then(|| {
            let r = mid.cut_right(272.0);
            mid.cut_right(8.0);
            r
        });
        let panes = if two {
            let half = (mid.w - 8.0) / 2.0;
            vec![rect(mid.x, mid.y, half, mid.h), rect(mid.x + half + 8.0, mid.y, half, mid.h)]
        } else {
            vec![mid]
        };
        let lists = panes
            .iter()
            .zip(&self.tab().panes)
            .map(|(r, p)| {
                let mut r = *r;
                r.cut_top(if two { 30.0 } else { 0.0 } + if p.home() || p.view.grid { 0.0 } else { HEAD });
                r
            })
            .collect();
        Lay { side, panes, lists, peek, status }
    }
    pub fn tab_rects(&self, w: f32) -> Vec<Rect> {
        let room = w - 140.0 - 8.0 - 40.0 - 40.0;
        let each = (room / self.tabs.len() as f32).clamp(44.0, 210.0);
        (0..self.tabs.len()).map(|i| rect(8.0 + i as f32 * each, 7.0, each - 4.0, 32.0)).collect()
    }
    pub fn side_items(&self) -> Vec<(f32, f32, SideItem)> {
        let mut v = vec![];
        let mut y = 4.0;
        let mut add = |h: f32, i: SideItem| {
            v.push((y, h, i));
            y += h;
        };
        add(32.0, SideItem::Place { path: String::new(), label: "Home".into(), glyph: g::HOME });
        add(30.0, SideItem::Head("Pinned"));
        let known = data::known();
        for p in keep(|k| k.pins.clone()) {
            let glyph = match known.iter().position(|k| k.eq_ignore_ascii_case(&p)) {
                Some(i) => [g::DESKTOP, g::DOWNLOAD, g::DOCUMENT, g::PICTURE, g::MUSIC, g::VIDEO][i.min(5)],
                None if files::name(&p).starts_with("OneDrive") => g::CLOUD,
                None if files::parent(&p).is_none() => g::DRIVE,
                None => g::FOLDER,
            };
            let n = files::name(&p);
            add(32.0, SideItem::Place { label: if n.is_empty() { p.clone() } else { n.into() }, path: p, glyph });
        }
        add(30.0, SideItem::Head("Drives"));
        (0..self.drives.len()).for_each(|i| add(42.0, SideItem::Drive(i)));
        add(12.0, SideItem::Head(""));
        add(32.0, SideItem::Place { path: BIN.into(), label: "Recycle Bin".into(), glyph: g::BIN });
        v
    }
    /// The first page: where everything is, and how high it is.
    pub fn home_items(&self, w: f32) -> (Vec<(Rect, HomeItem)>, f64) {
        let (x, room) = (16.0, (w - 40.0).max(180.0));
        let mut v = vec![];
        let mut y = 8.0;
        let mut part = |title: &'static str, mut all: Vec<HomeItem>, each: f32, h: f32, lines: usize| {
            if all.is_empty() {
                return;
            }
            v.push((rect(x, y, room, 30.0), HomeItem::Head(title)));
            y += 36.0;
            let cols = ((room + 10.0) / (each + 10.0)).floor().max(1.0) as usize;
            let cw = (room + 10.0) / cols as f32 - 10.0;
            all.truncate(cols * lines);
            let n = all.len();
            for (i, it) in all.into_iter().enumerate() {
                v.push((rect(x + (i % cols) as f32 * (cw + 10.0), y + (i / cols) as f32 * (h + 10.0), cw, h), it));
            }
            y += n.div_ceil(cols) as f32 * (h + 10.0) + 12.0;
        };
        match self.recent.as_deref() {
            // Otherwise nobody would know that it is there.
            Some([]) => part("Recents", vec![HomeItem::Hint("Files you open here or save in your folders show up here.")], room, 24.0, 1),
            Some(v) => part("Recents", v.iter().cloned().map(HomeItem::File).collect(), 260.0, 48.0, 4),
            None => {}
        }
        part("Drives", (0..self.drives.len()).map(HomeItem::Drive).collect(), 240.0, 72.0, 9);
        part("Folders you use a lot", keep(|k| k.often(util::now(), 8)).into_iter().map(HomeItem::Folder).collect(), 200.0, 52.0, 9);
        (v, y as f64 + 8.0)
    }
    /// What files that are dropped at a place would go into.
    fn target(&self, cx: &Cx<Act>, x: f32, y: f32) -> Option<(At, String)> {
        let lay = self.lay(cx.io.size);
        if let Some(i) = self.tab_rects(cx.io.size.0).iter().position(|r| r.contains(x, y)) {
            let t = &self.tabs[i];
            return Some((At::Tab(i), t.panes[t.on].path.clone()));
        }
        if let Some((i, c)) = self.crumbs.borrow().iter().enumerate().find(|(_, c)| c.0.contains(x, y)) {
            return Some((At::Crumb(i), c.1.clone()));
        }
        if lay.side.contains(x, y) {
            let at = (y - lay.side.y) + cx.view(SIDE).map_or(0.0, |v| v.1 as f32);
            return match self.side_items().iter().enumerate().find(|(_, i)| at >= i.0 && at < i.0 + i.1) {
                Some((n, (_, _, SideItem::Place { path, .. }))) if !path.is_empty() => Some((At::Side(n), path.clone())),
                Some((n, (_, _, SideItem::Drive(d)))) => Some((At::Side(n), self.drives[*d].path.clone())),
                _ => Some((At::Pins, String::new())),
            };
        }
        let side = lay.panes.iter().position(|r| r.contains(x, y))?;
        let p = &self.tab().panes[side];
        if p.home() {
            return None;
        }
        let l = lay.lists[side];
        if l.contains(x, y) {
            let at = (y - l.y) as f64 + cx.view(PANE + side as u32).map_or(0.0, |v| v.1);
            if let Some(row) = self.grid(side, l.w).row(x - l.x, at, p.rows.len()) {
                if p.entry(row).is_some_and(|e| e.dir) {
                    return Some((At::Row(side, row), p.path_at(row)?));
                }
            }
        }
        (!p.deep).then(|| (At::Pane(side), p.path.clone()))
    }
    fn stretch(&mut self, cx: &mut Cx<Act>, x: f32, y: f32) {
        let Some(b) = &mut self.band else { return };
        let id = PANE + b.side as u32;
        let Some((r, scroll, _)) = cx.view(id) else { return };
        b.b = (x - r.x, (y - r.y) as f64 + scroll);
        let p = &mut self.tabs[self.tab].panes[b.side];
        let gr = Grid::new(p.view.grid, r.w);
        // Rows are as wide as the list, so there only the height counts.
        let (a, z) = if p.view.grid { (b.a, b.b) } else { ((0.0, b.a.1), (r.w, b.b.1)) };
        if b.before.len() == p.marked.len() {
            p.band(&b.before, gr.touched(a, z, p.rows.len()).into_iter());
        }
        let past = if y < r.y { y - r.y } else { (y - r.bottom()).max(0.0) };
        if past != 0.0 {
            cx.scroll(id, scroll + (past as f64 * 0.6).clamp(-60.0, 60.0), false);
            cx.after(T_BAND, 30);
        }
        cx.draw();
    }

    /// After whatever has happened: everything that follows from it.
    fn settle(&mut self, cx: &mut Cx<Act>) {
        let (id, on) = (self.pane().id, self.on());
        if self.shown != id {
            self.shown = id;
            let f = self.pane().filter.clone();
            cx.set_text(FILTER, &f);
            cx.title(&format!("{} – Files", self.pane().title()));
        }
        for i in 0..self.tab().panes.len() {
            let body = PANE + i as u32;
            let h = cx.view(body).map_or(400.0, |v| v.0.h) as f64;
            let w = self.lay(cx.io.size).lists[i].w;
            let at = cx.view(body).map_or(0.0, |v| v.1);
            let gr = self.grid(i, w);
            let p = &mut self.tabs[self.tab].panes[i];
            // Nothing to scroll to before it is there.
            if matches!(p.state, State::Loading(_)) {
                continue;
            }
            let back = p.scroll.take();
            if let Some(s) = back {
                cx.scroll(body, s, false);
            }
            if let Some(r) = p.reveal.take() {
                let (y, now) = (gr.at(r).1, back.unwrap_or(at));
                if y < now + 2.0 || y + gr.h as f64 > now + h {
                    let to = if back.is_some() || (y - now).abs() > h * 1.6 {
                        y - h / 2.0 + gr.h as f64 / 2.0
                    } else if y < now + 2.0 {
                        y - pane::TOP
                    } else {
                        y + gr.h as f64 - h + pane::TOP
                    };
                    cx.scroll(body, to.max(0.0), back.is_none());
                }
            }
        }
        if self.rename_next && self.pane().want.is_empty() && self.works.is_empty() && self.pane().chosen().len() == 1 {
            self.rename_next = false;
            self.rename(cx);
        }
        if self.undo_next && self.works.is_empty() {
            self.undo_next = false;
            self.do_it(cx, Act::Undo);
        }
        // What the preview is about.
        let p = &self.tab().panes[on];
        let subject = if p.home() {
            String::new()
        } else {
            match (p.sum().0, p.chosen().first()) {
                (1, Some(e)) => format!("{}|{}|{}", p.path_of(e), e.time, e.size),
                (0, _) => String::new(),
                (n, _) => format!("*{n}"),
            }
        };
        if subject != self.subject {
            self.subject = subject;
            self.peek_stop = None;
            self.peek = Peek::default();
            if self.subject.contains('|') {
                cx.after(T_PEEK, 70);
            }
        }
        if self.works.is_empty() && self.leaving {
            self.leaving = false;
            cx.close();
        }
        cx.draw();
    }
    /// Find out more about what is chosen.
    fn learn(&mut self) {
        let p = self.pane();
        let v = p.chosen();
        let [e] = &v[..] else { return };
        let (path, dir, link, size, ending) = (p.path_of(e), e.dir, e.link, e.size, e.ending().to_string());
        let token = self.token_of_peek();
        let stop = Stop::default();
        let flag = stop.flag();
        self.peek_stop = Some(stop);
        let find = move || {
            let mut k = Peek { path, ..Default::default() };
            if dir {
                if !link {
                    k.inside = disk::weigh(&k.path, &flag);
                }
            } else if !disk::away(&k.path) {
                k.facts = disk::facts(&k.path);
                if !crate::pics::shows(&ending) && size > 0 && !ops::is_archive(&ending) {
                    k.lines = disk::peek(&k.path);
                }
            }
            (!flag.load(SeqCst)).then_some(k)
        };
        match self.tell.clone() {
            Some(t) => util::thread("peek", move || {
                if let Some(k) = find() {
                    t.say(News::Peek(token, k));
                }
            }),
            None => {
                if let Some(k) = find() {
                    self.hear(News::Peek(token, k));
                }
            }
        }
    }
    /// The answers that have come in by now.
    fn listen(&mut self, cx: &mut Cx<Act>) {
        let (mut sizes, mut below) = (vec![], false);
        let mut noted = false;
        while let Ok(n) = self.rx.try_recv() {
            match n {
                News::Beside(x, y, now, v) => {
                    let dir = files::parent(&now).unwrap_or("").to_string();
                    let items = v.into_iter().take(60).map(|n| {
                        let p = files::join(&dir, &n);
                        Item::choice(n, p.eq_ignore_ascii_case(&now), Act::Go(p))
                    });
                    let items: Vec<_> = items.collect();
                    if !items.is_empty() {
                        cx.menu_at(x, y, items);
                    }
                    continue;
                }
                News::Size { pane, .. } => sizes.push(pane),
                News::Below(..) => below = true,
                News::Done(..) => noted = true,
                _ => {}
            }
            self.hear(n);
        }
        sizes.sort_unstable();
        sizes.dedup();
        for id in sizes {
            if let Some(p) = self.by_id(id).filter(|p| p.view.by == By::Size) {
                p.resort();
            }
        }
        if below && matches!(self.over, Some(Over::Path)) {
            self.suggest(cx, true);
        }
        if noted && self.note.is_some() {
            cx.after(T_NOTE, 7000);
        }
        self.settle(cx);
    }
    /// Without a window: everything that would come later comes now.
    pub fn offline(&mut self, chosen: &[&str]) {
        for i in 0..self.tab().panes.len() {
            let id = self.tab().panes[i].id;
            self.load(id);
        }
        self.look_around();
        while let Ok(n) = self.rx.try_recv() {
            self.hear(n);
        }
        let p = self.now();
        let rows: Vec<usize> = (0..p.rows.len()).filter(|r| p.entry(*r).is_some_and(|e| chosen.contains(&&*e.name))).collect();
        rows.iter().for_each(|r| p.choose(*r, true, false));
        self.subject = "x".into();
        self.learn();
    }
}

pub const TABS: f32 = 43.0;
pub const BAR: f32 = 46.0;
pub const HEAD: f32 = 30.0;
/// Shown by Explorer, which knows all about it.
pub const BIN: &str = "shell:RecycleBinFolder";
pub struct Lay {
    pub side: Rect,
    pub panes: Vec<Rect>,
    /// The part of each pane that scrolls.
    pub lists: Vec<Rect>,
    pub peek: Option<Rect>,
    pub status: Rect,
}

impl App for Files {
    type A = Act;
    fn draw(&self, ui: &mut Ui<Act>) {
        crate::view::draw(self, ui);
    }
    fn body(&self, id: u32, ui: &mut Ui<Act>, top: f64) {
        crate::view::body(self, id, ui, top);
    }
    fn has_over(&self) -> bool {
        self.over.is_some()
    }
    fn over(&self, ui: &mut Ui<Act>) {
        crate::view::over(self, ui);
    }
    fn opened(&mut self, cx: &mut Cx<Act>) {
        self.tell = Some(Tell(self.tx.clone(), cx.waker()));
        self.look_around();
        self.wake_tab(cx);
        self.settle(cx);
    }
    fn woken(&mut self, cx: &mut Cx<Act>) {
        self.listen(cx);
    }
    fn changed(&mut self, cx: &mut Cx<Act>) {
        self.now = util::local_now();
        cx.draw();
    }
    fn activated(&mut self, cx: &mut Cx<Act>, on: bool) {
        self.now = util::local_now();
        if on {
            if !self.cut.is_empty() && !clipboard::has_files() {
                self.cut.clear();
            }
            self.look_around();
            // Nobody has told us what happened there in the meantime.
            let old: Vec<u32> = self.tab().panes.iter().filter(|p| !p.home() && p.watch.is_none() && p.token > 0 && !p.deep).map(|p| p.id).collect();
            old.into_iter().for_each(|id| self.load(id));
        } else if matches!(self.over, Some(Over::Path)) {
            self.over = None;
            cx.focus(None);
        }
        self.settle(cx);
    }
    fn called(&mut self, cx: &mut Cx<Act>, what: &str) {
        let v: Vec<String> = what.lines().map(str::to_string).collect();
        if v.iter().any(|a| a == "--quit") {
            // All windows, and each may still say that it has to finish something.
            return smooth_kit::win::windows().into_iter().for_each(|w| unsafe {
                let _ = PostMessageW(Some(util::hwnd(w)), WM_CLOSE, WPARAM(0), LPARAM(0));
            });
        }
        let v = places(&v);
        if v.is_empty() {
            return cx.job(|_| {
                Files::show(vec![]);
                None
            });
        }
        for (dir, name) in v {
            self.new_tab(cx, &dir, true);
            if let Some(n) = name {
                self.go(cx, 0, &dir, Some(n));
            }
        }
        let w = cx.window;
        cx.job(move |_| {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::*;
                if IsIconic(util::hwnd(w)).as_bool() {
                    let _ = ShowWindow(util::hwnd(w), SW_RESTORE);
                }
            }
            win::take_keys(w);
            None
        });
        self.settle(cx);
    }
    fn placed(&mut self, cx: &mut Cx<Act>, at: (i32, i32, i32, i32)) {
        let (max, size) = (cx.io.maximized, cx.io.size);
        data::change(|k| {
            k.maximized = max;
            if !max {
                k.window = Some((at.0, at.1, size.0, size.1));
            }
        });
    }
    fn closing(&mut self, cx: &mut Cx<Act>) -> bool {
        if !self.works.is_empty() {
            self.leaving = true;
            self.note = Some(Note { text: "Still at work. The window closes when that is done.".into(), bad: false, undo: false });
            cx.draw();
            return false;
        }
        let tabs = self.tabs.iter().map(|t| t.panes[t.on].path.clone()).collect();
        data::change(|k| k.tabs = tabs);
        true
    }
    fn timer(&mut self, cx: &mut Cx<Act>, id: usize) {
        match id {
            T_PEEK => self.learn(),
            T_NOTE if !self.leaving => self.note = None,
            T_SEARCH => {
                let id = self.pane().id;
                self.load(id);
            }
            T_BAND => {
                if let Some((x, y)) = cx.io.pointer {
                    return self.stretch(cx, x, y);
                }
            }
            T_HOVER => {
                if let Some(At::Tab(i)) = self.drop {
                    self.turn_to(cx, i);
                }
            }
            T_WORK if !self.works.is_empty() => cx.after(T_WORK, 120),
            _ => {}
        }
        self.settle(cx);
    }
    fn typed(&mut self, cx: &mut Cx<Act>, s: &str) {
        match (&self.over, s) {
            (Some(Over::Look), " ") => self.over = None,
            (Some(_), _) => return,
            (None, " ") => return self.act(cx, Act::Look),
            // On the first page there is nothing to filter, but much to go to.
            (None, _) if self.pane().home() => return self.edit_path(cx, Some(s)),
            (None, _) => {
                let t = self.pane().filter.clone() + s;
                cx.set_text(FILTER, &t);
                cx.focus(Some(FILTER));
                let deep = self.pane().deep;
                self.filter(cx, &t, deep);
            }
        }
        self.settle(cx);
    }
    fn edited(&mut self, cx: &mut Cx<Act>, field: u32) {
        match field {
            FILTER => {
                let (t, deep) = (cx.text(FILTER), self.pane().deep);
                self.filter(cx, &t, deep);
            }
            PATH => self.suggest(cx, true),
            FIND | WITH | FORM | FIRST => self.plan(cx),
            _ => {}
        }
        self.settle(cx);
    }
    fn entered(&mut self, cx: &mut Cx<Act>, field: u32) {
        match field {
            FILTER => {
                let p = self.now();
                if p.chosen().is_empty() && !p.rows.is_empty() {
                    p.choose(0, false, false);
                }
                cx.focus(None);
                self.open(cx);
            }
            PATH => {
                let to = self.offer.and_then(|i| self.offers.get(i).cloned());
                let t = cx.text(PATH);
                self.over = None;
                cx.focus(None);
                match to {
                    Some(p) => self.go(cx, self.on(), &p, None),
                    None => {
                        // Half a name is enough if it is clear what it means.
                        let known = t.contains(['\\', '/', ':']) || self.offers.is_empty();
                        let first = self.offers.first().cloned();
                        match first.filter(|_| !known && !t.trim().is_empty()) {
                            Some(p) => self.go(cx, self.on(), &p, None),
                            None => self.go_typed(cx, &t),
                        }
                    }
                }
            }
            NAME => {
                self.take_name(cx);
                cx.focus(None);
            }
            _ => self.act(cx, Act::Do),
        }
        self.settle(cx);
    }
    fn left(&mut self, cx: &mut Cx<Act>, field: u32, escaped: bool) {
        match field {
            FILTER if escaped => self.filter(cx, "", false),
            PATH if escaped || cx.io.focus.is_some() => self.over = None,
            NAME if escaped => self.rename = None,
            NAME => {
                self.take_name(cx);
            }
            FIND | WITH | FORM | FIRST if escaped => self.over = None,
            _ => {}
        }
        self.settle(cx);
    }
    fn wheel(&mut self, cx: &mut Cx<Act>, notches: f32, ctrl: bool) -> bool {
        if ctrl && self.over.is_none() && !self.pane().home() {
            if self.pane().view.grid != (notches > 0.0) {
                self.act(cx, Act::View(notches > 0.0));
            }
            return true;
        }
        false
    }
    fn key(&mut self, cx: &mut Cx<Act>, k: Key) -> bool {
        let done = self.keys(cx, k);
        if done {
            self.settle(cx);
        }
        done
    }
    fn mouse(&mut self, cx: &mut Cx<Act>, m: &Mouse<Act>) -> bool {
        let r = self.pointer(cx, m);
        self.settle(cx);
        r
    }
    fn drag_over(&mut self, cx: &mut Cx<Act>, d: Option<&drag::Over>) -> drag::Effect {
        let was = self.drop.take();
        let mut e = drag::Effect::None;
        if let Some((d, (at, to))) = d.and_then(|d| Some((d, self.target(cx, d.x, d.y)?))) {
            e = match &at {
                At::Pins if d.files.iter().all(|f| disk::is_dir(f)) => drag::Effect::Link,
                At::Pins => drag::Effect::None,
                _ if to == BIN => drag::Effect::Move,
                _ => match pane::drop_copies(&d.files, &to, d.ctrl, d.shift) {
                    Some(true) => drag::Effect::Copy,
                    Some(false) => drag::Effect::Move,
                    None => drag::Effect::None,
                },
            };
            // Resting on a tab brings it to the front.
            if matches!(at, At::Tab(_)) && was.as_ref() != Some(&at) {
                cx.after(T_HOVER, 550);
            }
            if e != drag::Effect::None || matches!(at, At::Tab(_)) {
                self.drop = Some(at);
            }
        }
        if self.drop != was {
            cx.draw();
        }
        e
    }
    fn dropped(&mut self, cx: &mut Cx<Act>, d: drag::Over, _: drag::Effect) {
        self.drop = None;
        let Some((at, to)) = self.target(cx, d.x, d.y) else { return self.settle(cx) };
        if at == At::Pins {
            data::change(|k| d.files.iter().for_each(|f| k.pins.push(f.clone())));
        } else if to == BIN {
            let n = d.files.len();
            self.run(cx, "Deleting", What::Bin(n), Job::Bin(d.files));
        } else if let Some(copy) = pane::drop_copies(&d.files, &to, d.ctrl, d.shift) {
            if d.right {
                cx.menu(vec![Item::new(g::COPY, "Copy here", Act::Drop(d.files.clone(), to.clone(), true)), Item::new(g::CUT, "Move here", Act::Drop(d.files, to, false))]);
            } else {
                if let At::Pane(s) | At::Row(s, _) = at {
                    self.tabs[self.tab].on = s;
                }
                self.land(cx, d.files, to, copy);
            }
        }
        self.settle(cx);
    }
    fn act(&mut self, cx: &mut Cx<Act>, a: Act) {
        self.do_it(cx, a);
        self.settle(cx);
    }
}

impl Files {
    fn pointer(&mut self, cx: &mut Cx<Act>, m: &Mouse<Act>) -> bool {
        use MouseKind::*;
        match m.kind {
            Drag => return self.dragged(cx, m),
            Up => {
                match self.press.take() {
                    Some(Press::Row { side, row, only: true, .. }) => self.tabs[self.tab].panes[side].choose(row, false, false),
                    Some(Press::Side) => data::change(|k| k.side = self.side),
                    _ => {}
                }
                self.band = None;
                return false;
            }
            _ => {}
        }
        if self.over.is_some() {
            if m.kind == Down && matches!(self.over, Some(Over::Path)) {
                self.over = None;
                if let Some(Act::Suggest(i)) = m.at {
                    self.do_it(cx, Act::Suggest(i));
                }
                return true;
            }
            // Beside the card means: never mind.
            if m.kind == Down && m.at == Some(Act::Shut) && !matches!(self.over, Some(Over::Rename(_))) {
                self.over = None;
                return true;
            }
            return false;
        }
        let lay = self.lay(cx.io.size);
        let first = matches!(m.kind, Down | Double);
        if first && lay.side.w > 0.0 && (m.x - lay.side.right()).abs() < 4.0 && m.y > lay.side.y && m.y < lay.side.bottom() {
            self.press = Some(Press::Side);
            return true;
        }
        if let Some(s) = lay.panes.iter().position(|r| r.contains(m.x, m.y)) {
            if self.on() != s {
                self.tabs[self.tab].on = s;
                self.shown = 0;
            }
        }
        match (m.kind, &m.at) {
            (Middle, Some(Act::Tab(i))) => self.close_tab(cx, *i),
            (Middle, Some(Act::Go(p))) => {
                let p = p.clone();
                self.new_tab(cx, &p, false);
            }
            (Middle, Some(Act::Row(s, r))) => {
                let p = &self.tab().panes[*s];
                if let Some(path) = p.entry(*r).filter(|e| e.dir).map(|e| p.path_of(e)) {
                    self.new_tab(cx, &path, false);
                }
            }
            (Middle, _) => {}
            (Right, Some(Act::Row(s, r))) => {
                let p = &mut self.tabs[self.tab].panes[*s];
                if !p.is_marked(*r) {
                    p.choose(*r, false, false);
                }
                let v = self.row_menu();
                if m.shift {
                    self.do_it(cx, Act::Native)
                } else {
                    cx.menu(v)
                }
            }
            (Right, Some(Act::Tab(i))) => {
                let t = &self.tabs[*i];
                let path = t.panes[t.on].path.clone();
                cx.menu(vec![
                    Item::new(g::ADD, "New tab", Act::NewTab).keys("Ctrl+T"),
                    Item::new(g::COPY, "Duplicate", Act::GoNew(path.clone())),
                    Item::new(g::WINDOW, "Open in a new window", Act::Window(path)),
                    Item::line(),
                    Item::new(g::HISTORY, "Open the last closed tab", Act::Reopen).keys("Ctrl+Shift+T"),
                    Item::new(g::CLOSE, "Close the others", Act::CloseOthers(*i)),
                    Item::new(g::CLOSE, "Close", Act::CloseTab(*i)).keys("Ctrl+W"),
                ])
            }
            (Right, Some(Act::Go(p))) if !p.is_empty() => cx.menu(self.place_menu(p)),
            (Right, Some(Act::File(p))) => cx.menu(vec![
                Item::new(g::WINDOW, "Open", Act::File(p.clone())),
                Item::new(g::FOLDER, "Go to its folder", Act::Reveal(p.clone())),
                Item::new(g::LINK, "Copy its path", Act::CopyPath(vec![p.clone()])),
                Item::new(g::INFO, "Properties", Act::Props(vec![p.clone()])),
                Item::line(),
                Item::new(g::CLOSE, "Remove from Recents", Act::Forget(p.clone())),
                Item::new(g::HISTORY, "Clear Recents", Act::ForgetAll),
            ]),
            (Right, None) => {
                if lay.lists.iter().any(|r| r.contains(m.x, m.y)) && !self.pane().home() && !matches!(self.pane().state, State::Failed(_)) {
                    self.now().clear();
                    if m.shift {
                        self.do_it(cx, Act::Native)
                    } else {
                        cx.menu(self.empty_menu())
                    }
                }
            }
            (Right, _) => {}
            (_, Some(Act::Tab(i))) => {
                let i = *i;
                self.turn_to(cx, i);
                self.press = Some(Press::Tab(i));
                return true;
            }
            (Double, Some(Act::Row(s, r))) if !m.ctrl && !m.shift => {
                self.tabs[self.tab].panes[*s].choose(*r, false, false);
                self.open(cx);
                return true;
            }
            (_, Some(Act::Row(s, r))) => {
                let p = &mut self.tabs[self.tab].panes[*s];
                let only = p.is_marked(*r) && !m.ctrl && !m.shift;
                if !only {
                    p.choose(*r, m.ctrl, m.shift);
                }
                self.press = Some(Press::Row { side: *s, row: *r, x: m.x, y: m.y, only });
                return true;
            }
            (_, None) => {
                if let Some((s, (x, y))) = lay.lists.iter().position(|r| r.contains(m.x, m.y)).filter(|s| !self.tab().panes[*s].home()).zip(m.body.map(|b| (b.1, b.2))) {
                    let p = &mut self.tabs[self.tab].panes[s];
                    if !m.ctrl && !m.shift {
                        p.clear();
                    }
                    self.band = Some(Band { side: s, a: (x, y), b: (x, y), before: p.marked.clone() });
                    return true;
                }
            }
            _ => {}
        }
        false
    }
    fn dragged(&mut self, cx: &mut Cx<Act>, m: &Mouse<Act>) -> bool {
        match self.press {
            Some(Press::Row { side, row, x, y, .. }) if (m.x - x).abs().max((m.y - y).abs()) > 4.0 => {
                self.press = None;
                let Some((r, scroll, _)) = cx.view(PANE + side as u32) else { return true };
                let p = &self.tab().panes[side];
                let Some(e) = p.entry(row) else { return true };
                // Beside the name of a row somebody wants to choose, not to carry.
                let name = r.x + 8.0 + 44.0 + cx.kit.gfx.shared.measure(&e.name, 13.0, 400, None).0;
                if p.view.grid || x < name || p.chosen().len() > 1 {
                    let v = p.chosen_paths();
                    if !v.is_empty() {
                        cx.job(move |w| {
                            drag::take(w, &v);
                            None
                        });
                    }
                } else {
                    let a = (x - r.x, (y - r.y) as f64 + scroll);
                    let n = p.marked.len();
                    self.band = Some(Band { side, a, b: a, before: vec![false; n] });
                    self.stretch(cx, m.x, m.y);
                }
            }
            Some(Press::Tab(i)) => {
                // It changes places with the one whose middle it has passed.
                let r = self.tab_rects(cx.io.size.0);
                let to = r.iter().position(|r| m.x < r.right() + 2.0).unwrap_or(r.len() - 1);
                if to != i && (m.x - r[to].cx()).signum() == (to as f32 - i as f32).signum() {
                    let t = self.tabs.remove(i);
                    self.tabs.insert(to, t);
                    self.tab = to;
                    self.press = Some(Press::Tab(to));
                }
            }
            Some(Press::Side) => self.side = m.x.clamp(150.0, 420.0),
            _ if self.band.is_some() => self.stretch(cx, m.x, m.y),
            _ => {}
        }
        true
    }
    fn keys(&mut self, cx: &mut Cx<Act>, k: Key) -> bool {
        let focus = cx.io.focus;
        match &self.over {
            Some(Over::Path) => {
                let n = self.offers.len();
                match k.vk {
                    VK_DOWN if n > 0 => self.offer = Some(self.offer.map_or(0, |i| (i + 1) % n)),
                    VK_UP if n > 0 => self.offer = Some(self.offer.map_or(n - 1, |i| (i + n - 1) % n)),
                    VK_TAB if n > 0 => {
                        let p = self.offers[self.offer.unwrap_or(0)].clone();
                        cx.set_text(PATH, &files::join(&p, ""));
                        self.suggest(cx, true);
                    }
                    _ => return false,
                }
                return true;
            }
            Some(Over::Look) if matches!(k.vk, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END) => {
                // The next one, whichever way the folder is shown.
                let vk = if self.pane().view.grid {
                    k.vk
                } else {
                    match k.vk {
                        VK_LEFT => VK_UP,
                        VK_RIGHT => VK_DOWN,
                        v => v,
                    }
                };
                return self.walk(cx, Key { vk, ctrl: false, shift: false, alt: false });
            }
            Some(Over::Rename(_)) if k.vk == VK_TAB => {
                let all = [FIND, WITH, FORM, FIRST];
                let i = all.iter().position(|f| focus == Some(*f)).unwrap_or(0);
                cx.focus(Some(all[(i + if k.shift { 3 } else { 1 }) % 4]));
                return true;
            }
            Some(_) => {
                match k.vk {
                    VK_ESCAPE => self.over = None,
                    VK_RETURN if matches!(self.over, Some(Over::Look)) => self.do_it(cx, Act::Open),
                    VK_RETURN => self.do_it(cx, Act::Do),
                    _ => return false,
                }
                return true;
            }
            None => {}
        }
        if focus == Some(NAME) {
            // On to the next one.
            if k.vk == VK_TAB {
                let side = self.on();
                let at = self.pane().at;
                self.take_name(cx);
                cx.focus(None);
                self.rename = None;
                if let Some(a) = at {
                    let to = if k.shift { a.saturating_sub(1) } else { (a + 1).min(self.pane().rows.len().saturating_sub(1)) };
                    self.tabs[self.tab].panes[side].choose(to, false, false);
                    self.rename(cx);
                }
                return true;
            }
            return false;
        }
        let act = match k.vk {
            VK_ESCAPE if self.note.is_some() => Act::Dismiss,
            VK_ESCAPE if !self.pane().filter.is_empty() => Act::ClearFilter,
            VK_ESCAPE => {
                self.cut.clear();
                self.now().clear();
                return true;
            }
            VK_RETURN if k.alt => Act::Props(Some(self.chosen()).filter(|c| !c.is_empty()).unwrap_or_else(|| vec![self.pane().path.clone()])),
            VK_RETURN if self.pane().home() => {
                let w = cx.view(PANE).map_or(600.0, |v| v.0.w);
                let at = self.home_at;
                let v = self.home_items(w).0;
                match at.and_then(|a| v.into_iter().filter(|i| i.1.live()).nth(a)).map(|i| i.1) {
                    Some(HomeItem::Drive(d)) => Act::Go(self.drives[d].path.clone()),
                    Some(HomeItem::Folder(p)) => Act::Go(p),
                    Some(HomeItem::File(r)) => Act::File(r.path),
                    _ => return false,
                }
            }
            VK_RETURN if k.ctrl => match self.pane().chosen()[..] {
                [e] if e.dir => Act::GoNew(self.pane().path_of(e)),
                _ => Act::Open,
            },
            VK_RETURN if k.shift => match self.pane().chosen()[..] {
                [e] if e.dir => Act::Window(self.pane().path_of(e)),
                _ => Act::Open,
            },
            VK_RETURN => Act::Open,
            VK_BACK | VK_XBUTTON1 | VK_BROWSER_BACK if k.vk != VK_BACK => Act::Back,
            VK_XBUTTON2 | VK_BROWSER_FORWARD => Act::Forth,
            VK_LEFT if k.alt => Act::Back,
            VK_RIGHT if k.alt => Act::Forth,
            VK_UP if k.alt => Act::Up,
            // The filter is still being typed, wherever the keyboard is.
            VK_BACK if !self.pane().home() && !self.pane().filter.is_empty() => {
                let mut t = self.pane().filter.clone();
                t.pop();
                let deep = self.pane().deep;
                cx.set_text(FILTER, &t);
                cx.focus(Some(FILTER));
                self.filter(cx, &t, deep);
                return true;
            }
            VK_BACK => Act::Up,
            VK_F1 => Act::Keys,
            VK_F2 => Act::Rename,
            VK_F5 => Act::Refresh,
            VK_F3 => Act::Deep,
            VK_F6 | VK_TAB if !k.ctrl && !k.alt => {
                if self.tab().panes.len() < 2 {
                    return false;
                }
                let t = &mut self.tabs[self.tab];
                t.on = 1 - t.on;
                self.shown = 0;
                return true;
            }
            VK_TAB if k.ctrl => {
                let n = self.tabs.len();
                Act::Tab((self.tab + if k.shift { n - 1 } else { 1 }) % n)
            }
            VK_DELETE if k.shift => Act::Erase,
            VK_DELETE => Act::Delete,
            VK_SPACE if k.ctrl => {
                let p = self.now();
                if let Some(a) = p.at {
                    p.choose(a, true, false);
                }
                return true;
            }
            VK_APPS | VK_F10 if k.vk == VK_APPS || k.shift => {
                let v = if self.pane().home() { return false } else { self.row_menu() };
                let side = self.on();
                let at = cx.view(PANE + side as u32).zip(self.pane().at).map(|((r, s, _), a)| {
                    let (x, y) = self.grid(side, r.w).at(a);
                    (r.x + x + 40.0, r.y + (y - s) as f32 + 26.0)
                });
                match at {
                    Some((x, y)) => cx.menu_at(x, y, v),
                    None => cx.menu_at(cx.io.size.0 / 2.0, 140.0, v),
                }
                return true;
            }
            _ if k.ctrl && k.alt => return false,
            VIRTUAL_KEY(c @ 0x30..=0x5a) if k.ctrl => match (c as u8 as char, k.shift) {
                ('C', false) => Act::Copy,
                ('C', true) => Act::CopyPath(Some(self.chosen()).filter(|c| !c.is_empty()).unwrap_or_else(|| vec![self.pane().path.clone()])),
                ('X', _) => Act::Cut,
                ('V', _) => Act::Paste,
                ('Z', _) => Act::Undo,
                ('A', false) => Act::All,
                ('I', _) => Act::Invert,
                ('T', false) => Act::NewTab,
                ('T', true) => Act::Reopen,
                ('W', _) => Act::CloseTab(self.tab),
                ('N', false) => Act::Window(self.pane().path.clone()),
                ('N', true) => Act::NewFolder,
                ('L', _) => Act::EditPath,
                ('F', true) => Act::Deep,
                ('F', false) if !self.pane().home() => {
                    cx.focus(Some(FILTER));
                    return true;
                }
                ('H', _) => Act::Hidden,
                ('P', _) => Act::Preview,
                ('E', _) => Act::Split,
                ('D', _) => {
                    let p = self.pane().path.clone();
                    if p.is_empty() {
                        return false;
                    }
                    if self.pinned(&p) {
                        Act::Unpin(p)
                    } else {
                        Act::Pin(p)
                    }
                }
                ('1', _) => Act::View(false),
                ('2', _) => Act::View(true),
                _ => return false,
            },
            VIRTUAL_KEY(0x44) if k.alt => Act::EditPath,
            _ if k.alt => return false,
            _ => return self.walk(cx, k),
        };
        self.do_it(cx, act);
        true
    }
    fn do_it(&mut self, cx: &mut Cx<Act>, a: Act) {
        let side = self.on();
        let here = self.pane().path.clone();
        match a {
            Act::Tab(i) => self.turn_to(cx, i),
            Act::CloseTab(i) => self.close_tab(cx, i),
            Act::CloseOthers(i) => {
                self.turn_to(cx, i);
                self.stash(cx);
                let t = self.tabs.remove(i);
                self.closed.extend(self.tabs.drain(..).map(|t| t.panes[t.on].path.clone()));
                self.tabs = vec![t];
                self.tab = 0;
                self.shown = 0;
            }
            Act::NewTab => self.new_tab(cx, "", true),
            Act::Reopen => {
                if let Some(p) = self.closed.pop() {
                    self.new_tab(cx, &p, true);
                }
            }
            Act::Window(p) => cx.job(move |_| {
                Files::show(vec![p]);
                None
            }),
            Act::Go(p) if p == BIN => cx.job(|_| {
                util::open(BIN);
                None
            }),
            Act::Go(p) => self.go(cx, side, &p, None),
            Act::GoNew(p) => self.new_tab(cx, &p, true),
            Act::GoOther(p) => self.split(cx, Some(p)),
            Act::Back => self.step(cx, true),
            Act::Forth => self.step(cx, false),
            Act::Up => self.up(cx),
            Act::Refresh => {
                let p = self.now();
                p.sizes.clear();
                let id = p.id;
                self.look_at(id);
                self.look_around();
            }
            Act::Row(..) => {}
            Act::EditPath => self.edit_path(cx, None),
            Act::Suggest(i) => {
                if let Some(p) = self.offers.get(i).cloned() {
                    self.over = None;
                    self.go(cx, side, &p, None);
                }
            }
            Act::Beside(p) => {
                if let (Some(t), Some(r)) = (self.tell.clone(), cx.io.under) {
                    let hidden = keep(|k| k.hidden);
                    util::thread("beside", move || {
                        let v = disk::folders(files::parent(&p).unwrap_or(""), hidden);
                        t.say(News::Beside(r.x, r.bottom() + 4.0, p, v));
                    });
                }
            }
            Act::By(s, by) => {
                self.tabs[self.tab].on = s;
                let v = self.pane().view;
                self.set_view(View { by, down: if v.by == by { !v.down } else { by.down() }, ..v });
            }
            Act::Order(down) => {
                let v = self.pane().view;
                self.set_view(View { down, ..v });
            }
            Act::View(grid) => {
                let v = self.pane().view;
                self.now().reveal = self.pane().at;
                self.set_view(View { grid, ..v });
                cx.turn(PANE + side as u32);
            }
            Act::Split => self.split(cx, None),
            Act::Preview => data::change(|k| k.preview = !k.preview),
            Act::New => cx.menu_below(vec![
                Item::new(g::NEW_FOLDER, "Folder", Act::NewFolder).keys("Ctrl+Shift+N"),
                Item::new(g::DOCUMENT, "Text file", Act::NewFile),
                Item::line(),
                Item::new(g::ADD, "Tab", Act::NewTab).keys("Ctrl+T"),
                Item::new(g::WINDOW, "Window", Act::Window(here)).keys("Ctrl+N"),
            ]),
            Act::More => {
                let (hidden, sizes, resume, usual) = keep(|k| (k.hidden, k.sizes, k.resume, k.usual == self.pane().view));
                let mut m = if here.is_empty() { vec![] } else { self.orders() };
                if !here.is_empty() {
                    m.push(Item::line());
                    m.push(Item::choice("Show every folder like this", usual, Act::Usual));
                }
                m.extend([
                    Item::choice("Hidden files", hidden, Act::Hidden).keys("Ctrl+H"),
                    Item::choice("Sizes of folders", sizes, Act::Sizes),
                    Item::choice("Go on where I left off", resume, Act::Resume),
                    Item::line(),
                    Item::new(g::UNDO, "Undo", Act::Undo).keys("Ctrl+Z"),
                ]);
                if !here.is_empty() {
                    m.push(Item::new(g::WINDOW, "Open in Windows Explorer", Act::Explorer(here)));
                }
                m.push(Item::new(g::KEYBOARD, "Keyboard shortcuts", Act::Keys).keys("F1"));
                cx.menu_below(m);
            }
            Act::Deep => {
                if here.is_empty() {
                    return self.edit_path(cx, Some(""));
                }
                let (f, deep) = (self.pane().filter.clone(), !self.pane().deep);
                self.filter(cx, &f, deep);
                cx.focus(Some(FILTER));
            }
            Act::ClearFilter => {
                self.filter(cx, "", false);
                if cx.io.focus == Some(FILTER) {
                    cx.focus(None);
                }
            }
            Act::Open => {
                self.over = None;
                self.open(cx);
            }
            Act::OpenAll(v) => self.open_all(cx, v),
            Act::OpenWith => {
                if let Some(p) = self.chosen().into_iter().next() {
                    cx.job(move |w| {
                        shell::open_with(w, &p);
                        None
                    });
                }
            }
            Act::File(p) => cx.job(move |w| disk::open(w, &p).then_some(Act::Opened(p))),
            Act::Opened(p) => {
                if recent::fits(&p) {
                    data::change(|k| k.open(&p, util::now()));
                    self.look_around();
                }
            }
            Act::Forget(p) => {
                data::change(|k| k.forget(&p, util::now()));
                self.look_around();
            }
            Act::ForgetAll => {
                data::change(|k| k.forget_all(util::now()));
                self.look_around();
            }
            Act::Reveal(p) => {
                let (dir, name) = (files::parent(&p).unwrap_or("").to_string(), files::name(&p).to_string());
                if dir.eq_ignore_ascii_case(&here) {
                    self.filter(cx, "", false);
                }
                self.go(cx, side, &dir, Some(name));
            }
            Act::Cut => self.clip(cx, true),
            Act::Copy => self.clip(cx, false),
            Act::CopyPath(v) => {
                clipboard::write(cx.window, &Clip::Text(v.join("\r\n")));
                self.say(cx, if v.len() == 1 { "The path is copied." } else { "The paths are copied." }, false);
            }
            Act::Paste => self.paste(cx, &here),
            Act::PasteInto(p) => self.paste(cx, &p),
            Act::Rename => self.rename(cx),
            Act::Delete => {
                let v = self.chosen();
                if !v.is_empty() {
                    self.run(cx, format!("Deleting {}", Self::many(v.len())), What::Bin(v.len()), Job::Bin(v));
                }
            }
            Act::Erase => {
                let v = self.chosen();
                let what = match &v[..] {
                    [] => return,
                    [p] => format!("“{}”", files::name(p)),
                    _ => Self::many(v.len()),
                };
                self.over =
                    Some(Over::Sure { title: format!("Delete {what} for good?"), text: "It won't go to the Recycle Bin and can't be undone.".into(), label: "Delete for good", act: Act::EraseNow(v) });
            }
            Act::EraseNow(v) => self.run(cx, format!("Deleting {}", Self::many(v.len())), What::Other, Job::Erase(v)),
            Act::Zip => {
                let v = self.chosen();
                if let Some(first) = v.first() {
                    let dir = files::parent(first).unwrap_or(&here).to_string();
                    let stem = if v.len() == 1 {
                        if disk::is_dir(first) { files::name(first) } else { files::split(files::name(first)).0 }.to_string()
                    } else {
                        Some(files::name(&here)).filter(|n| !n.is_empty()).unwrap_or("Files").to_string()
                    };
                    let name = files::free(&format!("{stem}.zip"), false, |n| disk::exists(&files::join(&dir, n)));
                    self.run(cx, format!("Compressing to {name}"), What::Pack, Job::Zip(v, files::join(&dir, &name)));
                }
            }
            Act::Unzip => {
                for p in self.chosen().into_iter().filter(|p| ops::is_archive(p)) {
                    let dir = files::parent(&p).unwrap_or(&here).to_string();
                    self.run(cx, format!("Extracting {}", files::name(&p)), What::Pack, Job::Unzip(p, dir));
                }
            }
            Act::Pin(p) => data::change(|k| k.pins.push(p)),
            Act::Unpin(p) => data::change(|k| k.pins.retain(|x| !x.eq_ignore_ascii_case(&p))),
            Act::Terminal(p) => cx.job(move |_| {
                shell::terminal(&p);
                None
            }),
            Act::Props(v) if v.iter().all(|p| !p.is_empty()) => cx.job(move |w| {
                let _ = shell::properties(w, &v);
                None
            }),
            Act::Props(_) => {}
            Act::Native => {
                let v = self.chosen();
                cx.job(move |w| {
                    let _ = shell::menu(w, &v, &here, false);
                    None
                });
            }
            Act::Explorer(p) => cx.job(move |_| {
                shell::explorer(&p);
                None
            }),
            Act::NewFolder => self.make(cx, true),
            Act::NewFile => self.make(cx, false),
            Act::All => self.now().all_marked(true),
            Act::Invert => self.now().invert(),
            Act::Look => {
                if self.pane().chosen().len() == 1 {
                    self.over = Some(Over::Look);
                }
            }
            Act::Hidden => {
                data::change(|k| k.hidden = !k.hidden);
                let on = keep(|k| k.hidden);
                for p in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
                    p.hidden = on;
                    p.show();
                }
            }
            Act::Sizes => {
                data::change(|k| k.sizes = !k.sizes);
                let ids: Vec<u32> = self.tab().panes.iter().map(|p| p.id).collect();
                for id in ids {
                    if let Some(p) = self.by_id(id) {
                        p.sizes.clear();
                    }
                    self.weigh(id);
                }
            }
            Act::Resume => data::change(|k| k.resume = !k.resume),
            Act::Usual => {
                let v = self.pane().view;
                data::change(|k| {
                    k.usual = v;
                    k.views.clear();
                });
            }
            Act::Keys => self.over = Some(Over::Keys),
            Act::Stop(id) => {
                if let Some(w) = self.works.iter().find(|w| w.id == id) {
                    w.progress.stop.store(true, SeqCst);
                }
            }
            Act::Undo if !self.works.is_empty() => self.undo_next = true,
            Act::Undo => self.undo(cx),
            Act::Dismiss => self.note = None,
            Act::Shut => {
                self.over = None;
                if cx.io.focus.is_some() {
                    cx.focus(None);
                }
            }
            Act::Do => match self.over.take() {
                Some(Over::Sure { act, .. }) => self.do_it(cx, act),
                Some(Over::Rename(b)) => {
                    if b.bad.iter().any(Option::is_some) {
                        self.over = Some(Over::Rename(b));
                        return;
                    }
                    let v: Vec<(String, String)> = b.of.into_iter().zip(b.new).filter(|(o, n)| o.1 != *n).map(|(o, n)| (o.0, n)).collect();
                    cx.focus(None);
                    if !v.is_empty() {
                        self.run(cx, format!("Renaming {}", Self::many(v.len())), What::Other, Job::Rename(v));
                    }
                }
                _ => {}
            },
            Act::Drop(v, to, copy) => self.land(cx, v, to, copy),
            Act::Min => cx.minimize(),
            Act::Max => cx.maximize(),
            Act::Close => cx.close(),
        }
    }
    fn set_view(&mut self, v: View) {
        let path = self.pane().path.clone();
        let p = self.now();
        let sort = (p.view.by, p.view.down) != (v.by, v.down);
        p.view = v;
        if sort {
            p.resort();
            p.reveal = p.at;
        }
        data::change(|k| k.set_view(&path, v));
    }
}

/// Folders from the words the program was started with; a file means its folder.
pub fn places(args: &[String]) -> Vec<(String, Option<String>)> {
    args.iter()
        .filter(|a| !a.starts_with("--") && !a.trim().is_empty())
        .filter_map(|a| {
            // Windows turns `"C:\"` into `C:"`.
            let p = files::tidy(a.trim_end_matches('"'), |v| std::env::var(v).ok());
            if disk::is_dir(&p) {
                Some((p, None))
            } else {
                disk::exists(&p).then(|| (files::parent(&p).unwrap_or("").to_string(), Some(files::name(&p).to_string())))
            }
        })
        .collect()
}

/// Only for pictures without a window.
impl Files {
    pub fn set_up(&mut self, what: &str, io: &mut smooth_kit::ui::Io) {
        let other = std::env::var("FILES_OTHER").unwrap_or_default();
        match what {
            "grid" => self.now().view.grid = true,
            "split" => {
                let p = self.fresh(&other);
                self.tabs[self.tab].panes.push(p);
            }
            "tabs" => {
                self.add_tab(&other);
                self.add_tab("");
            }
            "small" => io.size = (580.0, 420.0),
            _ => {}
        }
    }
    pub fn set_over(&mut self, what: &str, io: &mut smooth_kit::ui::Io) {
        let mut set = |f: u32, s: &str| {
            let mut t = smooth_kit::TextBox::default();
            t.set(s);
            io.fields.insert(f, t);
        };
        match what {
            "keys" => self.over = Some(Over::Keys),
            "look" => self.over = Some(Over::Look),
            "sure" => {
                self.over =
                    Some(Over::Sure {
                        title: "Delete “Report.docx” for good?".into(), text: "It won't go to the Recycle Bin and can't be undone.".into(), label: "Delete for good", act: Act::Shut
                    })
            }
            "path" => {
                set(PATH, "doc");
                io.focus = Some(PATH);
                self.offers = keep(|k| k.pins.clone());
                self.offer = Some(1);
                self.over = Some(Over::Path);
            }
            "rename" => {
                let p = self.pane();
                let of: Vec<(String, String, bool)> = p.chosen().iter().map(|e| (p.path_of(e), e.name.to_string(), e.dir)).collect();
                let r = Rename { form: "Holiday ##".into(), ..Default::default() };
                set(FORM, &r.form);
                set(FIRST, "1");
                let new: Vec<String> = of.iter().enumerate().map(|(i, o)| r.of(&o.1, o.2, i)).collect();
                let mut bad = files::clashes(&new, |_| false);
                if let Some(b) = bad.last_mut() {
                    *b = Some("already taken");
                }
                self.over = Some(Over::Rename(Batch { of, new, bad }));
            }
            "name" => {
                if let Some(p) = self.chosen().first() {
                    set(NAME, files::name(p));
                    io.focus = Some(NAME);
                    self.rename = Some((self.pane().id, p.clone()));
                }
            }
            "note" => self.note = Some(Note { text: "3 items moved to the Recycle Bin".into(), bad: false, undo: true }),
            _ => {}
        }
    }
}
