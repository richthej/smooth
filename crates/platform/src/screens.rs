//! Moves windows from one screen to another, many at once.
use crate::util::{hwnd, monitors, text};
use crate::wins;
use smooth_core::screens::{carry, inside, share, unshare, Area, Mark, Shape};
use smooth_core::{rect, Rect};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub id: isize,
    /// What the monitor calls itself, if it says so.
    pub name: String,
    pub mark: Mark,
    pub place: Rect,
    /// Without the bar.
    pub work: Rect,
    pub scale: f32,
    pub primary: bool,
}
impl Screen {
    fn area(&self) -> Area {
        Area { work: self.work, scale: self.scale }
    }
}
fn from(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
fn to(r: Rect) -> RECT {
    RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 }
}
/// What Windows calls the monitor on that output; it stays the same while the cable does.
fn monitor_id(output: &str) -> String {
    let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    // 1: the address of the device instead of its place in the registry.
    if unsafe { EnumDisplayDevicesW(&HSTRING::from(output), 0, &mut d, 1) }.as_bool() {
        text(&d.DeviceID)
    } else {
        String::new()
    }
}
/// The names monitors give themselves, by output.
fn names() -> Vec<(String, String)> {
    let (mut n, mut k) = (0, 0);
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut k) != ERROR_SUCCESS {
            return vec![];
        }
        let (mut paths, mut modes) = (vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); k as usize]);
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut n, paths.as_mut_ptr(), &mut k, modes.as_mut_ptr(), None) != ERROR_SUCCESS {
            return vec![];
        }
        let one = |p: &DISPLAYCONFIG_PATH_INFO| {
            let mut from = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            from.header =
                DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size: size_of_val(&from) as u32, adapterId: p.sourceInfo.adapterId, id: p.sourceInfo.id };
            let mut to = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            to.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size: size_of_val(&to) as u32, adapterId: p.targetInfo.adapterId, id: p.targetInfo.id };
            (DisplayConfigGetDeviceInfo(&mut from.header) == 0 && DisplayConfigGetDeviceInfo(&mut to.header) == 0)
                .then(|| (text(&from.viewGdiDeviceName), text(&to.monitorFriendlyDeviceName).trim().to_string()))
        };
        paths.iter().take(n as usize).filter_map(one).collect()
    }
}
/// The main one first.
pub fn screens() -> Vec<Screen> {
    let names = names();
    let one = |m: crate::util::Monitor| {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe { GetMonitorInfoW(HMONITOR(m.id as _), &mut i) }.as_bool().then(|| Screen {
            id: m.id,
            name: names.iter().find(|n| n.0 == m.name).map(|n| n.1.clone()).unwrap_or_default(),
            mark: Mark { id: monitor_id(&m.name), place: [m.x, m.y, m.w, m.h] },
            place: from(i.rcMonitor),
            work: from(i.rcWork),
            scale: m.scale,
            primary: m.primary,
        })
    };
    monitors().into_iter().filter_map(one).collect()
}

/// A window and its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub win: isize,
    pub screen: isize,
    /// With the invisible edges that are there to be grabbed. Of one that is minimised or maximised, where it goes afterwards.
    pub frame: Rect,
    /// Those edges: left, top, right, bottom.
    pub edges: [f32; 4],
    pub shape: Shape,
    pub minimized: bool,
    pub stretch: bool,
    /// It was behind this one, which fills the screen and stayed when the others were moved.
    pub under: Option<isize>,
}
impl Seen {
    /// What can be seen of it on that screen.
    pub fn visible(&self, on: &Screen) -> Rect {
        match self.shape {
            Shape::Full => on.place,
            Shape::Maximized => on.work,
            Shape::Normal => self.body(),
        }
    }
    fn body(&self) -> Rect {
        let [l, t, r, b] = self.edges;
        rect(self.frame.x + l, self.frame.y + t, self.frame.w - l - r, self.frame.h - t - b)
    }
    /// Its share of the screen, to be kept.
    pub fn part(&self, on: &Screen) -> [f32; 4] {
        share(self.body(), on.work)
    }
    /// Whether it is still where it was left.
    fn stayed(&self, now: &Seen) -> bool {
        let d = [self.frame.x - now.frame.x, self.frame.y - now.frame.y, self.frame.w - now.frame.w, self.frame.h - now.frame.h];
        (self.win, self.screen, self.shape, self.minimized) == (now.win, now.screen, now.shape, now.minimized) && d.iter().all(|d| d.abs() <= 3.0)
    }
    /// The same share of another screen.
    fn over(&self, a: &Screen, b: &Screen) -> Goal {
        if self.shape == Shape::Full {
            return Goal { win: self.win, frame: b.place, body: None, work: b.place, shape: self.shape, minimized: self.minimized, stretch: true, inner: false, under: None };
        }
        self.goal(carry(self.body(), a.area(), b.area(), self.stretch), b.scale / a.scale, b)
    }
    /// `r`: what is going to be seen of it.
    fn goal(&self, r: Rect, k: f32, on: &Screen) -> Goal {
        let [l, t, right, b] = self.edges.map(|e| (e * k).round());
        let frame = rect(r.x - l, r.y - t, r.w + l + right, r.h + t + b);
        Goal { win: self.win, frame, body: Some(r), work: on.work, shape: self.shape, minimized: self.minimized, stretch: self.stretch, inner: false, under: None }
    }
}
/// Where a window has to go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub win: isize,
    frame: Rect,
    /// What is to be seen of it, when that is known better than the frame around it.
    body: Option<Rect>,
    work: Rect,
    shape: Shape,
    minimized: bool,
    /// One of a fixed size is only moved. It knows best how large it is on a screen with another scale.
    stretch: bool,
    /// It belongs to another window, and stays in front of that by itself.
    inner: bool,
    /// Goes right behind that one, if it is still there. All others come to the front.
    under: Option<isize>,
}

/// The restored place of a window counts from the corner of the part of the screen that windows use.
fn offset(m: HMONITOR) -> (i32, i32) {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    match unsafe { GetMonitorInfoW(m, &mut i) }.as_bool() {
        true => (i.rcWork.left - i.rcMonitor.left, i.rcWork.top - i.rcMonitor.top),
        false => (0, 0),
    }
}
pub fn see(h: isize) -> Option<Seen> {
    unsafe {
        let w = hwnd(h);
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        GetWindowPlacement(w, &mut p).ok()?;
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(m, &mut i).as_bool().then_some(())?;
        let (minimized, zoomed) = (IsIconic(w).as_bool(), IsZoomed(w).as_bool());
        let maximized = zoomed || minimized && p.flags.contains(WPF_RESTORETOMAXIMIZED);
        let stretch = GetWindowLongW(w, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
        let mut out = Seen { win: h, screen: m.0 as isize, frame: Rect::default(), edges: [0.0; 4], shape: if maximized { Shape::Maximized } else { Shape::Normal }, minimized, stretch, under: None };
        if minimized || maximized {
            let (x, y) = offset(m);
            out.frame = from(p.rcNormalPosition).offset(x as f32, y as f32);
            return (out.frame.w > 0.0).then_some(out);
        }
        let mut r = RECT::default();
        GetWindowRect(w, &mut r).ok()?;
        out.frame = from(r);
        if r == i.rcMonitor {
            out.shape = Shape::Full;
            return Some(out);
        }
        let mut q = RECT::default();
        if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_ok() {
            // Not more than edges can be: some report a place of their own.
            out.edges = [q.left - r.left, q.top - r.top, r.right - q.right, r.bottom - q.bottom].map(|e| e.clamp(0, 24) as f32);
        }
        (out.frame.w > 0.0).then_some(out)
    }
}
/// The windows that belong to that one and are open: questions, tools, a search.
fn inner(h: isize) -> Vec<Seen> {
    wins::all().into_iter().filter(|w| *w != h && unsafe { IsWindowVisible(hwnd(*w)) }.as_bool() && wins::root_owner(*w) == h && !wins::hidden(*w)).filter_map(see).collect()
}

/// What came of it.
#[derive(Clone, Debug, Default)]
pub struct Moved {
    /// Each window before and after. Whoever swaps back wants the first of the two, not something close to it.
    pub trail: Vec<(Seen, Seen)>,
    /// Windows does not allow it for programs that run as administrator.
    pub refused: Vec<isize>,
}
impl Moved {
    /// The first of them that is in front of `h` now, if that one fills its screen and stayed there.
    pub fn over(&self, h: isize) -> Option<isize> {
        let s = see(h).filter(|s| s.shape == Shape::Full && !s.minimized && !self.trail.iter().any(|t| t.0.win == h))?;
        let all = wins::all();
        let place = |w: isize| all.iter().position(|x| *x == w);
        self.trail.iter().map(|t| t.1).find(|t| t.screen == s.screen && !t.minimized && place(t.win) < place(h)).map(|t| t.win)
    }
}
/// What is on `a` goes to `b`, and the other way round. `wins`: front to back.
pub fn swap(a: &Screen, b: &Screen, wins: &[isize], trail: &[(Seen, Seen)]) -> Moved {
    send(&wins.iter().filter_map(|w| see(*w)).filter_map(|s| [(a, b), (b, a)].into_iter().find(|p| p.0.id == s.screen).map(|p| (s, p.0, p.1))).collect::<Vec<_>>(), trail)
}
/// Each window from a screen to another one, front to back.
pub fn send(list: &[(Seen, &Screen, &Screen)], trail: &[(Seen, Seen)]) -> Moved {
    let mut goals = vec![];
    for (s, a, b) in list {
        // On its way back it gets exactly the place it had.
        let was = trail.iter().find(|t| t.0.screen == b.id && t.1.stayed(s)).map(|t| t.0);
        if s.shape != Shape::Full && !s.minimized {
            goals.extend(inner(s.win).into_iter().filter(|i| i.screen == a.id && !i.minimized).map(|mut i| {
                i.stretch = false;
                Goal { inner: true, ..i.over(a, b) }
            }));
        }
        goals.push(match was {
            Some(w) => Goal { win: s.win, frame: w.frame, body: None, work: b.work, shape: w.shape, minimized: s.minimized, stretch: s.stretch, inner: false, under: w.under },
            None => s.over(a, b),
        });
    }
    arrange(&goals)
}
/// Move windows, and remember where they were. Those given first end up in front.
pub fn arrange(goals: &[Goal]) -> Moved {
    let mut before: Vec<Seen> = goals.iter().filter(|g| !g.inner).filter_map(|g| see(g.win)).collect();
    note_under(&mut before);
    let refused = put(goals);
    let trail = before.into_iter().filter(|s| !refused.contains(&s.win)).filter_map(|s| Some((s, see(s.win)?))).collect();
    Moved { trail, refused }
}
/// Undo that, for those nobody has moved since.
pub fn back(trail: &[(Seen, Seen)], screens: &[Screen]) -> Moved {
    let one = |(was, left): &(Seen, Seen)| {
        let on = screens.iter().find(|s| s.id == was.screen)?;
        see(was.win).filter(|now| left.stayed(now))?;
        let work = if was.shape == Shape::Full { on.place } else { on.work };
        Some(Goal { win: was.win, frame: was.frame, body: None, work, shape: was.shape, minimized: was.minimized, stretch: was.stretch, inner: false, under: was.under })
    };
    arrange(&trail.iter().filter_map(one).collect::<Vec<_>>())
}
/// A window goes to that share of a screen.
pub fn at(win: isize, part: [f32; 4], shape: Shape, minimized: bool, screens: &[Screen], to: &Screen) -> Option<Goal> {
    let mut s = see(win)?;
    let k = to.scale / screens.iter().find(|x| x.id == s.screen).map_or(to.scale, |x| x.scale);
    (s.shape, s.minimized) = (shape, minimized);
    if shape == Shape::Full {
        return Some(Goal { win, frame: to.place, body: None, work: to.place, shape, minimized, stretch: true, inner: false, under: None });
    }
    let r = unshare(part, to.work);
    // What cannot be stretched only moves.
    let r = if s.stretch { r } else { inside(rect(r.x, r.y, s.body().w * k, s.body().h * k), to.work) };
    Some(s.goal(r, k, to))
}

fn place(w: HWND, r: Rect, size: bool) -> Result<()> {
    let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | if size { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOSIZE };
    unsafe { SetWindowPos(w, None, r.x as i32, r.y as i32, r.w as i32, r.h as i32, how) }
}
/// Move them all, those given first in front. Takes half a second, so not for a thread with a window.
/// Gives back which ones Windows did not let go.
pub fn put(goals: &[Goal]) -> Vec<isize> {
    let mut refused = vec![];
    unsafe {
        // From the back, since maximising one brings it to the front.
        for g in goals.iter().rev() {
            let w = hwnd(g.win);
            let (iconic, zoomed) = (IsIconic(w).as_bool(), IsZoomed(w).as_bool());
            let (x, y) = offset(MonitorFromRect(&to(g.frame), MONITOR_DEFAULTTONEAREST));
            let mut p =
                WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, flags: WPF_ASYNCWINDOWPLACEMENT, rcNormalPosition: to(g.frame.offset(-x as f32, -y as f32)), ..Default::default() };
            if iconic && g.minimized {
                if g.shape == Shape::Maximized {
                    p.flags |= WPF_RESTORETOMAXIMIZED;
                }
                p.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
                if SetWindowPlacement(w, &p).is_err() {
                    refused.push(g.win);
                }
                continue;
            }
            p.showCmd = SW_SHOWNOACTIVATE.0 as u32;
            if (iconic || zoomed) && SetWindowPlacement(w, &p).is_err() || place(w, g.frame, g.stretch).is_err() {
                refused.push(g.win);
            }
        }
        std::thread::sleep(Duration::from_millis(120));
        // On a screen with another scale a window changes its size by itself, so those are told twice.
        let left: Vec<&Goal> = goals.iter().rev().filter(|g| !refused.contains(&g.win) && !(g.minimized && IsIconic(hwnd(g.win)).as_bool())).collect();
        for g in &left {
            let _ = place(hwnd(g.win), g.frame, g.stretch);
        }
        std::thread::sleep(Duration::from_millis(150));
        let normal = |g: &Goal| see(g.win).filter(|s| g.shape == Shape::Normal && s.shape == Shape::Normal && !s.minimized);
        // Only there can be seen how wide the invisible edges are on that screen.
        let mut again = false;
        for g in &left {
            let Some((s, b)) = normal(g).zip(g.body) else { continue };
            let [l, t, r, d] = s.edges;
            let frame = rect(b.x - l, b.y - t, b.w + l + r, b.h + t + d);
            if to(frame) != to(s.frame) {
                again |= place(hwnd(g.win), frame, g.stretch).is_ok();
            }
        }
        if again {
            std::thread::sleep(Duration::from_millis(80));
        }
        for g in &left {
            let w = hwnd(g.win);
            // One that does not get as small as asked for may hang over onto the next screen.
            if let Some(s) = normal(g).filter(|s| s.frame.w > g.frame.w + 24.0 || s.frame.h > g.frame.h + 24.0) {
                let b = s.body();
                let r = inside(b, g.work);
                let _ = place(w, s.frame.offset(r.x - b.x, r.y - b.y), false);
            }
            match (g.shape, g.minimized) {
                (_, true) => drop(ShowWindowAsync(w, SW_SHOWMINNOACTIVE)),
                (Shape::Maximized, _) => drop(ShowWindowAsync(w, SW_MAXIMIZE)),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(120));
        // And in front of each other as before.
        let end = Instant::now() + Duration::from_millis(1500);
        let (behind, front): (Vec<&Goal>, Vec<&Goal>) = left.into_iter().filter(|g| !g.minimized && !g.inner).partition(|g| g.under.is_some_and(|u| fills(u, of(g.win))));
        for g in behind {
            stack(g.win, g.under, end);
        }
        for g in front {
            stack(g.win, None, end);
        }
    }
    refused
}

fn topmost(h: isize) -> bool {
    unsafe { GetWindowLongW(hwnd(h), GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}
/// Whether that window covers all of the screen, but not everything there is.
fn fills(h: isize, screen: isize) -> bool {
    wins::for_taskbar(hwnd(h)) && !wins::hidden(h) && !topmost(h) && see(h).is_some_and(|s| s.shape == Shape::Full && !s.minimized && s.screen == screen)
}
/// Note for each what it is behind of, if that is not going to be moved.
fn note_under(list: &mut [Seen]) {
    let all = wins::all();
    let moving: Vec<isize> = list.iter().map(|s| s.win).collect();
    let mut stays: Vec<(usize, isize, isize)> = vec![];
    for (n, h) in all.iter().enumerate().filter(|(_, h)| !moving.contains(h)) {
        let screen = of(*h);
        if fills(*h, screen) {
            stays.push((n, *h, screen));
        }
    }
    for s in list.iter_mut().filter(|s| !s.minimized) {
        let n = all.iter().position(|h| *h == s.win).unwrap_or(0);
        // The last one in front of it is the nearest.
        s.under = stays.iter().rev().find(|x| x.0 < n && x.2 == s.screen).map(|x| x.1);
    }
}
/// One of the windows that can be seen, as they are in front of each other.
#[derive(Clone, Copy)]
struct Layer {
    win: isize,
    /// The window it belongs to in the end, or itself.
    root: isize,
    topmost: bool,
}
/// Whether `h` comes right after `after`, or first of all. What is always in front does not count, nor what belongs to `h`.
fn follows(all: &[Layer], h: isize, after: Option<isize>) -> bool {
    let mut last = None;
    for l in all {
        if l.win == h {
            return !l.topmost && last == after;
        }
        if !l.topmost && l.root != h {
            last = Some(l.win);
        }
    }
    false
}
/// Put a window right behind another one, or in front of all, without giving it the keyboard.
///
/// Windows quietly ignores the plain way to the top while another program has the keyboard, and leaves the window behind that one.
/// By way of the windows that are always in front it works. The program the window belongs to does that when it gets to it,
/// and the next window has to wait, or the slower one of the two ends up in front.
pub fn stack(h: isize, after: Option<isize>, end: Instant) -> bool {
    let to = |w: isize, place: HWND| unsafe { SetWindowPos(hwnd(w), Some(place), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) }.is_ok();
    // One that is always in front stays that.
    if topmost(h) {
        return to(h, HWND_TOP);
    }
    let shown = || wins::all().into_iter().filter(|w| unsafe { IsWindowVisible(hwnd(*w)) }.as_bool());
    let asked = match after {
        Some(a) => to(h, hwnd(a)),
        None => {
            // Those that belong to it would no longer be always in front either.
            let kept: Vec<isize> = shown().filter(|w| topmost(*w) && wins::root_owner(*w) == h).collect();
            let asked = to(h, HWND_TOPMOST) && to(h, HWND_NOTOPMOST);
            for k in kept {
                to(k, HWND_TOPMOST);
            }
            asked
        }
    };
    if !asked {
        return false;
    }
    let end = end.min(Instant::now() + Duration::from_millis(300));
    loop {
        if follows(&shown().map(|w| Layer { win: w, root: wins::root_owner(w), topmost: topmost(w) }).collect::<Vec<_>>(), h, after) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}
/// The screen a window is on.
pub fn of(h: isize) -> isize {
    unsafe { MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTONEAREST).0 as isize }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn layers(all: &[(isize, isize, bool)]) -> Vec<Layer> {
        all.iter().map(|l| Layer { win: l.0, root: l.1, topmost: l.2 }).collect()
    }
    #[test]
    fn a_window_is_in_front_only_when_nothing_else_is() {
        // The bar, a game, a browser with its search in front of it, a chat.
        let all = layers(&[(1, 1, true), (2, 2, false), (31, 3, false), (3, 3, false), (4, 4, false)]);
        assert!(follows(&all, 2, None) && !follows(&all, 3, None));
        assert!(follows(&all, 3, Some(2)), "its own search does not count");
        assert!(!follows(&all, 4, Some(2)) && follows(&all, 4, Some(3)));
        assert!(!follows(&all, 5, None), "one that is gone");
    }
    #[test]
    fn a_window_on_its_way_past_those_always_in_front_is_not_there_yet() {
        assert!(!follows(&layers(&[(3, 3, true), (2, 2, false)]), 3, None));
        assert!(follows(&layers(&[(1, 1, true), (3, 3, false), (2, 2, false)]), 3, None));
    }
}
