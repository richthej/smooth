//! Things to do.
use crate::data;
use crate::widget::{self, Common};
use smooth_core::date::{self, Date};
use smooth_core::store::{OwnEvent, Todo};
use smooth_core::{i18n, quickadd};
use smooth_kit::{g, rect, App, Cx, Item, Mouse, MouseKind, Role, Ui};

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Done(usize),
    /// The row itself: a second click edits it.
    Row(usize),
    Edit(usize),
    Delete(usize),
    Day(usize, i64),
    Clear,
    All(Common),
}
pub struct List {
    pub id: u32,
    pub todos: Vec<Todo>,
    pub today: Date,
    editing: Option<usize>,
    note: String,
}
const NEW: u32 = 1;
const EDIT: u32 = 2;
const BODY: u32 = 1;
const ROW: f32 = 34.0;
const NOTE: usize = 1;
const MIDNIGHT: usize = 2;

impl List {
    pub const SIZE: (f32, f32) = (290.0, 360.0);
    pub fn new(id: u32) -> List {
        List { id, todos: data::todos(), today: data::today(), editing: None, note: String::new() }
    }
    /// What is to be done first, what is done last. Numbers are those in the file.
    fn order(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.todos.len()).collect();
        v.sort_by_key(|i| (self.todos[*i].done, if self.todos[*i].done { self.today } else { self.todos[*i].day.max(self.today) }, *i));
        v
    }
    fn change(&mut self, cx: &mut Cx<Act>, i: usize, f: impl FnOnce(&mut Vec<Todo>, usize)) {
        let Some(old) = self.todos.get(i).cloned() else { return };
        self.todos = data::change_todos(|all| {
            // Somebody else may have changed the list meanwhile.
            let at = if all.get(i) == Some(&old) { Some(i) } else { all.iter().position(|t| *t == old) };
            if let Some(at) = at {
                f(all, at);
            }
        });
        cx.draw();
    }
    fn day(&self, d: Date) -> String {
        match d.days() - self.today.days() {
            ..=0 => String::new(),
            1 => "Tomorrow".into(),
            2..=6 => i18n::capital(i18n::weekday_short(d.weekday())),
            _ => format!("{} {}", i18n::month(d.m).chars().take(3).collect::<String>(), d.d),
        }
    }
    fn midnight(&mut self, cx: &mut Cx<Act>) {
        self.today = data::today();
        let left = 86_400 - smooth_platform::util::local_now().rem_euclid(86_400);
        cx.after(MIDNIGHT, (left as u32 + 1) * 1000);
        cx.draw();
    }
}

impl App for List {
    type A = Act;
    fn draw(&self, ui: &mut Ui<Act>) {
        let c = ui.c;
        ui.p.stroke(ui.area(), smooth_kit::win::RADIUS, 1.0, c.rim);
        ui.handle(rect(0.0, 0.0, ui.w, 52.0));
        ui.handle(rect(0.0, ui.h - 14.0, ui.w, 14.0));
        let open = self.todos.iter().filter(|t| !t.done).count();
        ui.text("To do", rect(18.0, 14.0, 160.0, 26.0), 18.0, 700, c.text);
        let done = self.todos.len() - open;
        if done > 0 {
            let r = rect(ui.w - 108.0, 14.0, 92.0, 26.0);
            ui.right("Clear done", r.inset(8.0, 0.0), 12.0, 600, c.dim);
            ui.spot(r, "Clear done", 8.0, Act::Clear);
        } else if open > 0 {
            ui.right(&open.to_string(), rect(ui.w - 60.0, 14.0, 42.0, 26.0), 15.0, 600, c.accent);
        }
        ui.field(rect(12.0, 48.0, ui.w - 24.0, 34.0), NEW, "Add something, like \u{201c}Call Sam Friday\u{201d}", Some(g::ADD));
        let area = rect(0.0, 90.0, ui.w, ui.h - 90.0 - 12.0);
        if self.todos.is_empty() {
            ui.empty(area, g::CHECK, "Nothing to do", "Type above to add the first thing");
        }
        ui.region(BODY, area, (self.todos.len() as f32 * ROW) as f64);
        if !self.note.is_empty() {
            let r = rect(12.0, ui.h - 44.0, ui.w - 24.0, 32.0);
            ui.p.fill(r, 10.0, c.solid);
            ui.p.fill(r, 10.0, c.raised);
            ui.center(&self.note, r.inset(10.0, 0.0), 12.0, 500, c.text);
        }
    }
    fn body(&self, _: u32, ui: &mut Ui<Act>, top: f64) {
        let c = ui.c;
        for (n, i) in self.order().into_iter().enumerate() {
            let y = (n as f64 * ROW as f64 - top) as f32;
            if y + ROW < 0.0 || y > ui.h {
                continue;
            }
            let t = &self.todos[i];
            let r = rect(10.0, y, ui.w - 20.0, ROW);
            let tick = rect(r.x + 4.0, y + 4.0, 26.0, 26.0);
            if self.editing == Some(i) {
                ui.p.fill(rect(tick.right(), y + 2.0, r.right() - tick.right(), ROW - 4.0), 8.0, c.raised);
                let a = rect(tick.right() + 6.0, y, r.right() - tick.right() - 14.0, ROW);
                ui.edit(a, a, EDIT, "", 13.5);
            } else {
                let day = if t.done { String::new() } else { self.day(t.day) };
                let dw = if day.is_empty() { 0.0 } else { ui.width(&day, 11.5, 600) + 10.0 };
                let a = rect(tick.right() + 6.0, y, r.right() - tick.right() - 12.0 - dw, ROW);
                ui.text(&t.text, a, 13.5, 400, if t.done { c.faint } else { c.text });
                let w = ui.width(&t.text, 13.5, 400);
                if t.done {
                    ui.p.fill(rect(a.x, a.cy() + 0.5, w.min(a.w), 1.0), 0.0, c.faint);
                }
                if dw > 0.0 {
                    ui.right(&day, rect(r.right() - dw - 4.0, y, dw, ROW), 11.5, 600, c.accent);
                }
                let s = ui.spot(r.inset(0.0, 1.0), &t.text, 9.0, Act::Row(i));
                s.tip = (w > a.w).then(|| t.text.clone());
            }
            if t.done {
                ui.p.circle(tick.cx(), tick.cy(), 8.5, c.accent.alpha(0.75));
                ui.p.icon(g::CHECK, tick, 10.0, c.on_accent);
            } else {
                ui.p.arc(tick.cx(), tick.cy(), 8.0, 1.5, 0.0, 1.0, c.dim);
            }
            ui.spot(tick, &t.text, 13.0, Act::Done(i)).role = Role::Toggle(t.done);
        }
    }
    fn opened(&mut self, cx: &mut Cx<Act>) {
        self.midnight(cx);
    }
    fn clock(&mut self, cx: &mut Cx<Act>) {
        self.midnight(cx);
    }
    fn timer(&mut self, cx: &mut Cx<Act>, id: usize) {
        match id {
            NOTE => self.note.clear(),
            _ => self.midnight(cx),
        }
        cx.draw();
    }
    fn changed(&mut self, cx: &mut Cx<Act>) {
        let now = data::todos();
        if now != self.todos {
            self.todos = now;
            if self.editing.take().is_some() {
                cx.focus(None);
            }
        }
    }
    fn mouse(&mut self, cx: &mut Cx<Act>, m: &Mouse<Act>) -> bool {
        let row = match m.at {
            Some(Act::Row(i) | Act::Done(i)) => Some(i),
            _ => None,
        };
        match (m.kind, row) {
            (MouseKind::Right, row) => {
                let own = row.map_or(vec![], |i| {
                    vec![
                        Item::new(g::EDIT, "Edit", Act::Edit(i)),
                        Item::choice("Today", self.todos[i].day <= self.today, Act::Day(i, 0)),
                        Item::choice("Tomorrow", self.todos[i].day == self.today.add(1), Act::Day(i, 1)),
                        Item::choice("In a week", self.todos[i].day == self.today.add(7), Act::Day(i, 7)),
                        Item::new(g::BIN, "Delete", Act::Delete(i)).bad(),
                    ]
                });
                // What concerns one thing should not drown in what concerns the widget.
                cx.menu(if own.is_empty() { widget::menu(self.id, own, Act::All) } else { own });
            }
            (MouseKind::Double, Some(i)) if matches!(m.at, Some(Act::Row(_))) => {
                self.act(cx, Act::Edit(i));
                return true;
            }
            _ => {}
        }
        false
    }
    fn entered(&mut self, cx: &mut Cx<Act>, f: u32) {
        let text = cx.text(f).trim().to_string();
        if f == EDIT {
            cx.focus(None);
            return;
        }
        let Some(e) = quickadd::parse(&text, self.today, self.today) else { return };
        cx.set_text(NEW, "");
        match e.minutes {
            None => self.todos = data::change_todos(|all| all.push(Todo { text: e.title, done: false, day: e.day })),
            Some(m) => {
                // Something at a certain time is an event, as in Smooth.
                self.note = format!("In the calendar: {} {}", i18n::weekday_short(e.day.weekday()), date::clock(m, cx.look.h24));
                data::change_events(|all| all.push(OwnEvent { title: e.title, start: e.day.at(m) }));
                cx.after(NOTE, 4000);
            }
        }
        cx.draw();
    }
    fn left(&mut self, cx: &mut Cx<Act>, f: u32, escaped: bool) {
        if f == EDIT {
            let text = cx.text(EDIT).trim().to_string();
            if let Some(i) = self.editing.take() {
                if !escaped && !text.is_empty() {
                    self.change(cx, i, |all, i| all[i].text = text);
                }
            }
        }
    }
    fn act(&mut self, cx: &mut Cx<Act>, a: Act) {
        match a {
            Act::Done(i) => self.change(cx, i, |all, i| all[i].done = !all[i].done),
            Act::Row(_) => {}
            Act::Edit(i) => {
                if let Some(t) = self.todos.get(i) {
                    cx.set_text(EDIT, &t.text);
                    cx.focus(Some(EDIT));
                    self.editing = Some(i);
                }
            }
            Act::Delete(i) => self.change(cx, i, |all, i| {
                all.remove(i);
            }),
            Act::Day(i, ahead) => {
                let day = self.today.add(ahead);
                self.change(cx, i, |all, i| all[i].day = day);
            }
            Act::Clear => self.todos = data::change_todos(|all| all.retain(|t| !t.done)),
            Act::All(a) => widget::act(self.id, cx, a, Self::SIZE),
        }
    }
    fn moving(&mut self, _: &mut Cx<Act>, at: &mut (i32, i32, i32, i32)) {
        widget::snap(self.id, at);
    }
    fn placed(&mut self, _: &mut Cx<Act>, at: (i32, i32, i32, i32)) {
        data::change_widget(self.id, |w| w.at = Some((at.0, at.1)));
    }
}
