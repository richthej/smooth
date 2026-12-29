//! Runs without a window of its own: opens the widgets, minds the clock for the wallpapers, and ends
//! the program when there is nothing left to do.
use crate::calendar::Calendar;
use crate::clock::Clock;
use crate::data::{self, What};
use crate::list::List;
use crate::{engine, papers, widget};
use smooth_core::desk::{NAME, SIGN_IN};
use smooth_kit::{win, App, Cx, Kind, Spec, Ui};
use smooth_platform::util::{hwnd, thread};
use smooth_platform::{signin, taskbar};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Duration;
use windows::core::Result;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static OPEN: RefCell<HashMap<u32, isize>> = RefCell::default();
    static ENDING: Cell<bool> = const { Cell::new(false) };
    /// There is no desktop yet to put them on.
    static WAITING: Cell<bool> = const { Cell::new(false) };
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
        if WAITING.get() {
            let desktop = cx.waker();
            thread("desktop", move || {
                taskbar::wait(Duration::from_secs(20));
                desktop.wake();
            });
        }
        engine::scan();
        self.tick(cx);
    }
    fn woken(&mut self, cx: &mut Cx<()>) {
        WAITING.set(false);
        cx.job(|_| {
            sync();
            None
        });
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
            let what = args.get(1).and_then(|w| What::of(w)).unwrap_or(What::Clock);
            data::change(|d| {
                d.add(what);
            });
            sync();
        }
        // What the switches in the settings of Smooth say.
        Some("--only") => only(&args[1..].iter().filter_map(|w| What::of(w)).collect::<Vec<_>>()),
        Some("--start") => set_autostart(args.get(1).is_some_and(|a| a == "on"), false),
        Some(SIGN_IN) => {}
        // Started by hand: whoever has taken all widgets off wants them back.
        _ if data::desk(|d| d.widgets.is_empty()) => only(&What::ALL),
        _ => {}
    }
}
/// Have these on the desktop and no others.
pub fn only(these: &[What]) {
    data::change(|d| d.only(these));
    sync();
}

pub fn start(args: &[String]) -> Result<()> {
    WAITING.set(args.first().is_some_and(|a| a == SIGN_IN));
    win::open(Host, Spec { kind: Kind::Popup, size: (1.0, 1.0), at: Some((0, 0)), hidden: true, title: "Smooth Desktop".into(), ..Default::default() })?;
    if !data::desk(|d| d.begun) && args.first().is_none_or(|a| a != "--wallpapers") {
        data::change(|d| {
            d.begun = true;
            d.only(&What::ALL);
        });
    }
    settle();
    win::keep_widgets_up();
    obey(args);
    sync();
    Ok(())
}
/// Open the widgets that are missing and close those that were removed.
pub fn sync() {
    if ENDING.get() || WAITING.get() {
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

/// A copy with data of its own, for trying things out. It leaves the computer as it is.
pub fn trial() -> bool {
    std::env::var_os("SMOOTH_HOME").is_some()
}
fn me() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}
/// Say where this program is, and have Windows start it from there unless somebody has decided against it.
fn settle() {
    let (moved, new) = data::desk(|d| (d.program != me(), d.start.is_none()));
    data::change(|d| {
        d.program = me();
        d.start.get_or_insert(true);
    });
    // Otherwise it stays as it is: it may have been switched off in Windows.
    if (moved || new) && autostart() {
        set_autostart(true, false);
    }
}
pub fn autostart() -> bool {
    data::desk(|d| d.start == Some(true))
}
/// `wait` until it is done, because the program ends then.
pub fn set_autostart(on: bool, wait: bool) {
    data::change(|d| d.start = Some(on));
    if trial() {
        return;
    }
    let done = std::thread::spawn(move || {
        // The name in the list of earlier versions.
        signin::unlist("SmoothDesktop");
        if !on {
            signin::stop(NAME);
        } else if let Err(e) = signin::start(NAME, &me(), SIGN_IN) {
            eprintln!("cannot start with Windows: {e}");
        }
    });
    if wait {
        let _ = done.join();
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
