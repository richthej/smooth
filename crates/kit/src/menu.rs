//! A menu. It runs until something is chosen or the user turns to something else.
use crate::ui::Ui;
use crate::win::{self, App, Cx, Kind, Mouse, MouseKind, Spec};
use smooth_core::rect;
use smooth_platform::util::{self, hwnd};
use std::cell::Cell;
use std::rc::Rc;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone)]
pub struct Item<A> {
    pub glyph: Option<char>,
    pub label: String,
    /// The keys that do the same.
    pub keys: &'static str,
    pub on: bool,
    pub bad: bool,
    /// `None`: a heading, or a line if there is no label either.
    pub act: Option<A>,
}
impl<A> Item<A> {
    pub fn new(glyph: char, label: impl Into<String>, act: A) -> Item<A> {
        Item { glyph: Some(glyph), label: label.into(), keys: "", on: false, bad: false, act: Some(act) }
    }
    pub fn plain(label: impl Into<String>, act: A) -> Item<A> {
        Item { glyph: None, label: label.into(), keys: "", on: false, bad: false, act: Some(act) }
    }
    /// One of several choices.
    pub fn choice(label: impl Into<String>, on: bool, act: A) -> Item<A> {
        Item { on, ..Item::plain(label, act) }
    }
    pub fn line() -> Item<A> {
        Item { glyph: None, label: String::new(), keys: "", on: false, bad: false, act: None }
    }
    pub fn heading(label: impl Into<String>) -> Item<A> {
        Item { label: label.into(), ..Item::line() }
    }
    pub fn keys(mut self, k: &'static str) -> Self {
        self.keys = k;
        self
    }
    /// Something that takes things away.
    pub fn bad(mut self) -> Self {
        self.bad = true;
        self
    }
    fn height(&self) -> f32 {
        match (&self.act, self.label.is_empty()) {
            (Some(_), _) => 32.0,
            (None, true) => 9.0,
            (None, false) => 26.0,
        }
    }
}

struct Menu<A> {
    items: Vec<Item<A>>,
    /// Chosen with the arrow keys.
    at: Option<usize>,
    done: Rc<Cell<Option<Option<usize>>>>,
}
const PAD: f32 = 5.0;

impl<A: Clone + PartialEq + 'static> App for Menu<A> {
    type A = usize;
    fn draw(&self, ui: &mut Ui<usize>) {
        let mut y = PAD;
        for (i, it) in self.items.iter().enumerate() {
            let h = it.height();
            let r = rect(PAD, y, ui.w - PAD * 2.0, h);
            y += h;
            if it.act.is_none() {
                if it.label.is_empty() {
                    ui.line(r.x + 8.0, r.cy().floor(), r.w - 16.0);
                } else {
                    ui.text(&it.label, rect(r.x + 11.0, r.y + 3.0, r.w - 22.0, r.h - 3.0), 11.5, 600, ui.c.faint);
                }
                continue;
            }
            if self.at == Some(i) {
                ui.p.fill(r, 7.0, ui.c.glow);
            }
            let col = if it.bad { ui.c.bad } else { ui.c.text };
            if let Some(g) = if it.on { Some(crate::ui::g::CHECK) } else { it.glyph } {
                ui.p.icon(
                    g,
                    rect(r.x + 9.0, r.y, 18.0, r.h),
                    14.0,
                    if it.on {
                        ui.c.accent
                    } else if it.bad {
                        col
                    } else {
                        ui.c.dim
                    },
                );
            }
            ui.text(&it.label, rect(r.x + 36.0, r.y, r.w - 46.0, r.h), 13.0, 400, col);
            if !it.keys.is_empty() {
                ui.right(it.keys, rect(r.x, r.y, r.w - 11.0, r.h), 11.5, 400, ui.c.faint);
            }
            ui.spot(r, &it.label, 7.0, i);
        }
    }
    fn act(&mut self, _: &mut Cx<usize>, i: usize) {
        self.done.set(Some(Some(i)));
    }
    fn steered(&mut self, cx: &mut Cx<usize>, at: Option<usize>) {
        self.at = at;
        cx.draw();
    }
    fn mouse(&mut self, cx: &mut Cx<usize>, m: &Mouse<usize>) -> bool {
        let (w, h) = cx.io.size;
        let outside = m.x < 0.0 || m.y < 0.0 || m.x >= w || m.y >= h;
        if outside && m.kind != MouseKind::Up {
            self.done.set(Some(None));
            return true;
        }
        if m.kind == MouseKind::Right {
            if let Some(i) = m.at {
                self.done.set(Some(Some(i)));
            }
        }
        false
    }
}

/// How large a menu with these items is.
fn size<A>(items: &[Item<A>]) -> (f32, f32) {
    let kit = win::kit();
    let w =
        items.iter().map(|i| kit.gfx.shared.measure(&i.label, 13.0, 400, None).0 + if i.keys.is_empty() { 0.0 } else { kit.gfx.shared.measure(i.keys, 11.5, 400, None).0 + 26.0 }).fold(0.0, f32::max);
    ((w + 66.0).clamp(170.0, 420.0).ceil(), items.iter().map(Item::height).sum::<f32>() + PAD * 2.0)
}

/// Show a menu at the pointer or at a place on the screen. Returns what was chosen.
pub fn run<A: Clone + PartialEq + 'static>(owner: isize, items: Vec<Item<A>>, at: Option<(i32, i32)>) -> Option<A> {
    if items.is_empty() {
        return None;
    }
    let (x, y) = at.unwrap_or_else(util::cursor);
    let m = util::monitors().into_iter().find(|m| m.id == util::monitor_at(x, y))?;
    let (w, h) = size(&items);
    let (pw, ph) = ((w * m.scale).round() as i32, (h * m.scale).round() as i32);
    let mut area = RECT { left: m.x, top: m.y, right: m.x + m.w, bottom: m.y + m.h };
    unsafe {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(HMONITOR(m.id as _), &mut i).as_bool() {
            area = i.rcWork;
        }
    }
    let px = x.min(area.right - pw - 6).max(area.left + 6);
    // Upwards when there is no room below.
    let py = if y + ph + 6 > area.bottom { (y - ph).max(area.top + 6) } else { y };
    let done = Rc::new(Cell::new(None));
    let spec = Spec { kind: Kind::Popup, size: (w, h), at: Some((px, py)), hidden: true, ..Default::default() };
    let menu = win::open(Menu { items: items.clone(), at: None, done: done.clone() }, spec).ok()?;
    let mut keys = None;
    unsafe {
        // Without the keyboard there would be no telling when the user has gone somewhere else.
        win::take_keys(owner);
        let front = GetForegroundWindow();
        let _ = ShowWindow(hwnd(menu), SW_SHOWNOACTIVATE);
        SetCapture(hwnd(menu));
        let watch = SetTimer(None, 0, 120, None);
        let mut msg = MSG::default();
        while done.get().is_none() {
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                PostQuitMessage(msg.wParam.0 as i32);
                break;
            }
            match msg.message {
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    keys = steer(&items, keys, VIRTUAL_KEY(msg.wParam.0 as u16), &done);
                    // The menu draws the light for the arrow keys itself.
                    win::send_key(menu, keys);
                    continue;
                }
                WM_CHAR | WM_KEYUP | WM_SYSKEYUP | WM_SYSCHAR => continue,
                WM_TIMER if msg.wParam.0 == watch && msg.hwnd.is_invalid() => {
                    if GetForegroundWindow() != front || GetCapture() != hwnd(menu) {
                        done.set(Some(None));
                    }
                    continue;
                }
                _ => {}
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = KillTimer(None, watch);
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd(menu));
    }
    items.into_iter().nth(done.get().flatten()?)?.act
}
/// Up, down, Enter and Esc.
fn steer<A>(items: &[Item<A>], at: Option<usize>, k: VIRTUAL_KEY, done: &Cell<Option<Option<usize>>>) -> Option<usize> {
    let live: Vec<usize> = (0..items.len()).filter(|i| items[*i].act.is_some()).collect();
    let pos = at.and_then(|a| live.iter().position(|i| *i == a));
    match k {
        VK_DOWN => live.get(pos.map_or(0, |p| (p + 1) % live.len().max(1))).copied(),
        VK_UP => live.get(pos.map_or(live.len().saturating_sub(1), |p| (p + live.len() - 1) % live.len().max(1))).copied(),
        VK_RETURN | VK_SPACE => {
            if at.is_some() {
                done.set(Some(at));
            }
            at
        }
        VK_ESCAPE | VK_MENU => {
            done.set(Some(None));
            at
        }
        _ => at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arrows_skip_lines_and_go_round() {
        let items = [Item::heading("Sort"), Item::plain("Name", 1), Item::line(), Item::plain("Size", 2)];
        let done = Cell::new(None);
        let a = steer(&items, None, VK_DOWN, &done);
        assert_eq!(a, Some(1));
        let b = steer(&items, a, VK_DOWN, &done);
        assert_eq!(b, Some(3));
        assert_eq!(steer(&items, b, VK_DOWN, &done), Some(1));
        assert_eq!(steer(&items, None, VK_UP, &done), Some(3));
        assert_eq!(done.get(), None);
        steer(&items, b, VK_RETURN, &done);
        assert_eq!(done.get(), Some(Some(3)));
        steer(&items, b, VK_ESCAPE, &done);
        assert_eq!(done.get(), Some(None));
    }
}
