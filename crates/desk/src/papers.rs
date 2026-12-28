//! The window with the wallpapers: the library, the screens, and the schedule.
use crate::data::{self, today, Papers};
use crate::engine;
use smooth_core::papers::{self as plan, Scene, Source};
use smooth_core::{date, i18n};
use smooth_kit::ui::{Io, Tone};
use smooth_kit::{ask, drag, g, rect, win, App, Color, Cx, Item, Key, Kind, Mouse, MouseKind, Rect, Role, Spec, Ui};
use smooth_platform::image::Pixels;
use smooth_platform::util::{self, local_now};
use smooth_platform::wallpaper::{self, Screen};
use std::cell::Cell;
use std::path::Path;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub fn thumbnail(path: &str) -> Option<Pixels> {
    smooth_platform::apps::preview(path, 460)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    All,
    Starred,
    Folder(String),
    Schedule,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Go(Page),
    AddFolder,
    Folder(String),
    Forget(String),
    /// Which screen a picture goes on.
    Target(Option<String>),
    Put(String),
    PutOn(String, String),
    Star(String),
    Show(String),
    Scene(String),
    TakeOver,
    On,
    Next,
    AddScene,
    Drop(usize),
    Day(usize, usize),
    Sources(usize),
    Source(usize, Source),
    PickFolder(usize),
    Times(usize),
    Every(usize, u32),
    Shuffle(usize),
    Each(usize),
    Min,
    Max,
    Close,
}

pub struct Window {
    page: Page,
    papers: Papers,
    /// The pictures of the page.
    list: Vec<String>,
    counts: Vec<usize>,
    all: usize,
    screens: Vec<Screen>,
    target: Option<String>,
    slideshow: Option<(Vec<String>, u32)>,
    scanned: bool,
    now: i64,
    h24: bool,
}
thread_local! {
    static WINDOW: Cell<isize> = const { Cell::new(0) };
}
const GRID: u32 = 1;
const SCENES: u32 = 2;
const SIDE: u32 = 3;
const SIDEBAR: f32 = 216.0;
const TOP: f32 = 176.0;
const GAP: f32 = 12.0;
const CARD: f32 = 146.0;
const MINUTE: usize = 1;
/// Fields of a scene: its start and its name.
fn fields(i: usize) -> (u32, u32) {
    (100 + i as u32 * 2, 101 + i as u32 * 2)
}
const EVERY: [(u32, &str); 9] = [
    (0, "Only once"),
    (1, "Every minute"),
    (5, "Every 5 minutes"),
    (15, "Every 15 minutes"),
    (30, "Every 30 minutes"),
    (60, "Every hour"),
    (180, "Every 3 hours"),
    (360, "Every 6 hours"),
    (1440, "Every day"),
];
fn every(m: u32) -> String {
    EVERY.iter().find(|e| e.0 == m).map_or_else(|| format!("Every {m} minutes"), |e| e.1.into())
}
fn name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.into(), |n| n.to_string_lossy().into_owned())
}
fn label(s: &Source) -> (char, String) {
    match s {
        Source::All => (g::PICTURE, "All pictures".into()),
        Source::Starred => (g::STARRED, "Starred".into()),
        Source::Folder(f) => (g::FOLDER, name(f)),
        Source::Picture(p) => (g::PICTURE, name(p)),
    }
}

pub fn showing() -> bool {
    WINDOW.get() != 0
}
pub fn show() {
    if showing() {
        win::take_keys(WINDOW.get());
        return;
    }
    begin();
    let at = data::desk(|d| d.window);
    let size = at.map_or((1060.0, 700.0), |a| (a.2 as f32 / 100.0, a.3 as f32 / 100.0));
    match win::open(Window::new(), Spec { title: "Wallpapers".into(), size, min: (760.0, 480.0), at: at.map(|a| (a.0, a.1)), ..Default::default() }) {
        Ok(w) => WINDOW.set(w),
        Err(e) => eprintln!("cannot open the wallpapers: {e}"),
    }
}
/// The first time: the folder Windows has been using, the user's own, and the ones that come with Windows.
fn begin() {
    if data::desk(|d| d.papers.begun) {
        return;
    }
    let mut dirs = wallpaper::slideshow().map_or(vec![], |s| s.0);
    let var = |v: &str, p: &str| std::env::var_os(v).map(|h| Path::new(&h).join(p));
    for d in [var("USERPROFILE", r"Pictures\Wallpapers"), var("WINDIR", r"Web\Wallpaper")].into_iter().flatten() {
        let d = d.to_string_lossy().into_owned();
        if Path::new(&d).is_dir() && !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    data::change(|d| (d.papers.folders, d.papers.begun) = (dirs, true));
    engine::scan();
}
fn colour(c: Color, i: usize) -> Color {
    let (h, s, l) = c.hsl();
    // Far apart from each other, as long as there are not many.
    Color::from_hsl(h + i as f32 * 137.5, s.clamp(0.45, 0.75), l.clamp(0.55, 0.7))
}

impl Window {
    fn new() -> Window {
        let mut w =
            Window { page: Page::All, papers: Papers::default(), list: vec![], counts: vec![], all: 0, screens: vec![], target: None, slideshow: None, scanned: false, now: local_now(), h24: true };
        w.renew();
        w
    }
    fn renew(&mut self) {
        self.papers = data::desk(|d| d.papers.clone());
        self.scanned = engine::scanned();
        self.screens = engine::screens();
        self.slideshow = wallpaper::slideshow().filter(|_| !self.papers.on);
        self.now = local_now();
        if self.target.as_ref().is_some_and(|t| !self.screens.iter().any(|s| s.id == *t)) {
            self.target = None;
        }
        self.fill();
    }
    fn fill(&mut self) {
        let all = engine::all(&self.papers);
        self.all = all.len();
        self.counts = self.papers.folders.iter().map(|f| engine::folder(f).len()).collect();
        self.list = match &self.page {
            Page::All => all,
            Page::Starred => self.papers.starred.clone(),
            Page::Folder(f) => engine::folder(f).to_vec(),
            Page::Schedule => vec![],
        };
    }
    fn columns(w: f32) -> (usize, f32, f32) {
        let n = (((w + GAP) / (212.0 + GAP)).floor() as usize).max(2);
        let cell = (w - GAP * (n - 1) as f32) / n as f32;
        (n, cell, (cell * 0.6).round())
    }
    fn shown(&self, p: &str) -> bool {
        self.screens.iter().any(|s| s.picture.eq_ignore_ascii_case(p))
    }
    /// The screens as they stand on the desk, inside `a`.
    fn map(&self, a: Rect) -> Vec<Rect> {
        let (l, t) = (self.screens.iter().map(|s| s.x).min().unwrap_or(0), self.screens.iter().map(|s| s.y).min().unwrap_or(0));
        let (r, b) = (self.screens.iter().map(|s| s.x + s.w).max().unwrap_or(1), self.screens.iter().map(|s| s.y + s.h).max().unwrap_or(1));
        let k = (a.w / (r - l).max(1) as f32).min(a.h / (b - t).max(1) as f32);
        self.screens.iter().map(|s| rect(a.x + (s.x - l) as f32 * k, a.y + (s.y - t) as f32 * k, s.w as f32 * k, s.h as f32 * k).inset(2.0, 2.0)).collect()
    }
    fn sidebar(&self, ui: &mut Ui<Act>) {
        ui.p.fill(rect(0.0, 0.0, SIDEBAR, ui.h), 0.0, ui.c.well.alpha(ui.c.well.a * 0.6));
        ui.text("Wallpapers", rect(20.0, 14.0, 160.0, 28.0), 17.0, 700, ui.c.text);
        ui.region(SIDE, rect(0.0, 54.0, SIDEBAR, ui.h - 54.0 - 64.0), self.papers.folders.len() as f64 * 34.0 + 190.0);
        let on = self.page == Page::Schedule;
        let r = rect(10.0, ui.h - 56.0, SIDEBAR - 20.0, 44.0);
        if on {
            ui.p.fill(r, 10.0, ui.c.raised);
        }
        ui.p.icon(g::CLOCK, rect(r.x + 10.0, r.y, 20.0, r.h), 15.0, if self.papers.on { ui.c.accent } else { ui.c.dim });
        ui.text("Schedule", rect(r.x + 40.0, r.y + 5.0, 140.0, 18.0), 13.0, 600, ui.c.text);
        let now = plan::active(&self.papers.scenes, self.now).filter(|_| self.papers.on).map(|a| &self.papers.scenes[a.0]);
        let sub = match now {
            Some(s) if s.name.is_empty() => "On".into(),
            Some(s) => format!("Now: {}", s.name),
            None => "Off".to_string(),
        };
        ui.text(&sub, rect(r.x + 40.0, r.y + 22.0, 140.0, 16.0), 11.5, 400, ui.c.dim);
        ui.spot(r, "Schedule", 10.0, Act::Go(Page::Schedule));
    }
    fn places(&self, ui: &mut Ui<Act>, top: f32) {
        let c = ui.c;
        let mut y = 4.0 - top;
        let mut row = |ui: &mut Ui<Act>, glyph: char, name: &str, n: usize, page: Page| {
            let r = rect(10.0, y, SIDEBAR - 20.0, 32.0);
            y += 34.0;
            let on = self.page == page;
            if on {
                ui.p.fill(r, 9.0, c.raised);
            }
            ui.p.icon(glyph, rect(r.x + 10.0, r.y, 20.0, r.h), 15.0, if on { c.accent } else { c.dim });
            let nw = ui.width(&n.to_string(), 11.5, 400) + 14.0;
            ui.text(name, rect(r.x + 40.0, r.y, r.w - 44.0 - nw, r.h), 13.0, if on { 600 } else { 400 }, c.text);
            ui.right(&n.to_string(), rect(r.x, r.y, r.w - 10.0, r.h), 11.5, 400, c.faint);
            ui.spot(r, name, 9.0, Act::Go(page));
        };
        row(ui, g::PICTURE, "All pictures", self.all, Page::All);
        row(ui, g::STAR, "Starred", self.papers.starred.len(), Page::Starred);
        for (f, n) in self.papers.folders.iter().zip(&self.counts) {
            row(ui, g::FOLDER, &name(f), *n, Page::Folder(f.clone()));
        }
        ui.button(rect(14.0, y + 8.0, SIDEBAR - 28.0, 32.0), Some(g::ADD), "Add a folder", Tone::Normal, Act::AddFolder);
    }
    fn library(&self, ui: &mut Ui<Act>, a: Rect) {
        let c = ui.c;
        // The screens, and which of them the next picture is for.
        let kit = win::kit();
        let map = rect(a.x, 52.0, (a.w * 0.5).min(380.0), TOP - 52.0 - 14.0);
        for (i, (s, r)) in self.screens.iter().zip(self.map(map)).enumerate() {
            ui.p.fill(r, 6.0, c.track);
            if let Some(b) = kit.pics.get(&s.picture) {
                ui.p.image(&b, r, 6.0, 1.0);
            }
            let on = self.target.as_ref().is_none_or(|t| *t == s.id);
            ui.p.stroke(r.inset(-1.0, -1.0), 7.0, if on { 2.0 } else { 1.0 }, if on { c.accent } else { c.line });
            if r.w > 26.0 && self.screens.len() > 1 {
                let b = rect(r.x + 5.0, r.y + 5.0, 18.0, 18.0);
                ui.p.fill(b, 6.0, Color::BLACK.alpha(0.55));
                ui.center(&(i + 1).to_string(), b, 11.0, 600, Color::WHITE);
            }
            ui.spot(r, &format!("Screen {}", i + 1), 6.0, Act::Target(Some(s.id.clone()))).role = Role::Radio(on);
        }
        let x = map.right() + 24.0;
        let w = a.right() - x;
        let title = match &self.target {
            None if self.screens.len() > 1 => "Pictures go on all screens".to_string(),
            None => "Click a picture to use it".into(),
            Some(t) => format!("Pictures go on screen {}", self.screens.iter().position(|s| s.id == *t).unwrap_or(0) + 1),
        };
        ui.text(&title, rect(x, 58.0, w, 22.0), 14.0, 600, c.text);
        ui.para("Click a screen to choose one, and a picture to put it there. Right-click a picture for more.", rect(x, 82.0, w, 40.0), 12.0, c.dim);
        if self.target.is_some() {
            ui.button(rect(x, 122.0, 130.0, 30.0), Some(g::SCREEN), "All screens", Tone::Normal, Act::Target(None));
        }
        let mut y = TOP;
        if let Some((dirs, minutes)) = &self.slideshow {
            let r = rect(a.x, y, a.w, 52.0);
            y += 64.0;
            ui.card(r);
            ui.p.icon(g::INFO, rect(r.x + 14.0, r.y, 20.0, r.h), 16.0, c.accent);
            ui.text("Windows is changing your wallpaper by itself", rect(r.x + 46.0, r.y + 8.0, r.w - 190.0, 18.0), 13.0, 600, c.text);
            let how = format!("{}, from {}. Choosing a picture here ends that.", every(*minutes), dirs.iter().map(|d| name(d)).collect::<Vec<_>>().join(", "));
            ui.text(&how, rect(r.x + 46.0, r.y + 26.0, r.w - 190.0, 18.0), 12.0, 400, c.dim);
            ui.button(rect(r.right() - 134.0, r.y + 10.0, 122.0, 32.0), None, "Do it from here", Tone::Primary, Act::TakeOver).tip = Some("The same folder and pace, as a scene you can change".into());
        }
        let area = rect(a.x, y, a.w + 14.0, ui.h - y);
        if self.list.is_empty() {
            match (&self.page, self.scanned) {
                (_, false) => ui.empty(area, g::PICTURE, "Looking for pictures", "This takes a moment the first time"),
                (Page::Starred, _) => ui.empty(area, g::STAR, "Nothing starred yet", "Right-click a picture to star it"),
                _ => ui.empty(area, g::PICTURE, "No pictures here", "Add a folder, or drop one on this window"),
            }
        }
        let (n, _, h) = Self::columns(a.w);
        ui.region(GRID, area, self.list.len().div_ceil(n) as f64 * (h + GAP) as f64 + 8.0);
    }
    fn grid(&self, ui: &mut Ui<Act>, top: f64) {
        let c = ui.c;
        let kit = win::kit();
        let (n, w, h) = Self::columns(ui.w - 14.0);
        let row = (h + GAP) as f64;
        let first = (top / row).floor() as usize * n;
        let last = (((top + ui.h as f64) / row).ceil() as usize * n).min(self.list.len());
        for i in first..last {
            let r = rect((i % n) as f32 * (w + GAP), ((i / n) as f64 * row - top) as f32, w, h).inset(2.0, 2.0);
            let p = &self.list[i];
            ui.p.fill(r, 10.0, c.card);
            // Strips are painted a little ahead, and only what may be seen soon is loaded.
            if ui.p.sees(r) {
                match kit.pics.get(p) {
                    Some(b) => ui.p.image(&b, r, 10.0, 1.0),
                    None => ui.p.icon(g::PICTURE, r, 20.0, c.faint),
                }
            }
            if self.shown(p) {
                ui.p.stroke(r.inset(-2.0, -2.0), 12.0, 2.0, c.accent);
            }
            let s = ui.spot(r, &name(p), 10.0, Act::Put(p.clone()));
            s.tip = Some(name(p));
            if self.papers.starred.contains(p) {
                let b = rect(r.right() - 30.0, r.y + 6.0, 24.0, 24.0);
                ui.p.fill(b, 12.0, Color::BLACK.alpha(0.55));
                ui.p.icon(g::STARRED, b, 12.0, Color::WHITE);
            }
        }
    }
    fn schedule(&self, ui: &mut Ui<Act>, a: Rect) {
        let c = ui.c;
        ui.text("Schedule", rect(a.x, 52.0, 300.0, 28.0), 20.0, 700, c.text);
        ui.text("Each scene lasts until the next one starts.", rect(a.x, 80.0, a.w - 300.0, 20.0), 12.5, 400, c.dim);
        ui.p.fill(rect(a.right() - 236.0, 56.0, 236.0, 40.0), 12.0, c.card);
        ui.toggle(rect(a.right() - 236.0, 56.0, 236.0, 40.0), self.papers.on, "Change by itself", Act::On);
        // Today as one bar.
        let bar = rect(a.x, 112.0, a.w, 34.0);
        ui.p.fill(bar, 9.0, c.well);
        let x = |m: u16| bar.x + bar.w * m as f32 / 1440.0;
        let dim = if self.papers.on { 1.0 } else { 0.4 };
        for (from, to, i) in plan::day(&self.papers.scenes, today()) {
            let r = rect(x(from) + 1.0, bar.y + 1.0, x(to) - x(from) - 2.0, bar.h - 2.0);
            let col = colour(c.accent, i);
            ui.p.fill(r, 8.0, col.alpha(0.32 * dim));
            ui.center(&self.papers.scenes[i].name, r.inset(8.0, 0.0), 12.0, 600, c.text.alpha(c.text.a * dim));
        }
        let now = x((self.now.rem_euclid(86_400) / 60) as u16);
        ui.p.fill(rect(now - 1.0, bar.y - 4.0, 2.0, bar.h + 8.0), 1.0, c.accent);
        for h in [0u16, 6, 12, 18, 24] {
            let t = date::clock((h % 24) as i64 * 60, self.h24);
            let r = rect(x(h * 60) - 40.0, bar.bottom() + 5.0, 80.0, 16.0);
            match h {
                0 => ui.text(&t, rect(bar.x, r.y, 80.0, 16.0), 11.0, 400, c.faint),
                24 => ui.right(&t, rect(bar.right() - 80.0, r.y, 80.0, 16.0), 11.0, 400, c.faint),
                _ => ui.center(&t, r, 11.0, 400, c.faint),
            }
        }
        let y = 182.0;
        let bw = ui.button_width(true, "Add a scene");
        ui.button(rect(a.x, y, bw, 34.0), Some(g::ADD), "Add a scene", Tone::Primary, Act::AddScene);
        if self.papers.on && !self.papers.scenes.is_empty() {
            let w = ui.button_width(true, "Next picture now");
            ui.button(rect(a.x + bw + 10.0, y, w, 34.0), Some(g::NEXT), "Next picture now", Tone::Normal, Act::Next);
        }
        let area = rect(a.x, y + 48.0, a.w + 14.0, ui.h - y - 48.0);
        if self.papers.scenes.is_empty() {
            ui.empty(area, g::SUN, "No scenes yet", "Add one for the day and another for the evening");
        }
        ui.region(SCENES, area, self.papers.scenes.len() as f64 * (CARD + 10.0) as f64 + 10.0);
    }
    fn scenes(&self, ui: &mut Ui<Act>, top: f64) {
        let c = ui.c;
        let now = plan::active(&self.papers.scenes, self.now).filter(|_| self.papers.on).map(|a| a.0);
        for (i, s) in self.papers.scenes.iter().enumerate() {
            let r = rect(0.0, (i as f64 * (CARD + 10.0) as f64 - top) as f32, ui.w - 14.0, CARD);
            if !ui.p.sees(r) {
                continue;
            }
            ui.card(r);
            ui.p.fill(rect(r.x + 14.0, r.y + 18.0, 5.0, 26.0), 2.5, colour(c.accent, i));
            let (start, title) = fields(i);
            let mut x = r.x + 30.0;
            ui.text("From", rect(x, r.y + 14.0, 40.0, 34.0), 12.5, 400, c.dim);
            x += 40.0;
            ui.field(rect(x, r.y + 14.0, 92.0, 34.0), start, "8:00", None);
            x += 102.0;
            ui.field(rect(x, r.y + 14.0, 220.0, 34.0), title, "Name", None);
            x += 232.0;
            if now == Some(i) {
                ui.text("Now", rect(x, r.y + 14.0, 60.0, 34.0), 12.5, 600, c.accent);
            }
            ui.icon_button(rect(r.right() - 44.0, r.y + 14.0, 32.0, 32.0), g::BIN, "Delete this scene", false, Act::Drop(i));
            let mut x = r.x + 30.0;
            for (d, on) in s.days.iter().enumerate() {
                let b = rect(x, r.y + 58.0, 40.0, 28.0);
                x += 45.0;
                ui.p.fill(b, 9.0, if *on { c.accent.alpha(0.9) } else { c.track });
                ui.center(&i18n::capital(i18n::weekday_short(d)), b, 12.0, if *on { 600 } else { 400 }, if *on { c.on_accent } else { c.dim });
                ui.spot(b, i18n::weekday(d), 9.0, Act::Day(i, d)).role = Role::Toggle(*on);
            }
            let mut x = r.x + 30.0;
            let y = r.y + 98.0;
            let (glyph, what) = label(&s.source);
            let what: String = if what.chars().count() > 26 { what.chars().take(25).collect::<String>() + "…" } else { what };
            let w = ui.button_width(true, &what);
            ui.button(rect(x, y, w, 32.0), Some(glyph), &what, Tone::Normal, Act::Sources(i));
            x += w + 8.0;
            let t = every(s.every);
            let w = ui.button_width(true, &t);
            ui.button(rect(x, y, w, 32.0), Some(g::CLOCK), &t, Tone::Normal, Act::Times(i));
            x += w + 14.0;
            for (glyph, name, on, act) in [(g::SHUFFLE, "Shuffle", s.shuffle, Act::Shuffle(i)), (g::SCREEN, "Different on each screen", s.each, Act::Each(i))] {
                if glyph == g::SCREEN && self.screens.len() < 2 || matches!(s.source, Source::Picture(_)) {
                    continue;
                }
                let b = rect(x, y, 34.0, 32.0);
                x += 40.0;
                ui.p.fill(b, 10.0, if on { c.accent.alpha(0.9) } else { c.track });
                ui.p.icon(glyph, b, 14.0, if on { c.on_accent } else { c.dim });
                let sp = ui.spot(b, name, 10.0, act);
                sp.role = Role::Toggle(on);
                sp.tip = Some(format!("{name}: {}", if on { "on" } else { "off" }));
            }
        }
    }
    /// Write down what is in the fields of a scene.
    fn take(&mut self, cx: &mut Cx<Act>, f: u32) {
        let Some(i) = f.checked_sub(100).map(|x| x as usize / 2).filter(|i| *i < self.papers.scenes.len()) else { return };
        let text = cx.text(f).trim().to_string();
        data::change(|d| {
            if f == fields(i).0 {
                if let Some(t) = plan::time(&text) {
                    d.papers.scenes[i].start = t;
                }
            } else {
                d.papers.scenes[i].name = text;
            }
        });
        self.papers = data::desk(|d| d.papers.clone());
        self.fields(cx);
    }
    fn fields(&self, cx: &mut Cx<Act>) {
        for (i, s) in self.papers.scenes.iter().enumerate() {
            let (start, title) = fields(i);
            for (f, t) in [(start, date::clock(s.start as i64, cx.look.h24)), (title, s.name.clone())] {
                if cx.io.focus != Some(f) && cx.text(f) != t {
                    cx.set_text(f, &t);
                }
            }
        }
    }
    fn scene(&mut self, cx: &mut Cx<Act>, f: impl FnOnce(&mut Papers)) {
        data::change(|d| f(&mut d.papers));
        self.renew();
        self.fields(cx);
    }
    fn go(&mut self, cx: &mut Cx<Act>, p: Page) {
        if self.page != p {
            self.page = p;
            self.fill();
            cx.scroll(GRID, 0.0, false);
            cx.turn(GRID);
            cx.focus(None);
            self.fields(cx);
        }
    }
    fn add(&mut self, cx: &mut Cx<Act>, dir: String) {
        self.scene(cx, |p| {
            if !p.folders.contains(&dir) {
                p.folders.push(dir.clone());
            }
        });
        engine::scan();
        self.go(cx, Page::Folder(dir));
    }
    fn put(&mut self, path: &str, screen: Option<String>) {
        let on = screen.or(self.target.clone());
        engine::put(self.screens.iter().filter(|s| on.as_ref().is_none_or(|t| *t == s.id)).map(|s| (s.id.clone(), path.to_string())).collect());
        // Windows needs a moment; the window shows it at once.
        for s in self.screens.iter_mut().filter(|s| on.as_ref().is_none_or(|t| *t == s.id)) {
            s.picture = path.into();
        }
    }
}

impl App for Window {
    type A = Act;
    fn draw(&self, ui: &mut Ui<Act>) {
        ui.handle(rect(0.0, 0.0, ui.w, 50.0));
        self.sidebar(ui);
        let a = rect(SIDEBAR + 24.0, 0.0, ui.w - SIDEBAR - 48.0, ui.h);
        if self.page == Page::Schedule {
            self.schedule(ui, a);
        } else {
            self.library(ui, a);
        }
        ui.window_buttons(4.0, Act::Min, Act::Max, Act::Close);
    }
    fn body(&self, id: u32, ui: &mut Ui<Act>, top: f64) {
        match id {
            GRID => self.grid(ui, top),
            SCENES => self.scenes(ui, top),
            _ => self.places(ui, top as f32),
        }
    }
    fn opened(&mut self, cx: &mut Cx<Act>) {
        self.changed(cx);
        engine::scan();
        self.timer(cx, MINUTE);
    }
    fn changed(&mut self, cx: &mut Cx<Act>) {
        self.renew();
        self.h24 = cx.look.h24;
        self.fields(cx);
        cx.draw();
    }
    fn timer(&mut self, cx: &mut Cx<Act>, _: usize) {
        self.now = local_now();
        cx.after(MINUTE, 60_000 - (self.now % 60) as u32 * 1000 + 50);
        cx.draw();
    }
    fn key(&mut self, cx: &mut Cx<Act>, k: Key) -> bool {
        if k.ctrl('W') {
            cx.close();
        } else if k.plain(VK_F5) {
            engine::scan();
        } else {
            return false;
        }
        true
    }
    fn entered(&mut self, cx: &mut Cx<Act>, _: u32) {
        cx.focus(None);
    }
    fn left(&mut self, cx: &mut Cx<Act>, f: u32, escaped: bool) {
        if escaped {
            self.fields(cx);
        } else {
            self.take(cx, f);
        }
    }
    fn placed(&mut self, cx: &mut Cx<Act>, at: (i32, i32, i32, i32)) {
        if !cx.io.maximized {
            let (w, h) = cx.io.size;
            data::change(|d| d.window = Some((at.0, at.1, (w * 100.0) as i32, (h * 100.0) as i32)));
        }
    }
    fn mouse(&mut self, cx: &mut Cx<Act>, m: &Mouse<Act>) -> bool {
        if m.kind != MouseKind::Right {
            return false;
        }
        match &m.at {
            Some(Act::Put(p)) => {
                let mut v = vec![Item::new(g::SCREEN, if self.screens.len() > 1 { "Use on all screens" } else { "Use this picture" }, Act::PutOn(String::new(), p.clone()))];
                if self.screens.len() > 1 {
                    v.extend(self.screens.iter().enumerate().map(|(i, s)| Item::plain(format!("Use on screen {}", i + 1), Act::PutOn(s.id.clone(), p.clone()))));
                }
                v.push(Item::line());
                let on = self.papers.starred.contains(p);
                v.push(Item::new(if on { g::STARRED } else { g::STAR }, if on { "Remove the star" } else { "Star" }, Act::Star(p.clone())));
                v.push(Item::new(g::CLOCK, "Add as a scene", Act::Scene(p.clone())));
                v.push(Item::new(g::FOLDER, "Show in its folder", Act::Show(p.clone())));
                cx.menu(v);
            }
            Some(Act::Go(Page::Folder(f))) => cx.menu(vec![Item::new(g::FOLDER, "Open the folder", Act::Folder(f.clone())), Item::new(g::CLOSE, "Remove from the library", Act::Forget(f.clone()))]),
            _ => {}
        }
        false
    }
    fn drag_over(&mut self, _: &mut Cx<Act>, d: Option<&drag::Over>) -> drag::Effect {
        if d.is_some_and(|d| d.files.iter().any(|f| Path::new(f).is_dir() || wallpaper::is_picture(Path::new(f)))) {
            drag::Effect::Link
        } else {
            drag::Effect::None
        }
    }
    fn dropped(&mut self, cx: &mut Cx<Act>, d: drag::Over, _: drag::Effect) {
        for f in d.files {
            if Path::new(&f).is_dir() {
                self.add(cx, f);
            } else if wallpaper::is_picture(Path::new(&f)) {
                self.put(&f, None);
                break;
            }
        }
    }
    fn closing(&mut self, _: &mut Cx<Act>) -> bool {
        WINDOW.set(0);
        smooth_kit::win::tell_all();
        true
    }
    fn act(&mut self, cx: &mut Cx<Act>, a: Act) {
        match a {
            Act::Go(p) => self.go(cx, p),
            Act::AddFolder => cx.job(|w| ask::folder(w, "Choose a folder with pictures").map(|f| Act::Go(Page::Folder(f)))),
            Act::Folder(f) => {
                util::open(&f);
            }
            Act::Forget(f) => {
                self.scene(cx, |p| p.folders.retain(|x| *x != f));
                if self.page == Page::Folder(f) {
                    self.go(cx, Page::All);
                }
            }
            Act::Target(t) => self.target = if self.target == t { None } else { t },
            Act::Put(p) => self.put(&p, None),
            Act::PutOn(s, p) if s.is_empty() => {
                self.target = None;
                self.put(&p, None);
            }
            Act::PutOn(s, p) => self.put(&p, Some(s)),
            Act::Star(p) => self.scene(cx, |x| {
                if x.starred.contains(&p) {
                    x.starred.retain(|y| *y != p);
                } else {
                    x.starred.push(p);
                }
            }),
            Act::Show(p) => util::reveal(&p),
            Act::Scene(p) => {
                let s = Scene { name: util::file_stem(&p), start: (self.now.rem_euclid(86_400) / 60) as u16, source: Source::Picture(p), every: 0, ..Default::default() };
                self.scene(cx, |x| x.scenes.push(s));
                self.go(cx, Page::Schedule);
            }
            Act::TakeOver => {
                if let Some((dirs, minutes)) = self.slideshow.clone() {
                    let source = if dirs.len() == 1 { Source::Folder(dirs[0].clone()) } else { Source::All };
                    self.scene(cx, |p| {
                        p.folders.extend(dirs.into_iter().filter(|d| !p.folders.contains(d)).collect::<Vec<_>>());
                        p.scenes.push(Scene { name: "All day".into(), start: 0, source, every: minutes, ..Default::default() });
                        p.on = true;
                    });
                    engine::scan();
                    self.go(cx, Page::Schedule);
                }
            }
            Act::On => self.scene(cx, |p| {
                p.on = !p.on;
                p.done.clear();
                if p.on && p.scenes.is_empty() {
                    p.scenes = vec![Scene { name: "Day".into(), start: 480, ..Default::default() }, Scene { name: "Evening".into(), start: 1140, ..Default::default() }];
                }
            }),
            Act::Next => engine::next(),
            Act::AddScene => {
                let start = self.papers.scenes.iter().map(|s| s.start).max().map_or(480, |s| (s + 180) % 1440);
                self.scene(cx, |p| p.scenes.push(Scene { name: "New scene".into(), start, ..Default::default() }));
                cx.scroll(SCENES, 1e9, true);
            }
            Act::Drop(i) => {
                cx.focus(None);
                self.scene(cx, |p| {
                    if i < p.scenes.len() {
                        p.scenes.remove(i);
                    }
                });
            }
            Act::Day(i, d) => self.scene(cx, |p| p.scenes[i].days[d] = !p.scenes[i].days[d]),
            Act::Sources(i) => {
                let now = self.papers.scenes[i].source.clone();
                let mut v =
                    vec![Item::choice("All pictures", now == Source::All, Act::Source(i, Source::All)), Item::choice("Starred", now == Source::Starred, Act::Source(i, Source::Starred)), Item::line()];
                v.extend(self.papers.folders.iter().map(|f| Item::choice(name(f), now == Source::Folder(f.clone()), Act::Source(i, Source::Folder(f.clone())))));
                v.push(Item::new(g::FOLDER, "Another folder…", Act::PickFolder(i)));
                v.push(Item::new(g::PICTURE, "One picture…", Act::Source(i, Source::Picture(String::new()))));
                cx.menu_below(v);
            }
            Act::PickFolder(i) => cx.job(move |w| ask::folder(w, "Choose a folder with pictures").map(|f| Act::Source(i, Source::Folder(f)))),
            Act::Source(i, Source::Picture(p)) if p.is_empty() => {
                cx.job(move |w| ask::file(w, "Choose a picture", "Pictures", "*.jpg;*.jpeg;*.png;*.bmp;*.webp;*.jxl;*.heic;*.avif;*.tif").map(|f| Act::Source(i, Source::Picture(f))))
            }
            Act::Source(i, s) => {
                self.scene(cx, |p| p.scenes[i].source = s);
                engine::scan();
            }
            Act::Times(i) => {
                let now = self.papers.scenes[i].every;
                cx.menu_below(EVERY.iter().map(|(m, t)| Item::choice(*t, now == *m, Act::Every(i, *m))).collect());
            }
            Act::Every(i, m) => self.scene(cx, |p| p.scenes[i].every = m),
            Act::Shuffle(i) => self.scene(cx, |p| p.scenes[i].shuffle = !p.scenes[i].shuffle),
            Act::Each(i) => self.scene(cx, |p| p.scenes[i].each = !p.scenes[i].each),
            Act::Min => cx.minimize(),
            Act::Max => cx.maximize(),
            Act::Close => cx.close(),
        }
        // The folder that was just picked is not in the library yet.
        if let Page::Folder(f) = self.page.clone() {
            if !self.papers.folders.contains(&f) {
                self.page = Page::All;
                self.add(cx, f);
            }
        }
    }
}
pub fn render(what: &str) -> windows::core::Result<Pixels> {
    begin();
    engine::scan();
    for _ in 0..100 {
        if engine::scanned() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if what == "schedule" {
        data::change(|d| {
            d.papers.on = true;
            d.papers.scenes = vec![
                Scene { name: "Day".into(), start: 480, each: true, ..Default::default() },
                Scene { name: "Evening".into(), start: 1140, source: Source::Starred, every: 0, days: [true, true, true, true, false, false, true], ..Default::default() },
            ]
        });
    }
    let mut w = Window::new();
    if what == "schedule" {
        w.page = Page::Schedule;
    }
    let mut io = Io { active: true, ..Default::default() };
    for (i, s) in w.papers.scenes.iter().enumerate() {
        io.fields.insert(fields(i).0, smooth_kit::TextBox::new(&date::clock(s.start as i64, false)));
        io.fields.insert(fields(i).1, smooth_kit::TextBox::new(&s.name));
    }
    win::picture(&w, &io, Kind::Main, 1060.0, 700.0, 1.5)
}
