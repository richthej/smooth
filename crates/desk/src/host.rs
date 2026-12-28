//! Runs without a window of its own: opens the widgets, minds the clock for the wallpapers, and ends
//! the program when there is nothing left to do.
use crate::calendar::Calendar;
use crate::clock::Clock;
use crate::data::{self, What};
use crate::list::List;
use crate::{engine, papers, widget};
use smooth_kit::{win, App, Cx, Kind, Spec, Ui};
use smooth_platform::util::{self, hwnd};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use windows::core::Result;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static OPEN: RefCell<HashMap<u32, isize>> = RefCell::default();
    static ENDING: Cell<bool> = const { Cell::new(false) };
}
const TICK: usize = 1;

struct Host;
impl Host {
    fn tick(&self, cx: &mut Cx<()>) {
        match engine::tick() {
            // A timer does not count the time the computer sleeps, so none is very long.
            Some(s) => cx.after(TICK, (s.clamp(1, 3600) * 1000 + 200) as u32),
            None => cx.never(TICK),
        }
    }
}
impl App for Host {
    type A = ();
    fn draw(&self, _: &mut Ui<()>) {}
    fn act(&mut self, _: &mut Cx<()>, _: ()) {}
    fn opened(&mut self, cx: &mut Cx<()>) {
        engine::scan();
        self.tick(cx);
    }
    fn timer(&mut self, cx: &mut Cx<()>, _: usize) {
        self.tick(cx);
    }
    fn clock(&mut self, cx: &mut Cx<()>) {
        self.tick(cx);
    }
    fn changed(&mut self, cx: &mut Cx<()>) {
        self.tick(cx);
        cx.job(|_| {
            sync();
            None
        });
    }
    fn called(&mut self, cx: &mut Cx<()>, what: &str) {
        let what: Vec<String> = what.split('\n').map(String::from).collect();
        cx.job(move |_| {
            obey(&what);
            None
        });
    }
}
fn obey(args: &[String]) {
    match args.first().map(String::as_str) {
        Some("--quit") => quit(),
        Some("--wallpapers") => papers::show(),
        Some("--next") => engine::next(),
        Some("--add") => {
            let what = match args.get(1).map(String::as_str) {
                Some("calendar") => What::Calendar,
                Some("list") => What::List,
                _ => What::Clock,
            };
            data::change(|d| {
                d.add(what);
            });
            sync();
        }
        // Started once more by hand: whoever has removed all widgets wants them back.
        _ if data::desk(|d| d.widgets.is_empty()) => {
            begin();
            sync();
        }
        _ => {}
    }
}
fn begin() {
    data::change(|d| {
        d.begun = true;
        [What::Clock, What::Calendar, What::List].into_iter().for_each(|w| {
            d.add(w);
        });
    });
}

pub fn start(args: &[String]) -> Result<()> {
    win::open(Host, Spec { kind: Kind::Popup, size: (1.0, 1.0), at: Some((0, 0)), hidden: true, title: "Smooth Desktop".into(), ..Default::default() })?;
    let only_papers = args.first().is_some_and(|a| a == "--wallpapers");
    if !data::desk(|d| d.begun) && !only_papers {
        begin();
    }
    win::keep_widgets_up();
    if only_papers || !args.is_empty() {
        obey(args);
    }
    sync();
    Ok(())
}
/// Open the widgets that are missing and close those that were removed.
pub fn sync() {
    if ENDING.get() {
        return;
    }
    let want = data::desk(|d| d.widgets.clone());
    let gone: Vec<isize> = OPEN.with_borrow_mut(|o| {
        let gone = o.iter().filter(|(id, _)| !want.iter().any(|w| w.id == **id)).map(|x| *x.1).collect();
        o.retain(|id, _| want.iter().any(|w| w.id == *id));
        gone
    });
    gone.into_iter().for_each(|w| win::post(w, WM_CLOSE, 0));
    for w in &want {
        if OPEN.with_borrow(|o| o.contains_key(&w.id)) {
            continue;
        }
        let r = match w.what {
            What::Clock => widget::open(w, Clock::new(w.id), Clock::size(w.hands)),
            What::Calendar => widget::open(w, Calendar::new(w.id), Calendar::size(w.events)),
            What::List => widget::open(w, List::new(w.id), List::SIZE),
        };
        match r {
            Ok(h) => {
                OPEN.with_borrow_mut(|o| o.insert(w.id, h));
            }
            Err(e) => eprintln!("cannot open a widget: {e}"),
        }
    }
    if want.is_empty() && !data::desk(|d| d.papers.on) && !papers::showing() {
        quit();
    }
}
pub fn quit() {
    ENDING.set(true);
    win::windows().into_iter().for_each(|w| win::post(w, WM_CLOSE, 0));
}
/// Where the other widgets are, in pixels.
pub fn places(but: u32) -> Vec<(i32, i32, i32, i32)> {
    OPEN.with_borrow(|o| {
        o.iter()
            .filter(|(id, _)| **id != but)
            .filter_map(|(_, w)| {
                let mut r = RECT::default();
                unsafe { GetWindowRect(hwnd(*w), &mut r).ok()? };
                Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
            })
            .collect()
    })
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "SmoothDesktop";
fn me() -> String {
    std::env::current_exe().map(|p| format!("\"{}\"", p.display())).unwrap_or_default()
}
pub fn autostart() -> bool {
    util::reg_text(HKEY_CURRENT_USER, RUN, NAME).is_some_and(|v| v.eq_ignore_ascii_case(&me()))
}
pub fn set_autostart(on: bool) {
    // A copy for trying things out stays out of it.
    if std::env::var_os("SMOOTH_HOME").is_some() {
        return;
    }
    if on {
        let _ = util::reg_set_text(HKEY_CURRENT_USER, RUN, NAME, &me());
    } else {
        util::reg_delete(HKEY_CURRENT_USER, RUN, NAME);
    }
}

/// Pictures of all this, for looking at it without touching the desktop.
pub fn render(args: &[String]) {
    use smooth_core::date::Date;
    use smooth_core::ics::Event;
    use smooth_core::store::Todo;
    let (what, out) = (args.first().map_or("", String::as_str), args.get(1).map_or("out.png", String::as_str));
    let day = Date::new(2026, 12, 27);
    let io = smooth_kit::ui::Io { active: true, ..Default::default() };
    let picture = match what {
        "clock" | "hands" => {
            data::change(|d| d.widgets = vec![data::Widget { id: 1, hands: what == "hands", seconds: args.len() > 2, ..Default::default() }]);
            let (w, h) = Clock::size(what == "hands");
            win::picture(&Clock { id: 1, now: day.at(9 * 60 + 41) + 24, h24: false }, &io, Kind::Widget, w, h, 2.0)
        }
        "calendar" => {
            data::change(|d| d.widgets = vec![data::Widget { id: 1, ..Default::default() }]);
            let mut c = Calendar::new(1);
            (c.today, c.day, c.month, c.h24) = (day, day.add(1), Date::new(2026, 12, 1), false);
            let e = |t: &str, d: i64, m: i64| (Event { title: t.into(), place: String::new(), start: day.add(d).at(m), end: day.add(d).at(m + 60), all_day: m == 0 }, true);
            c.events = vec![e("Holiday", 1, 0), e("Lunch with Sam at the new place", 1, 780), e("Dentist", 4, 900)];
            let (w, h) = Calendar::size(true);
            win::picture(&c, &io, Kind::Widget, w, h, 2.0)
        }
        "list" => {
            let mut l = List::new(1);
            let t = |s: &str, done: bool, d: i64| Todo { text: s.into(), done, day: day.add(d) };
            l.today = day;
            l.todos = vec![
                t("Book the train tickets", false, 0),
                t("Water the plants", true, 0),
                t("Call Sam", false, 1),
                t("Something with a rather long description that does not fit", false, 0),
                t("Taxes", false, 12),
            ];
            win::picture(&l, &io, Kind::Widget, List::SIZE.0, List::SIZE.1, 2.0)
        }
        _ => papers::render(what),
    };
    match picture {
        Ok(p) => println!("{:?}", smooth_platform::image::save_png(std::path::Path::new(out), &p).map(|_| out)),
        Err(e) => println!("{e}"),
    }
}
