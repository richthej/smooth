//! What is kept: the widgets and where they are, the pictures and when they show, to-dos and events.
use serde::{Deserialize, Serialize};
use smooth_core::date::Date;
use smooth_core::ics::{self, Event};
use smooth_core::papers::Scene;
use smooth_core::store::{self, OwnEvent, Todo};
use smooth_platform::util::{data_dir, local_now, to_local};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Clock,
    Calendar,
    List,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widget {
    pub id: u32,
    pub what: What,
    /// Top left corner in pixels. `None`: not placed yet.
    pub at: Option<(i32, i32)>,
    pub zoom: f32,
    /// A clock with hands.
    pub hands: bool,
    pub seconds: bool,
    /// The calendar lists the events of a day.
    pub events: bool,
}
impl Default for Widget {
    fn default() -> Self {
        Widget { id: 0, what: What::Clock, at: None, zoom: 1.0, hands: false, seconds: false, events: true }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Papers {
    /// Change by itself, as the scenes say.
    pub on: bool,
    pub folders: Vec<String>,
    pub starred: Vec<String>,
    pub scenes: Vec<Scene>,
    /// What the scenes have put up last, so that a picture chosen by hand stays until the next change.
    pub done: String,
    /// The folders have been filled in once.
    pub begun: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desk {
    pub begun: bool,
    pub widgets: Vec<Widget>,
    pub papers: Papers,
    /// Size of the window with the wallpapers.
    pub window: Option<(i32, i32, i32, i32)>,
}
impl Desk {
    pub fn add(&mut self, what: What) -> u32 {
        let id = self.widgets.iter().map(|w| w.id).max().unwrap_or(0) + 1;
        self.widgets.push(Widget { id, what, ..Default::default() });
        id
    }
}

thread_local! {
    static DESK: RefCell<Desk> = RefCell::default();
}
fn file() -> PathBuf {
    data_dir().join("desktop.json")
}
pub fn load() {
    DESK.set(store::load(&file()));
}
pub fn desk<R>(f: impl FnOnce(&Desk) -> R) -> R {
    DESK.with_borrow(f)
}
pub fn widget(id: u32) -> Widget {
    desk(|d| d.widgets.iter().find(|w| w.id == id).cloned()).unwrap_or_default()
}
/// Change something and write it down. All windows hear of it, because the file has changed.
pub fn change(f: impl FnOnce(&mut Desk)) {
    let new = DESK.with_borrow_mut(|d| {
        let old = d.clone();
        f(d);
        (*d != old).then(|| d.clone())
    });
    if let Some(d) = new {
        if let Err(e) = store::save(&file(), &d) {
            eprintln!("cannot save: {e}");
        }
        smooth_kit::win::tell_all();
    }
}
pub fn change_widget(id: u32, f: impl FnOnce(&mut Widget)) {
    change(|d| {
        if let Some(w) = d.widgets.iter_mut().find(|w| w.id == id) {
            f(w);
        }
    });
}

/// Smooth leaves this file when it looks after to-dos and events that others may change too. An
/// older one keeps them in memory and would write over ours, so until then they have their own files.
fn shared() -> bool {
    data_dir().join("shares").is_file()
}
fn kept(name: &str) -> PathBuf {
    let own = data_dir().join(format!("desktop-{name}.json"));
    if shared() {
        data_dir().join(format!("{name}.json"))
    } else {
        own
    }
}
/// Once both use the same file, what was kept apart moves over.
fn join<T: Serialize + serde::de::DeserializeOwned + PartialEq>(name: &str) {
    let own = data_dir().join(format!("desktop-{name}.json"));
    if shared() && own.is_file() {
        let mut all: Vec<T> = store::load(&kept(name));
        for x in store::load::<Vec<T>>(&own) {
            if !all.contains(&x) {
                all.push(x);
            }
        }
        if store::save(&kept(name), &all).is_ok() {
            let _ = std::fs::remove_file(own);
        }
    }
}
pub fn todos() -> Vec<Todo> {
    join::<Todo>("todos");
    store::load(&kept("todos"))
}
/// Change the list as it is in the file now.
pub fn change_todos(f: impl FnOnce(&mut Vec<Todo>)) -> Vec<Todo> {
    let mut all = todos();
    f(&mut all);
    let _ = store::save(&kept("todos"), &all);
    all
}
pub fn own_events() -> Vec<OwnEvent> {
    join::<OwnEvent>("events");
    store::load(&kept("events"))
}
pub fn change_events(f: impl FnOnce(&mut Vec<OwnEvent>)) {
    let mut all = own_events();
    f(&mut all);
    let _ = store::save(&kept("events"), &all);
}

pub fn today() -> Date {
    Date::of(local_now())
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}
/// The calendars Smooth has fetched.
fn copies(urls: &[String]) -> Vec<PathBuf> {
    urls.iter().map(|u| data_dir().join("calendars").join(format!("{:016x}.ics", hash(u)))).collect()
}
/// Changes whenever one of the files does.
pub fn events_stamp(urls: &[String]) -> Vec<Option<SystemTime>> {
    let mut all = copies(urls);
    all.push(kept("events"));
    all.iter().map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).collect()
}
/// All events around a day, the user's own among them. Slow with a large calendar.
pub fn events(urls: &[String], around: Date) -> Vec<(Event, bool)> {
    let (from, to) = (around.add(-45), around.add(75));
    let mut all: Vec<(Event, bool)> = copies(urls).iter().filter_map(|p| std::fs::read_to_string(p).ok()).flat_map(|t| ics::events(&t, from, to, &to_local)).map(|e| (e, false)).collect();
    all.extend(own_events().into_iter().map(|e| (Event { title: e.title, place: String::new(), start: e.start, end: e.start, all_day: e.start.rem_euclid(86_400) == 0 }, true)));
    all.sort_by_key(|e| e.0.start);
    all
}
