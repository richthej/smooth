//! A month, and what happens on one of its days.
use crate::data;
use crate::widget::{self, Common};
use smooth_core::date::{self, Date};
use smooth_core::ics::Event;
use smooth_core::store::OwnEvent;
use smooth_core::{i18n, quickadd};
use smooth_kit::{g, rect, App, Cx, Item, Mouse, MouseKind, Ui};
use smooth_platform::util;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Day(Date),
    Month(i32),
    Today,
    Row(usize),
    Delete(usize),
    Events,
    All(Common),
}
type Found = Arc<Mutex<Option<Vec<(Event, bool)>>>>;
pub struct Calendar {
    pub id: u32,
    pub today: Date,
    pub day: Date,
    /// The first of the month that shows.
    pub month: Date,
    pub events: Vec<(Event, bool)>,
    pub monday: bool,
    pub h24: bool,
    found: Found,
    stamp: Option<(Date, Vec<Option<SystemTime>>)>,
}
const NEW: u32 = 1;
const BODY: u32 = 1;
const MIDNIGHT: usize = 1;
const ROW: f32 = 30.0;
const CELL: (f32, f32) = (39.0, 34.0);

impl Calendar {
    pub fn new(id: u32) -> Calendar {
        let today = data::today();
        Calendar { id, today, day: today, month: Date::new(today.y, today.m, 1), events: vec![], monday: true, h24: true, found: Found::default(), stamp: None }
    }
    pub fn size(events: bool) -> (f32, f32) {
        (CELL.0 * 7.0 + 26.0, if events { 460.0 } else { 292.0 })
    }
    fn first(&self) -> Date {
        self.month.week_start(self.monday)
    }
    fn of(&self, d: Date) -> Vec<usize> {
        let (from, to) = (d.at(0), d.at(1440));
        // Something that ends at midnight is over then; something without a length still happens.
        let on = |e: &Event| e.start < to && (e.end > from || e.start >= from);
        (0..self.events.len()).filter(|i| on(&self.events[*i].0)).collect()
    }
    /// Read the calendars again if they or the month are others than last time.
    fn read(&mut self, cx: &mut Cx<Act>) {
        let urls = cx.look.cfg.feeds.calendars.clone();
        let stamp = (self.month, data::events_stamp(&urls));
        if self.stamp.as_ref() == Some(&stamp) {
            return;
        }
        self.stamp = Some(stamp);
        let (found, month, waker) = (self.found.clone(), self.month, cx.waker());
        util::thread("events", move || {
            let e = data::events(&urls, month);
            *found.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
            waker.wake();
        });
    }
    fn renew(&mut self, cx: &mut Cx<Act>) {
        let now = data::today();
        if now != self.today {
            if self.day == self.today {
                self.day = now;
                self.month = Date::new(now.y, now.m, 1);
            }
            self.today = now;
        }
        (self.monday, self.h24) = (cx.look.monday, cx.look.h24);
        cx.after(MIDNIGHT, (86_400 - util::local_now().rem_euclid(86_400) as u32 + 1) * 1000);
        self.read(cx);
        cx.draw();
    }
    fn go(&mut self, cx: &mut Cx<Act>, d: Date) {
        self.day = d;
        self.month = Date::new(d.y, d.m, 1);
        self.read(cx);
        cx.turn(BODY);
    }
}

impl App for Calendar {
    type A = Act;
    fn draw(&self, ui: &mut Ui<Act>) {
        let c = ui.c;
        ui.p.stroke(ui.area(), smooth_kit::win::RADIUS, 1.0, c.rim);
        ui.handle(rect(0.0, 0.0, ui.w, 50.0));
        let title = i18n::capital(&i18n::month_year(self.month));
        let tw = ui.width(&title, 17.0, 700) + 14.0;
        ui.text(&title, rect(19.0, 12.0, tw, 28.0), 17.0, 700, c.text);
        if self.month != Date::new(self.today.y, self.today.m, 1) {
            ui.spot(rect(12.0, 12.0, tw, 28.0), "Go to today", 9.0, Act::Today).tip = Some("Go to today".into());
        }
        ui.icon_button(rect(ui.w - 74.0, 12.0, 28.0, 28.0), g::LEFT, "Last month", false, Act::Month(-1));
        ui.icon_button(rect(ui.w - 42.0, 12.0, 28.0, 28.0), g::RIGHT, "Next month", false, Act::Month(1));
        let first = self.first();
        let x = |i: usize| 13.0 + CELL.0 * i as f32;
        for i in 0..7 {
            let name: String = i18n::weekday_short(first.add(i as i64).weekday()).chars().take(2).collect();
            ui.center(&i18n::capital(&name), rect(x(i), 48.0, CELL.0, 20.0), 11.0, 600, c.faint);
        }
        let busy: HashSet<Date> = (0..42).map(|i| first.add(i)).filter(|d| !self.of(*d).is_empty()).collect();
        for i in 0..42usize {
            let d = first.add(i as i64);
            let r = rect(x(i % 7), 70.0 + CELL.1 * (i / 7) as f32, CELL.0, CELL.1);
            let spot = r.center(32.0, 32.0);
            let (now, chosen) = (d == self.today, d == self.day);
            if now {
                ui.p.fill(spot, 11.0, c.accent);
            } else if chosen {
                ui.p.fill(spot, 11.0, c.raised);
            }
            if now && chosen {
                ui.p.stroke(spot.inset(-2.0, -2.0), 13.0, 1.5, c.accent.alpha(0.55));
            }
            let col = if now {
                c.on_accent
            } else if d.m != self.month.m {
                c.faint
            } else {
                c.text
            };
            ui.center(&d.d.to_string(), spot, 13.0, if now || chosen { 700 } else { 400 }, col);
            if busy.contains(&d) {
                ui.p.circle(r.cx(), spot.bottom() - 4.5, 1.8, if now { c.on_accent } else { c.accent });
            }
            ui.spot(spot, &i18n::long_date(d), 11.0, Act::Day(d));
        }
        if !data::widget(self.id).events {
            return;
        }
        let y = 70.0 + CELL.1 * 6.0 + 6.0;
        ui.line(18.0, y, ui.w - 36.0);
        let name = match self.day.days() - self.today.days() {
            0 => "Today".to_string(),
            1 => "Tomorrow".to_string(),
            -1 => "Yesterday".to_string(),
            _ => i18n::capital(&i18n::long_date(self.day)),
        };
        ui.text(&name, rect(19.0, y + 7.0, ui.w - 38.0, 22.0), 13.0, 600, c.text);
        let list = self.of(self.day);
        let area = rect(0.0, y + 30.0, ui.w, ui.h - y - 30.0 - 50.0);
        if list.is_empty() {
            ui.center("Nothing planned", area, 12.5, 400, c.faint);
        }
        ui.region(BODY, area, (list.len() as f32 * ROW) as f64);
        ui.field(rect(12.0, ui.h - 44.0, ui.w - 24.0, 32.0), NEW, "Add, like \u{201c}Lunch 1pm\u{201d}", Some(g::ADD));
    }
    fn body(&self, _: u32, ui: &mut Ui<Act>, top: f64) {
        let c = ui.c;
        for (n, i) in self.of(self.day).into_iter().enumerate() {
            let y = (n as f64 * ROW as f64 - top) as f32;
            if y + ROW < 0.0 || y > ui.h {
                continue;
            }
            let e = &self.events[i].0;
            ui.p.fill(rect(20.0, y + 6.0, 3.0, ROW - 12.0), 1.5, c.accent);
            let time = if e.all_day || e.start < self.day.at(0) { "All day".into() } else { date::clock(e.start.rem_euclid(86_400) / 60, self.h24) };
            ui.text(&time, rect(31.0, y, 62.0, ROW), 11.5, 600, c.dim);
            let a = rect(94.0, y, ui.w - 94.0 - 16.0, ROW);
            ui.text(&e.title, a, 13.0, 400, c.text);
            let more = if e.place.is_empty() { e.title.clone() } else { format!("{} · {}", e.title, e.place) };
            let cut = ui.width(&e.title, 13.0, 400) > a.w || !e.place.is_empty();
            ui.spot(rect(10.0, y + 1.0, ui.w - 20.0, ROW - 2.0), &e.title, 9.0, Act::Row(i)).tip = cut.then_some(more);
        }
    }
    fn opened(&mut self, cx: &mut Cx<Act>) {
        self.renew(cx);
    }
    fn clock(&mut self, cx: &mut Cx<Act>) {
        self.renew(cx);
    }
    fn timer(&mut self, cx: &mut Cx<Act>, _: usize) {
        self.renew(cx);
    }
    fn changed(&mut self, cx: &mut Cx<Act>) {
        self.renew(cx);
    }
    fn woken(&mut self, cx: &mut Cx<Act>) {
        if let Some(e) = self.found.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.events = e;
            cx.draw();
        }
    }
    fn wheel(&mut self, cx: &mut Cx<Act>, notches: f32, _: bool) -> bool {
        // Over the month the wheel turns its pages.
        let over = cx.io.pointer.is_some_and(|p| p.1 < 70.0 + CELL.1 * 6.0);
        if over && notches.abs() >= 0.99 {
            self.act(cx, Act::Month(if notches > 0.0 { -1 } else { 1 }));
        }
        over
    }
    fn mouse(&mut self, cx: &mut Cx<Act>, m: &Mouse<Act>) -> bool {
        if m.kind == MouseKind::Right {
            let mine = match m.at {
                Some(Act::Row(i)) if self.events[i].1 => Some(i),
                _ => None,
            };
            match mine {
                Some(i) => cx.menu(vec![Item::new(g::BIN, "Delete", Act::Delete(i)).bad()]),
                None => cx.menu(widget::menu(self.id, vec![Item::choice("List the events of a day", data::widget(self.id).events, Act::Events)], Act::All)),
            }
        }
        false
    }
    fn entered(&mut self, cx: &mut Cx<Act>, _: u32) {
        let Some(e) = quickadd::parse(&cx.text(NEW), self.today, self.day) else { return };
        cx.set_text(NEW, "");
        // Without a time it lasts all day; the file says so by midnight.
        data::change_events(|all| all.push(OwnEvent { title: e.title, start: e.day.at(e.minutes.unwrap_or(0)) }));
        self.go(cx, e.day);
    }
    fn act(&mut self, cx: &mut Cx<Act>, a: Act) {
        match a {
            Act::Day(d) => self.go(cx, d),
            Act::Month(n) => {
                self.month = self.month.add_months(n);
                self.read(cx);
            }
            Act::Today => self.go(cx, self.today),
            Act::Row(_) => {}
            Act::Delete(i) => {
                if let Some((e, true)) = self.events.get(i).cloned() {
                    data::change_events(|all| {
                        if let Some(at) = all.iter().position(|o| o.title == e.title && o.start == e.start) {
                            all.remove(at);
                        }
                    });
                    self.read(cx);
                }
            }
            Act::Events => {
                data::change_widget(self.id, |w| w.events = !w.events);
                let w = data::widget(self.id);
                let (x, y) = Self::size(w.events);
                cx.zoom(w.zoom, x, y);
            }
            Act::All(a) => widget::act(self.id, cx, a, Self::size(data::widget(self.id).events)),
        }
    }
    fn moving(&mut self, _: &mut Cx<Act>, at: &mut (i32, i32, i32, i32)) {
        widget::snap(self.id, at);
    }
    fn placed(&mut self, _: &mut Cx<Act>, at: (i32, i32, i32, i32)) {
        data::change_widget(self.id, |w| w.at = Some((at.0, at.1)));
    }
}
