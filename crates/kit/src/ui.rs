//! The controls. A program draws itself through `Ui` and says on the way what can be clicked.
use smooth_compose::{Align, Bitmap, Painter, TextStyle};
use smooth_core::color::{Color, Palette};
use smooth_core::edit::TextBox;
use smooth_core::{rect, Rect};
use std::collections::HashMap;
use std::rc::Rc;

pub mod g {
    //! Glyphs of Segoe Fluent Icons.
    pub const SETTINGS: char = '\u{E713}';
    pub const SEARCH: char = '\u{E721}';
    pub const REFRESH: char = '\u{E72C}';
    pub const WIFI: [char; 5] = ['\u{EB5E}', '\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}'];
    pub const ETHERNET: char = '\u{E839}';
    pub const OFFLINE: char = '\u{F384}';
    pub const BLUETOOTH: char = '\u{E702}';
    pub const VOLUME: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];
    pub const MUTE: char = '\u{E74F}';
    pub const POWER: char = '\u{E7E8}';
    pub const LOCK: char = '\u{E72E}';
    pub const MOON: char = '\u{E708}';
    pub const RESTART: char = '\u{E777}';
    pub const SIGN_OUT: char = '\u{F3B1}';
    pub const PLAY: char = '\u{F5B0}';
    pub const PAUSE: char = '\u{F8AE}';
    pub const NEXT: char = '\u{F8AD}';
    pub const PREV: char = '\u{F8AC}';
    pub const BELL: char = '\u{EA8F}';
    pub const CALENDAR: char = '\u{E787}';
    pub const ADD: char = '\u{E710}';
    pub const DOWNLOAD: char = '\u{E896}';
    pub const DELETE: char = '\u{E74D}';
    pub const PIN: char = '\u{E718}';
    pub const UNPIN: char = '\u{E77A}';
    pub const CLOSE: char = '\u{E711}';
    pub const CHECK: char = '\u{E73E}';
    pub const RIGHT: char = '\u{E76C}';
    pub const LEFT: char = '\u{E76B}';
    pub const DOWN: char = '\u{E70D}';
    pub const UP: char = '\u{E70E}';
    pub const BACK: char = '\u{E72B}';
    pub const FOLDER: char = '\u{E8B7}';
    pub const FILE: char = '\u{E8A5}';
    pub const GLOBE: char = '\u{E774}';
    pub const CALC: char = '\u{E8EF}';
    pub const COPY: char = '\u{E8C8}';
    pub const PASTE: char = '\u{E77F}';
    pub const CAMERA: char = '\u{E722}';
    pub const MIC: char = '\u{E720}';
    pub const SUN: char = '\u{E706}';
    pub const NIGHT: char = '\u{F08C}';
    pub const TIMER: char = '\u{E916}';
    pub const CLOCK: char = '\u{E823}';
    pub const CPU: char = '\u{E950}';
    pub const MEMORY: char = '\u{EEA0}';
    pub const DISK: char = '\u{EDA2}';
    pub const NETWORK: char = '\u{E968}';
    pub const HEADPHONES: char = '\u{E7F6}';
    pub const SPEAKER: char = '\u{E7F5}';
    pub const KEYBOARD: char = '\u{E765}';
    pub const PERSON: char = '\u{E77B}';
    pub const BRUSH: char = '\u{E771}';
    pub const APPS: char = '\u{E71D}';
    pub const INFO: char = '\u{E946}';
    pub const LINK: char = '\u{E71B}';
    pub const SHIELD: char = '\u{EA18}';
    pub const PICTURE: char = '\u{E8B9}';
    pub const TEXT: char = '\u{E8D2}';
    pub const MORE: char = '\u{E712}';
    pub const LEAF: char = '\u{EC0A}';
    pub const SPEED: char = '\u{EC4A}';
    pub const CODE: char = '\u{E943}';
    pub const HOME: char = '\u{E80F}';
    pub const HIDE: char = '\u{ED1A}';
    pub const WINDOW: char = '\u{E8A7}';
    pub const FOCUS: char = '\u{F272}';
    pub const TODO: char = '\u{E9D5}';
    pub const STASH: char = '\u{F0E3}';
    pub const BOLT: char = '\u{E945}';
    pub const SCREEN: char = '\u{E7F4}';
    pub const PLACE: char = '\u{E707}';
    pub const CAST: char = '\u{EC15}';
    pub const PICKER: char = '\u{EF3C}';
    pub const ACCESS: char = '\u{E776}';
    pub const EDIT: char = '\u{E70F}';
    pub const KEY: char = '\u{E8D7}';
    pub const STOP: char = '\u{E71A}';
    pub const BATTERY: [char; 11] = ['\u{E850}', '\u{E851}', '\u{E852}', '\u{E853}', '\u{E854}', '\u{E855}', '\u{E856}', '\u{E857}', '\u{E858}', '\u{E859}', '\u{E83F}'];
    pub const CHARGING: [char; 11] = ['\u{E85A}', '\u{E85B}', '\u{E85C}', '\u{E85D}', '\u{E85E}', '\u{E85F}', '\u{E860}', '\u{E861}', '\u{E862}', '\u{E83E}', '\u{EA93}'];
    pub const MIN: char = '\u{E921}';
    pub const MAX: char = '\u{E922}';
    pub const UNMAX: char = '\u{E923}';
    pub const SHUT: char = '\u{E8BB}';
    pub const FORWARD: char = '\u{E72A}';
    pub const CUT: char = '\u{E8C6}';
    pub const RENAME: char = '\u{E8AC}';
    pub const UNDO: char = '\u{E7A7}';
    pub const LIST: char = '\u{EA37}';
    pub const GRID: char = '\u{F0E2}';
    pub const PANE: char = '\u{E90D}';
    pub const SPLIT: char = '\u{E89A}';
    pub const NEW_FOLDER: char = '\u{E8F4}';
    pub const DESKTOP: char = '\u{E8FC}';
    pub const DOCUMENT: char = '\u{E8A5}';
    pub const MUSIC: char = '\u{E8D6}';
    pub const VIDEO: char = '\u{E714}';
    pub const DRIVE: char = '\u{EDA2}';
    pub const USB: char = '\u{E88E}';
    pub const CLOUD: char = '\u{E753}';
    pub const BIN: char = '\u{E74D}';
    pub const STAR: char = '\u{E734}';
    pub const STARRED: char = '\u{E735}';
    pub const SHUFFLE: char = '\u{E8B1}';
    pub const REPEAT: char = '\u{E8EE}';
    pub const SORT: char = '\u{E8CB}';
    pub const TERMINAL: char = '\u{E756}';
    pub const EYE: char = '\u{E7B3}';
    pub const ZIP: char = '\u{F012}';
    pub const HISTORY: char = '\u{E81C}';
    pub const FILTER: char = '\u{E71C}';
    pub const SUNRISE: char = '\u{E793}';
    pub const RING: char = '\u{EA3A}';
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Toggle(bool),
    Radio(bool),
    Slider,
    Field(u32),
    /// The button that makes a window as large as the screen: Windows shows its layouts there.
    Max,
}

#[derive(Clone, Debug)]
pub struct Spot<A> {
    pub r: Rect,
    pub act: Option<A>,
    pub label: String,
    pub role: Role,
    /// Corner radius of the hover highlight; `None`: no highlight.
    pub glow: Option<f32>,
    /// Shown in a bubble while the pointer rests here.
    pub tip: Option<String>,
}

/// Everything a view declares besides what it paints.
pub struct Out<A> {
    pub spots: Vec<Spot<A>>,
    /// The parts that scroll: which one, where, how high it is inside.
    pub bodies: Vec<(u32, Rect, f64)>,
    /// Where the window can be taken hold of.
    pub handles: Vec<Rect>,
    pub caret: Option<Rect>,
    /// Text fields: where the text starts, and its size.
    pub edits: Vec<(u32, Rect, f32)>,
    /// Edges between two parts that can be moved sideways.
    pub sizers: Vec<Rect>,
}
impl<A> Default for Out<A> {
    fn default() -> Self {
        Out { spots: vec![], bodies: vec![], handles: vec![], caret: None, edits: vec![], sizers: vec![] }
    }
}

/// What a window keeps for its program between two paintings.
#[derive(Default)]
pub struct Io {
    pub fields: HashMap<u32, TextBox>,
    pub focus: Option<u32>,
    /// The window is the one in use.
    pub active: bool,
    pub maximized: bool,
    pub size: (f32, f32),
    pub pointer: Option<(f32, f32)>,
    /// What is being clicked, for a menu that belongs to it.
    pub under: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Primary,
    Normal,
    Quiet,
    Danger,
}

pub struct Ui<'a, 'p, A> {
    pub p: &'a mut Painter<'p>,
    pub c: Palette,
    pub io: &'a Io,
    pub out: Out<A>,
    pub w: f32,
    pub h: f32,
}

impl<'a, 'p, A: Clone + PartialEq> Ui<'a, 'p, A> {
    pub fn new(p: &'a mut Painter<'p>, c: Palette, io: &'a Io, w: f32, h: f32) -> Self {
        Ui { p, c, io, out: Out::default(), w, h }
    }
    pub fn area(&self) -> Rect {
        rect(0.0, 0.0, self.w, self.h)
    }
    /// The part that is being painted. Long lists look here to know which rows are wanted.
    pub fn seen(&self) -> Rect {
        self.p.seen()
    }
    pub fn style(size: f32, weight: u16, color: Color, align: Align) -> TextStyle {
        TextStyle { size, weight, align, color, wrap: false }
    }
    pub fn text(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Left));
    }
    pub fn center(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Center));
    }
    pub fn right(&self, s: &str, r: Rect, size: f32, weight: u16, color: Color) {
        self.p.text(s, r, Self::style(size, weight, color, Align::Right));
    }
    /// Wrapped text. Returns its height.
    pub fn para(&self, s: &str, r: Rect, size: f32, color: Color) -> f32 {
        let h = self.p.height(s, size, 400, r.w);
        self.p.text(s, rect(r.x, r.y, r.w, h.min(r.h) + 1.0), TextStyle { size, weight: 400, align: Align::Left, color, wrap: true });
        h
    }
    pub fn width(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.p.measure(s, size, weight)
    }
    pub fn card(&self, r: Rect) {
        self.p.fill(r, 14.0, self.c.card);
    }
    pub fn line(&self, x: f32, y: f32, w: f32) {
        self.p.fill(rect(x, y, w, 1.0), 0.0, self.c.line);
    }
    /// A part that scrolls by itself. What is in it comes from `App::body`.
    pub fn region(&mut self, id: u32, r: Rect, total: f64) {
        self.out.bodies.push((id, r, total));
    }
    pub fn handle(&mut self, r: Rect) {
        self.out.handles.push(r);
    }
    pub fn sizer(&mut self, r: Rect) {
        self.out.sizers.push(r);
    }
    pub fn spot(&mut self, r: Rect, label: &str, glow: f32, act: A) -> &mut Spot<A> {
        self.out.spots.push(Spot { r, act: Some(act), label: label.into(), role: Role::Button, glow: Some(glow), tip: None });
        self.out.spots.last_mut().unwrap()
    }
    /// An icon alone; its name shows when the pointer rests on it.
    pub fn icon_button(&mut self, r: Rect, glyph: char, label: &str, on: bool, act: A) -> &mut Spot<A> {
        let q = (r.h / 2.0).min(9.0);
        if on {
            self.p.fill(r, q, self.c.raised);
        }
        self.p.icon(glyph, r, 15.0, if on { self.c.text } else { self.c.dim });
        let s = self.spot(r, label, q, act);
        s.tip = Some(label.into());
        s
    }
    /// The same, but it cannot be used at the moment.
    pub fn icon_off(&self, r: Rect, glyph: char) {
        self.p.icon(glyph, r, 15.0, self.c.faint.alpha(self.c.faint.a * 0.55));
    }
    pub fn button(&mut self, r: Rect, glyph: Option<char>, label: &str, tone: Tone, act: A) -> &mut Spot<A> {
        let (bg, fg) = match tone {
            Tone::Primary => (self.c.accent, self.c.on_accent),
            Tone::Normal => (self.c.track, self.c.text),
            Tone::Quiet => (Color::BLACK.alpha(0.0), self.c.dim),
            Tone::Danger => (self.c.bad.alpha(0.18), self.c.bad),
        };
        let q = (r.h / 2.0).min(11.0);
        self.p.fill(r, q, bg);
        match glyph {
            Some(gl) => {
                let w = self.width(label, 13.0, 600) + 24.0;
                let mut row = r.center(w.min(r.w - 12.0), r.h);
                self.p.icon(gl, row.cut_left(16.0), 14.0, fg);
                row.cut_left(8.0);
                self.text(label, row.inset(-1.0, 0.0), 13.0, 600, fg);
            }
            None => self.center(label, r.inset(6.0, 0.0), 13.0, 600, fg),
        }
        self.spot(r, label, q, act)
    }
    /// How wide `button` wants to be.
    pub fn button_width(&self, glyph: bool, label: &str) -> f32 {
        (self.width(label, 13.0, 600) + if glyph { 52.0 } else { 30.0 }).ceil()
    }
    pub fn toggle(&mut self, r: Rect, on: bool, label: &str, act: A) {
        self.text(label, rect(r.x + 12.0, r.y, r.w - 72.0, r.h), 13.0, 400, self.c.text);
        let t = rect(r.right() - 52.0, r.cy() - 11.0, 40.0, 22.0);
        self.p.fill(t, 11.0, if on { self.c.accent } else { self.c.track });
        self.p.circle(if on { t.right() - 11.0 } else { t.x + 11.0 }, t.cy(), 7.5, if on { self.c.on_accent } else { self.c.dim });
        self.spot(r, label, 10.0, act).role = Role::Toggle(on);
    }
    pub fn segments(&mut self, r: Rect, items: &[(&str, bool, A)]) {
        self.p.fill(r, 10.0, self.c.well);
        let cells = r.inset(3.0, 3.0).columns(items.len(), 3.0);
        for ((label, on, act), cell) in items.iter().zip(cells) {
            if *on {
                self.p.fill(cell, 7.5, self.c.raised);
            }
            self.center(label, cell.inset(4.0, 0.0), 12.5, if *on { 600 } else { 400 }, if *on { self.c.text } else { self.c.dim });
            self.spot(cell, label, 7.5, act.clone()).role = Role::Radio(*on);
        }
    }
    /// A text field with its box.
    pub fn field(&mut self, r: Rect, id: u32, hint: &str, glyph: Option<char>) {
        let on = self.io.focus == Some(id);
        let q = (r.h / 2.0).min(10.0);
        self.p.fill(r, q, if on { self.c.raised } else { self.c.well });
        if on {
            self.p.stroke(r, q, 1.5, self.c.accent.alpha(0.8));
        }
        let mut a = r.inset(11.0, 0.0);
        if let Some(gl) = glyph {
            self.p.icon(gl, a.cut_left(16.0), 13.0, self.c.dim);
            a.cut_left(8.0);
        }
        self.edit(a, r, id, hint, 13.0);
    }
    /// The text of a field, its selection and its caret, without a box. `hit` is where a click means it.
    pub fn edit(&mut self, a: Rect, hit: Rect, id: u32, hint: &str, size: f32) {
        self.out.spots.push(Spot { r: hit, act: None, label: hint.into(), role: Role::Field(id), glow: None, tip: None });
        let empty = TextBox::default();
        let t = self.io.fields.get(&id).unwrap_or(&empty);
        let on = self.io.focus == Some(id);
        let shown = if on { t.display_text() } else { t.text.clone() };
        if shown.is_empty() {
            self.text(hint, a, size, 400, self.c.faint);
        }
        let x = |at: usize| self.p.measure(&shown.chars().take(at).collect::<String>(), size, 400);
        let caret = x(if on { t.display_caret() } else { t.caret });
        let (l, r) = t.selection();
        let shift = if on { (caret - a.w + 4.0).max(0.0) } else { 0.0 };
        let marked = (on && l != r).then(|| (x(l), x(r)));
        self.out.edits.push((id, rect(a.x - shift, a.y, a.w + shift, a.h), size));
        self.p.clip(a.inset(-1.0, 0.0));
        if let Some((l, r)) = marked {
            self.p.fill(rect(a.x + l - shift, a.cy() - size * 0.75, r - l, size * 1.5), 4.0, self.c.accent.alpha(0.35));
        }
        if !shown.is_empty() {
            let room = if on { a.w + shift + 1000.0 } else { a.w };
            self.text(&shown, rect(a.x - shift, a.y, room, a.h), size, 400, self.c.text);
        }
        self.p.unclip();
        if on {
            self.out.caret = Some(rect(a.x + caret - shift, a.cy() - size * 0.7, 1.6, size * 1.4));
        }
    }
    pub fn picture(&self, b: &Option<Rc<Bitmap>>, r: Rect, stand_in: char) {
        match b {
            Some(b) => self.p.image_fit(b, r, 1.0),
            None => self.p.icon(stand_in, r, r.h * 0.72, self.c.faint),
        }
    }
    pub fn empty(&self, r: Rect, glyph: char, title: &str, sub: &str) {
        let a = r.center((r.w - 40.0).min(420.0), 96.0);
        self.p.icon(glyph, rect(a.x, a.y, a.w, 34.0), 28.0, self.c.faint);
        self.center(title, rect(a.x, a.y + 44.0, a.w, 20.0), 14.0, 600, self.c.dim);
        self.center(sub, rect(a.x, a.y + 66.0, a.w, 18.0), 12.5, 400, self.c.faint);
    }
    /// The three buttons of a window. Returns how much room they took.
    pub fn window_buttons(&mut self, top: f32, min: A, max: A, close: A) -> f32 {
        let (w, h) = (44.0, 34.0);
        let maximized = self.io.maximized;
        let x = self.w - w * 3.0 - 5.0;
        let col = if self.io.active { self.c.dim } else { self.c.faint };
        for (i, (glyph, label, act)) in
            [(g::MIN, "Minimize", min), (if maximized { g::UNMAX } else { g::MAX }, if maximized { "Restore" } else { "Maximize" }, max), (g::SHUT, "Close", close)].into_iter().enumerate()
        {
            let r = rect(x + w * i as f32, top, w, h);
            self.p.icon(glyph, r, 10.0, col);
            let s = self.spot(r.inset(2.0, 1.0), label, 8.0, act);
            if i == 1 {
                s.role = Role::Max;
            }
        }
        w * 3.0 + 5.0
    }
}

/// `1,5 GB` style, short.
pub fn bytes(n: u64) -> String {
    if n < 1000 {
        return format!("{n} B");
    }
    let f = n as f64;
    let (v, u) = match f {
        f if f >= 1e12 => (f / 1099511627776.0, "TB"),
        f if f >= 1e9 => (f / 1073741824.0, "GB"),
        f if f >= 1e6 => (f / 1048576.0, "MB"),
        _ => (f / 1024.0, "KB"),
    };
    let s = if v >= 100.0 || u == "KB" { format!("{v:.0}") } else { format!("{v:.1}") };
    format!("{} {u}", if smooth_core::i18n::decimal_comma() { s.replace('.', ",") } else { s })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes_read_well() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1000), "1 KB");
        assert_eq!(bytes(1_572_864), "1.5 MB");
        assert_eq!(bytes(250 * 1024 * 1024), "250 MB");
    }
}
