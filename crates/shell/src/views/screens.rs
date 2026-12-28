//! The map of the screens with their windows, and the layouts.
use super::widgets::title;
use crate::arrange::MOST;
use crate::state::*;
use crate::ui::*;
use smooth_core::color::Color;
use smooth_core::config::Layouts;
use smooth_core::i18n::tr;
use smooth_core::screens::{map, seams, stacked};
use smooth_core::{rect, Rect};
use smooth_platform::screens::{Screen, Seen};
use std::rc::Rc;

const PAD: f32 = 18.0;
const W: f32 = 560.0;
const TITLE: f32 = 30.0;
/// Between two screens.
const GAP: f32 = 10.0;
const HINT: f32 = 34.0;
const HEAD: f32 = 44.0;
const ROW: f32 = 48.0;
const EMPTY: f32 = 48.0;
const SWAP: f32 = 28.0;

/// What a screen is called.
pub fn name(st: &State, s: &Screen) -> String {
    if s.primary {
        return tr("Main screen").into();
    }
    let n = st.desk.iter().position(|d| d.id == s.id).map_or(0, |n| n + 1);
    match s.name.as_str() {
        "" => format!("{} {n}", tr("Display")),
        // Two of the same kind.
        x if st.desk.iter().filter(|d| d.name == x && !d.primary).count() > 1 => format!("{x} ({n})"),
        x => x.into(),
    }
}
/// Two monitors, one before the other, in the middle of `a`. The icon font has only one, and that is the desktop.
pub fn monitors(ui: &Ui, a: Rect, w: f32, col: Color) {
    // Drawn on a field of 21 by 16.5, with lines as thick as those of the font.
    let k = w / 21.0;
    let (x, y) = (a.cx() - w / 2.0, a.cy() - 16.5 * k / 2.0);
    let at = |px: f32, py: f32| (x + px * k, y + py * k);
    let (p, line) = (&ui.p, 1.15 * k);
    let front = rect(x, y + 4.1 * k, 14.1 * k, 10.1 * k);
    p.stroke(front, 2.4 * k, line, col);
    p.line(at(7.05, 13.7), at(7.05, 15.9), line, col);
    p.line(at(4.4, 15.9), at(9.7, 15.9), line, col);
    // Of the one behind only what the other leaves free, as what is under the bar shows through.
    let (l, t, r, b, q) = (7.6, 0.6, 20.4, 9.8, 1.8);
    let round = |cx: f32, cy: f32, from: f32| {
        let c = at(cx, cy);
        p.arc(c.0, c.1, q * k, line, from, from + 0.25, col);
    };
    p.line(at(l, 2.5), at(l, t + q), line, col);
    round(l + q, t + q, 0.75);
    p.line(at(l + q, t), at(r - q, t), line, col);
    round(r - q, t + q, 0.0);
    p.line(at(r, t + q), at(r, b - q), line, col);
    round(r - q, b - q, 0.25);
    p.line(at(r - q, b), at(16.1, b), line, col);
}
/// Arrows that point the way the windows go, as an icon and in text.
pub fn arrows(st: &State, a: isize, b: isize) -> (char, char) {
    let place = |id: isize| st.desk.iter().find(|d| d.id == id).map(|d| d.place);
    match (place(a), place(b)) {
        (Some(a), Some(b)) if stacked(a, b) => (g::SWAP_UP, '⇅'),
        _ => (g::SWAP, '⇄'),
    }
}
fn places(st: &State) -> Vec<Rect> {
    st.desk.iter().map(|d| d.place).collect()
}
fn map_height(st: &State) -> f32 {
    let all = map(&places(st), rect(0.0, 0.0, W - PAD * 2.0, 230.0), 0.0);
    let (top, end) = all.iter().fold((f32::MAX, 0.0f32), |a, r| (a.0.min(r.y), a.1.max(r.bottom())));
    (end - top).clamp(110.0, 230.0)
}
fn drawn(st: &State) -> Vec<Rect> {
    map(&places(st), rect(PAD, PAD + TITLE, W - PAD * 2.0, map_height(st)), GAP)
}
/// The screen at a point of the panel.
pub fn over(st: &State, (x, y): (f32, f32)) -> Option<isize> {
    drawn(st).iter().zip(&st.desk).find(|(r, _)| r.contains(x, y)).map(|(_, d)| d.id)
}
pub fn size(st: &State) -> (f32, f32) {
    let list = match st.layouts.len() {
        0 => EMPTY,
        n => n as f32 * ROW + 8.0 + ROW,
    };
    (W, PAD * 2.0 + TITLE + map_height(st) + HINT + HEAD + list)
}

/// A window on the drawing of its screen.
fn mini(s: &Seen, on: &Screen, r: Rect) -> Rect {
    let k = r.w / on.place.w.max(1.0);
    let v = s.visible(on);
    let (x, y) = (r.x + (v.x - on.place.x) * k, r.y + (v.y - on.place.y) * k);
    // As much of it as is on the screen, and never too small to take hold of.
    let (l, t) = (x.clamp(r.x, r.right() - 22.0), y.clamp(r.y, r.bottom() - 18.0));
    rect(l, t, ((x + v.w * k).min(r.right()) - l).max(22.0), ((y + v.h * k).min(r.bottom()) - t).max(18.0)).inset(1.5, 1.5)
}
fn window(ui: &Ui, win: isize, r: Rect, held: bool) {
    let c = ui.c;
    ui.p.fill(r, 5.0, if held { c.raised } else { c.solid });
    ui.p.stroke(r, 5.0, 1.0, if held { c.accent } else { c.line });
    if let Some(id) = ui.st.owner.get(&win) {
        let s = (r.w.min(r.h) * 0.55).clamp(10.0, 24.0);
        ui.picture(&IconRef::App(id.clone()), r.center(s, s));
    }
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    if st.can_undo {
        let r = rect(a.right() - 32.0, a.y - 5.0, 32.0, 32.0);
        ui.icon_button(r, g::UNDO, tr("Put the windows back"), Act::PutBack).tip = Some(tr("Put the windows back").into());
    }
    title(ui, &mut a, tr("Screens"), "");

    let shown = drawn(st);
    for (d, r) in st.desk.iter().zip(&shown) {
        let (picked, over) = (st.picked == Some(d.id), st.mini.is_some_and(|m| m.over == Some(d.id)));
        ui.p.fill(*r, 9.0, if over { c.accent.alpha(0.35) } else { c.well });
        let label = name(st, d);
        let s = ui.spot(*r, &label, 9.0, Act::PickScreen(d.id));
        s.alt = Act::Open(What::Menu(Menu::Screen(d.id)));
        s.role = Role::Radio(picked);
        // The ones in front are drawn last, and are the ones that can be taken.
        for s in st.seen.iter().rev().filter(|s| s.screen == d.id && !s.minimized && st.mini.is_none_or(|m| m.win != s.win)) {
            let q = mini(s, d, *r);
            window(ui, s.win, q, false);
            let title = st.wins.iter().find(|w| w.hwnd == s.win).map_or(String::new(), |w| w.title.clone());
            let k = ui.spot(q, &title, 5.0, Act::PickScreen(d.id));
            (k.alt, k.drag, k.tip) = (Act::Open(What::Menu(Menu::Screen(d.id))), Some(s.win.to_string()), Some(title));
        }
        ui.p.stroke(*r, 9.0, if picked || over { 2.0 } else { 1.0 }, if picked || over { c.accent } else { c.line });
    }
    let all = places(st);
    for (i, j, at) in seams(&all) {
        // The same point of the edge on the drawing.
        let (s, r) = (all[i], shown[i].inset(-GAP / 2.0, -GAP / 2.0));
        let k = r.w / s.w.max(1.0);
        let b = rect(r.x + (at.0 - s.x) * k - SWAP / 2.0, r.y + (at.1 - s.y) * k - SWAP / 2.0, SWAP, SWAP);
        ui.p.circle(b.cx(), b.cy(), SWAP / 2.0 + 2.0, c.solid);
        ui.p.circle(b.cx(), b.cy(), SWAP / 2.0, c.accent);
        let (one, other) = (&st.desk[i], &st.desk[j]);
        let (icon, sign) = arrows(st, one.id, other.id);
        ui.p.icon(icon, b, 14.0, c.on_accent);
        let label = format!("{} {sign} {}", name(st, one), name(st, other));
        ui.spot(b, &label, SWAP / 2.0, Act::Swap(one.id, other.id)).tip = Some(label.clone());
    }
    if let Some(m) = st.mini {
        if let Some((s, (d, r))) = st.seen.iter().find(|s| s.win == m.win).and_then(|s| Some((s, st.desk.iter().zip(&shown).find(|d| d.0.id == s.screen)?))) {
            let q = mini(s, d, *r);
            window(ui, m.win, rect(m.at.0 - m.grip.0, m.at.1 - m.grip.1, q.w, q.h), true);
        }
    }
    a.cut_top(map_height(st));

    let hint = match (st.desk.len(), st.picked) {
        (..=1, _) => "",
        (_, Some(_)) => tr("Now click the screen to swap it with"),
        _ => tr("Drag a window to another screen, or click two screens to swap them"),
    };
    ui.center(hint, a.cut_top(HINT), 12.0, 400, c.dim);

    let mut h = a.cut_top(HEAD);
    ui.p.fill(rect(h.x, h.y, h.w, 1.0), 0.0, c.line);
    h.cut_top(8.0);
    if st.layouts.len() < MOST {
        let label = tr("Save this layout");
        let w = ui.p.measure(label, 13.0, 600) + 52.0;
        ui.button(h.cut_right(w).center(w, 30.0), Some(g::ADD), label, Kind::Normal, Act::SaveLayout);
    }
    ui.text(tr("Layouts"), h, 14.0, 600, c.text);
    if st.layouts.is_empty() {
        ui.para(tr("Save where your windows are, and one click brings them back there."), a.inset(0.0, 8.0), 12.5, c.dim);
        return;
    }
    for (i, l) in st.layouts.iter().enumerate() {
        let r = a.cut_top(ROW).inset(0.0, 2.0);
        if st.naming == Some(i) && st.field == Some(Field::Layout) {
            let mut q = r.inset(0.0, 3.0);
            ui.icon_button(q.cut_right(38.0).center(32.0, 32.0), g::CHECK, tr("Save"), Act::Submit(Field::Layout));
            q.cut_right(4.0);
            ui.field(q, Field::Layout, tr("Name"), None, 14.0);
            continue;
        }
        let s = ui.spot(r, &l.name, 12.0, Act::UseLayout(i));
        s.alt = Act::Open(What::Menu(Menu::Layout(i)));
        let mut q = r.inset(12.0, 0.0);
        let more = q.cut_right(32.0);
        q.cut_right(8.0);
        let apps = l.apps();
        for id in apps.iter().take(6).rev() {
            ui.picture(&IconRef::App(id.to_string()), q.cut_right(28.0).center(20.0, 20.0));
        }
        q.cut_right(10.0);
        if st.cfg.general.win_key {
            let key = format!("Win + Alt + {}", i + 1);
            let w = ui.p.measure(&key, 12.0, 400) + 14.0;
            ui.right(&key, q.cut_right(w), 12.0, 400, c.faint);
        }
        ui.text(&l.name, q, 13.5, 600, c.text);
        ui.icon_button(more.center(32.0, 32.0), g::MORE, &format!("{}: {}", l.name, tr("Menu")), Act::Open(What::Menu(Menu::Layout(i))));
    }
    a.cut_top(8.0);
    let r = a.cut_top(ROW).inset(0.0, 2.0);
    ui.text(tr("Also open its apps that are closed"), r.inset(12.0, 0.0), 13.0, 400, c.text);
    let open = st.cfg.layouts.open;
    ui.toggle(r, 12.0, 12.0, open, tr("Also open its apps that are closed"), Act::Set(Rc::new(move |c| c.layouts = Layouts { open: !open })));
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::screens::{Layout, Mark};

    pub fn desk(places: &[(f32, f32, f32, f32)]) -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let one = |(i, p): (usize, &(f32, f32, f32, f32))| {
            let r = rect(p.0, p.1, p.2, p.3);
            Screen { id: i as isize + 1, name: "Same".into(), mark: Mark::default(), place: r, work: r, scale: 1.0, primary: i == 0 }
        };
        st.desk = places.iter().enumerate().map(one).collect();
        st
    }
    #[test]
    fn the_map_fits_the_panel_and_finds_its_screens() {
        let four = [(0.0, 0.0, 3840.0, 2160.0), (974.0, -1080.0, 1920.0, 1080.0), (-3840.0, 0.0, 3840.0, 2160.0), (3840.0, 130.0, 1920.0, 1080.0)];
        for st in [desk(&four), desk(&four[..1]), desk(&[(0.0, 0.0, 1080.0, 1920.0), (0.0, 1920.0, 1080.0, 1920.0), (0.0, 3840.0, 1080.0, 1920.0)]), desk(&[])] {
            let (w, h) = size(&st);
            let all = drawn(&st);
            assert_eq!(all.len(), st.desk.len());
            for (r, d) in all.iter().zip(&st.desk) {
                assert!(r.x >= PAD && r.right() <= w - PAD && r.y >= PAD + TITLE && r.bottom() <= h - PAD - EMPTY - HEAD, "{r:?}");
                assert_eq!(over(&st, (r.cx(), r.cy())), Some(d.id));
            }
            assert_eq!(over(&st, (1.0, 1.0)), None);
        }
    }
    #[test]
    fn the_arrows_point_the_way_the_windows_go() {
        let st = desk(&[(0.0, 0.0, 3840.0, 2160.0), (974.0, -1080.0, 1920.0, 1080.0), (-3840.0, 0.0, 3840.0, 2160.0), (3840.0, 130.0, 1920.0, 1080.0)]);
        let to_main = |id| arrows(&st, id, st.main_screen()).0;
        assert_eq!([2, 3, 4].map(to_main), [g::SWAP_UP, g::SWAP, g::SWAP]);
        // One that has just been unplugged.
        assert_eq!(to_main(9), g::SWAP);
    }
    #[test]
    fn screens_have_names_of_their_own() {
        let mut st = desk(&[(0.0, 0.0, 9.0, 9.0), (9.0, 0.0, 9.0, 9.0), (18.0, 0.0, 9.0, 9.0), (27.0, 0.0, 9.0, 9.0)]);
        st.desk[3].name.clear();
        let all: Vec<_> = st.desk.iter().map(|d| name(&st, d)).collect();
        assert_eq!(all, ["Main screen", "Same (2)", "Same (3)", "Display 4"]);
        assert_eq!(st.main_screen(), 1);
    }
    #[test]
    fn nine_layouts_fit_on_a_small_screen() {
        let mut st = desk(&[(0.0, 0.0, 1920.0, 1080.0), (0.0, 1080.0, 1920.0, 1080.0)]);
        st.layouts = vec![Layout::default(); MOST];
        assert!(size(&st).1 < 1080.0 - 90.0, "{:?}", size(&st));
    }
}
