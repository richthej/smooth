//! The clock, with figures or with hands.
use crate::data::{self, today};
use crate::widget::{self, Common};
use smooth_core::{date, i18n};
use smooth_kit::{rect, App, Cx, Item, Mouse, Ui};
use smooth_platform::util::local_now;

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Hands(bool),
    Seconds,
    All(Common),
}
pub struct Clock {
    pub id: u32,
    /// Local seconds; kept so that a picture of it can show any time.
    pub now: i64,
    pub h24: bool,
}
const TICK: usize = 1;

impl Clock {
    pub fn new(id: u32) -> Clock {
        Clock { id, now: local_now(), h24: true }
    }
    pub fn size(hands: bool) -> (f32, f32) {
        if hands {
            (190.0, 190.0)
        } else {
            (300.0, 138.0)
        }
    }
    fn tick(&mut self, cx: &mut Cx<Act>) {
        (self.now, self.h24) = (local_now(), cx.look.h24);
        cx.draw();
        // The next change is at the full minute, or second. A little later rather than too early.
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() % 60_000) as u32;
        let wait = if data::widget(self.id).seconds { 1000 - ms % 1000 } else { 60_000 - ms };
        cx.after(TICK, wait + 5);
    }
    fn figures(&self, ui: &mut Ui<Act>, seconds: bool) {
        let c = ui.c;
        let t = date::clock(self.now.rem_euclid(86_400) / 60, self.h24);
        let (mut time, half) = match t.split_once(' ') {
            Some((a, b)) => (a.to_string(), b.to_string()),
            None => (t, String::new()),
        };
        if seconds {
            time += &format!(":{:02}", self.now % 60);
        }
        let size = if seconds { 52.0 } else { 68.0 };
        let (w, hw) = (ui.width(&time, size, 300), if half.is_empty() { 0.0 } else { ui.width(&half, 17.0, 600) + 7.0 });
        let x = (ui.w - w - hw) / 2.0;
        ui.text(&time, rect(x, 12.0, w + 4.0, 80.0), size, 300, c.text);
        if !half.is_empty() {
            ui.text(&half, rect(x + w + 7.0, 58.0, hw, 22.0), 17.0, 600, c.dim);
        }
        ui.center(&i18n::capital(&i18n::long_date(date::Date::of(self.now))), rect(16.0, 94.0, ui.w - 32.0, 24.0), 15.0, 500, c.accent);
    }
    fn hands(&self, ui: &mut Ui<Act>, seconds: bool) {
        let c = ui.c;
        let (x, y, r) = (ui.w / 2.0, ui.h / 2.0, ui.w / 2.0 - 13.0);
        let at = |turn: f32, len: f32| {
            let (s, co) = (turn * std::f32::consts::TAU).sin_cos();
            (x + len * s, y - len * co)
        };
        for i in 0..60 {
            let t = i as f32 / 60.0;
            let (len, w, col) = if i % 5 == 0 { (9.0, 2.6, c.dim) } else { (4.0, 1.3, c.faint) };
            ui.p.line(at(t, r - len), at(t, r), w, col);
        }
        let d = today();
        ui.center(&format!("{} {}", i18n::weekday_short(d.weekday()), d.d), rect(x - 50.0, y + r * 0.34, 100.0, 18.0), 12.5, 600, c.accent);
        let s = self.now.rem_euclid(43_200) as f32;
        let (hour, minute) = (s / 43_200.0, (s / 3600.0).fract());
        // To the full minute without the third hand, so that it does not look as if it hung.
        let minute = if seconds { minute } else { (minute * 60.0).floor() / 60.0 };
        ui.p.line(at(hour + 0.5, 7.0), at(hour, r * 0.52), 6.0, c.text);
        ui.p.line(at(minute + 0.5, 9.0), at(minute, r * 0.8), 4.0, c.text);
        if seconds {
            let t = (self.now % 60) as f32 / 60.0;
            ui.p.line(at(t + 0.5, 14.0), at(t, r * 0.86), 1.6, c.accent);
        }
        ui.p.circle(x, y, 5.0, c.accent);
    }
}

impl App for Clock {
    type A = Act;
    fn draw(&self, ui: &mut Ui<Act>) {
        let w = data::widget(self.id);
        ui.handle(ui.area());
        ui.p.stroke(ui.area(), smooth_kit::win::RADIUS, 1.0, ui.c.rim);
        if w.hands {
            self.hands(ui, w.seconds);
        } else {
            self.figures(ui, w.seconds);
        }
    }
    fn opened(&mut self, cx: &mut Cx<Act>) {
        self.tick(cx);
    }
    fn timer(&mut self, cx: &mut Cx<Act>, _: usize) {
        self.tick(cx);
    }
    fn clock(&mut self, cx: &mut Cx<Act>) {
        self.tick(cx);
    }
    fn changed(&mut self, cx: &mut Cx<Act>) {
        self.tick(cx);
    }
    fn mouse(&mut self, cx: &mut Cx<Act>, m: &Mouse<Act>) -> bool {
        if widget::right(m) {
            let w = data::widget(self.id);
            let own = vec![Item::choice("Figures", !w.hands, Act::Hands(false)), Item::choice("Hands", w.hands, Act::Hands(true)), Item::line(), Item::choice("Show seconds", w.seconds, Act::Seconds)];
            cx.menu(widget::menu(self.id, own, Act::All));
        }
        false
    }
    fn act(&mut self, cx: &mut Cx<Act>, a: Act) {
        let w = data::widget(self.id);
        match a {
            Act::Hands(on) => {
                data::change_widget(self.id, |w| w.hands = on);
                let (x, y) = Self::size(on);
                cx.zoom(w.zoom, x, y);
            }
            Act::Seconds => {
                data::change_widget(self.id, |w| w.seconds = !w.seconds);
                self.tick(cx);
            }
            Act::All(a) => widget::act(self.id, cx, a, Self::size(w.hands)),
        }
    }
    fn moving(&mut self, _: &mut Cx<Act>, at: &mut (i32, i32, i32, i32)) {
        widget::snap(self.id, at);
    }
    fn placed(&mut self, _: &mut Cx<Act>, at: (i32, i32, i32, i32)) {
        data::change_widget(self.id, |w| w.at = Some((at.0, at.1)));
    }
}
