//! Windows on several screens: where one goes on another screen, and arrangements to come back to.
use crate::{rect, Rect};
use serde::{Deserialize, Serialize};

/// The part of a screen that windows use, and how large things are drawn there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub work: Rect,
    pub scale: f32,
}

/// The place on another screen that matches this one. What can be stretched takes the same share of it;
/// the rest keeps its size, as large as things are there. Nothing hangs over an edge.
pub fn carry(r: Rect, from: Area, to: Area, stretch: bool) -> Rect {
    let part = share(r, from.work);
    if stretch {
        return unshare(part, to.work);
    }
    let k = to.scale / from.scale;
    let (w, h) = ((r.w * k).min(to.work.w), (r.h * k).min(to.work.h));
    // In the middle it stays in the middle, and at an edge it stays at that edge.
    let slide = |at: f32, size: f32| if size < 0.999 { at / (1.0 - size) } else { 0.5 };
    rect((to.work.x + (to.work.w - w) * slide(part[0], part[2])).round(), (to.work.y + (to.work.h - h) * slide(part[1], part[3])).round(), w.round(), h.round())
}
/// Left, top, width and height as shares of `work`.
pub fn share(r: Rect, work: Rect) -> [f32; 4] {
    let (w, h) = ((r.w / work.w.max(1.0)).clamp(0.0, 1.0), (r.h / work.h.max(1.0)).clamp(0.0, 1.0));
    [((r.x - work.x) / work.w.max(1.0)).clamp(0.0, 1.0 - w), ((r.y - work.y) / work.h.max(1.0)).clamp(0.0, 1.0 - h), w, h]
}
pub fn unshare([x, y, w, h]: [f32; 4], work: Rect) -> Rect {
    // The edges are rounded, not the sizes, so windows next to each other still touch.
    let (l, t) = ((work.x + x * work.w).round(), (work.y + y * work.h).round());
    rect(l, t, (work.x + (x + w) * work.w).round() - l, (work.y + (y + h) * work.h).round() - t)
}
/// Bring a window that turned out larger than asked for back onto its screen.
pub fn inside(r: Rect, work: Rect) -> Rect {
    let to = |at: f32, size: f32, from: f32, room: f32| at.min(from + room - size).max(from);
    rect(to(r.x, r.w, work.x, work.w), to(r.y, r.h, work.y, work.h), r.w, r.h)
}

/// The screens as small pictures in `into`, the way they stand on the desk.
pub fn map(screens: &[Rect], into: Rect, gap: f32) -> Vec<Rect> {
    let Some(all) = screens.iter().copied().reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        rect(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
    }) else {
        return vec![];
    };
    let k = (into.w / all.w.max(1.0)).min(into.h / all.h.max(1.0));
    let (x, y) = (into.cx() - all.w * k / 2.0, into.cy() - all.h * k / 2.0);
    screens.iter().map(|s| rect(x + (s.x - all.x) * k, y + (s.y - all.y) * k, s.w * k, s.h * k).inset(gap / 2.0, gap / 2.0)).collect()
}
/// Which screens stand side by side, and the middle of the edge they share.
pub fn seams(screens: &[Rect]) -> Vec<(usize, usize, (f32, f32))> {
    const NEAR: f32 = 4.0;
    let mut v = vec![];
    for (i, a) in screens.iter().enumerate() {
        for (j, b) in screens.iter().enumerate().skip(i + 1) {
            let (l, r) = (a.x.max(b.x), a.right().min(b.right()));
            let (t, d) = (a.y.max(b.y), a.bottom().min(b.bottom()));
            // They touch along one direction and share a stretch of the other.
            if ((r - l).abs() <= NEAR && d - t > NEAR) || ((d - t).abs() <= NEAR && r - l > NEAR) {
                v.push((i, j, ((l + r) / 2.0, (t + d) / 2.0)));
            }
        }
    }
    v
}
/// Whether one of the two stands above the other, and not beside it. At a slant, the longer way counts.
pub fn stacked(a: Rect, b: Rect) -> bool {
    // How far they are apart, or below zero how much they share.
    let across = a.x.max(b.x) - a.right().min(b.right());
    let down = a.y.max(b.y) - a.bottom().min(b.bottom());
    down > across
}

/// A window that filled its screen when it was moved to another one. A browser with a video in it remembers by itself where it was before,
/// and goes there once the video is over: to the screen it came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guest {
    pub win: isize,
    pub from: isize,
    pub on: isize,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    Stays,
    /// It went back to where it came from, and has to be sent after what it showed.
    Follows,
    /// There is nothing left to look after.
    Leaves,
}
impl Guest {
    /// `full`: it still fills the screen it is on.
    pub fn turn(&mut self, screen: isize, full: bool) -> Turn {
        match (screen == self.from, full) {
            (true, false) => Turn::Follows,
            (false, true) => {
                self.on = screen;
                Turn::Stays
            }
            _ => Turn::Leaves,
        }
    }
}

/// How to know a screen again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    /// What Windows calls the monitor at that plug.
    pub id: String,
    pub place: [i32; 4],
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Normal,
    Maximized,
    /// All of the screen, without a frame.
    Full,
}
/// Where a window was.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spot {
    pub app: String,
    pub title: String,
    /// Which of the screens of the layout.
    pub screen: usize,
    /// Its share of that screen, see `share`; of a maximised one, where it goes when it is no longer.
    pub part: [f32; 4],
    pub shape: Shape,
    pub minimized: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub name: String,
    pub screens: Vec<Mark>,
    /// Front to back.
    pub windows: Vec<Spot>,
}
impl Layout {
    /// Its apps, each once.
    pub fn apps(&self) -> Vec<&str> {
        let mut v: Vec<&str> = vec![];
        for w in &self.windows {
            if !v.contains(&w.app.as_str()) {
                v.push(&w.app);
            }
        }
        v
    }
}
/// Which of the screens there are now each of those was, if it is still there.
pub fn again(were: &[Mark], now: &[Mark]) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = were.iter().map(|m| now.iter().position(|n| !m.id.is_empty() && n.id == m.id)).collect();
    // Another plug gives a monitor another name. The one that stands in its place now is the best guess.
    for i in 0..out.len() {
        if out[i].is_none() {
            out[i] = now.iter().enumerate().position(|(k, n)| n.place == were[i].place && !out.contains(&Some(k)));
        }
    }
    out
}
/// Which open window (its app and title) goes to which of the places. Several windows of an app are told apart by
/// their titles, as well as that goes: a browser may show another page by now.
pub fn pair(places: &[Spot], open: &[(&str, &str)]) -> Vec<(usize, usize)> {
    let mut all = vec![];
    for (i, p) in places.iter().enumerate() {
        for (k, (_, title)) in open.iter().enumerate().filter(|o| o.1 .0 == p.app) {
            all.push((alike(&p.title, title), i, k));
        }
    }
    all.sort_by(|a, b| b.0.cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut v: Vec<(usize, usize)> = vec![];
    for (_, i, k) in all {
        if !v.iter().any(|x| x.0 == i || x.1 == k) {
            v.push((i, k));
        }
    }
    v.sort();
    v
}
/// How much two titles have in common at both ends.
fn alike(a: &str, b: &str) -> usize {
    if a == b {
        return usize::MAX;
    }
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| a.zip(b).take_while(|(a, b)| a == b).count();
    same(&mut a.chars(), &mut b.chars()) + same(&mut a.chars().rev(), &mut b.chars().rev())
}
/// The first of `Layout 1`, `Layout 2`… that is not taken. `pattern` has a `{}` for the number.
pub fn unused(pattern: &str, taken: &[Layout]) -> String {
    (1..).map(|n| pattern.replace("{}", &n.to_string())).find(|n| !taken.iter().any(|l| l.name == *n)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn above_is_not_beside() {
        let main = rect(0.0, 0.0, 3840.0, 2160.0);
        let [top, left, right] = [rect(974.0, -1080.0, 1920.0, 1080.0), rect(-3840.0, 0.0, 3840.0, 2160.0), rect(3840.0, 130.0, 1920.0, 1080.0)];
        let both = |a, b| (stacked(a, b), stacked(b, a));
        assert_eq!(both(main, top), (true, true));
        assert_eq!(both(main, rect(0.0, 2160.0, 1920.0, 1080.0)), (true, true));
        assert_eq!([both(main, left), both(main, right), both(left, right), both(left, top)], [(false, false); 4]);
        // Not quite in line, and with some space between them.
        assert!(stacked(main, rect(3700.0, 2300.0, 1920.0, 1080.0)) && !stacked(main, rect(4000.0, 2100.0, 1920.0, 1080.0)));
    }
    #[test]
    fn a_window_follows_the_video_it_showed() {
        let guest = Guest { win: 1, from: 10, on: 20 };
        let mut g = guest;
        assert_eq!((g.turn(20, true), g.turn(10, false), g.on), (Turn::Stays, Turn::Follows, 20));
        // Somebody took it along to a third screen in the meantime.
        assert_eq!((g.turn(30, true), g.turn(10, false), g.on), (Turn::Stays, Turn::Follows, 30));
        // It was brought back, or does not remember where it was.
        assert_eq!([guest.clone().turn(10, true), guest.clone().turn(20, false)], [Turn::Leaves; 2]);
    }
    const BIG: Area = Area { work: Rect { x: 0.0, y: 0.0, w: 3840.0, h: 2100.0 }, scale: 1.5 };
    const SMALL: Area = Area { work: Rect { x: 3840.0, y: 130.0, w: 1920.0, h: 1040.0 }, scale: 1.0 };

    #[test]
    fn halves_stay_halves() {
        let left = carry(rect(0.0, 0.0, 1920.0, 2100.0), BIG, SMALL, true);
        let right = carry(rect(1920.0, 0.0, 1920.0, 2100.0), BIG, SMALL, true);
        assert_eq!(left, rect(3840.0, 130.0, 960.0, 1040.0));
        assert_eq!((right.x, right.right()), (left.right(), SMALL.work.right()));
        // Thirds of an odd number touch each other too.
        let odd = Area { work: rect(0.0, 0.0, 1001.0, 700.0), scale: 1.0 };
        let thirds = [0.0, 1280.0, 2560.0].map(|x| carry(rect(x, 0.0, 1280.0, 2100.0), BIG, odd, true));
        assert!(thirds[0].right() == thirds[1].x && thirds[1].right() == thirds[2].x && thirds[2].right() == 1001.0);
    }
    #[test]
    fn there_and_back_again() {
        let r = rect(400.0, 300.0, 1600.0, 1200.0);
        let b = carry(carry(r, BIG, SMALL, true), SMALL, BIG, true);
        assert!([b.x - r.x, b.y - r.y, b.w - r.w, b.h - r.h].iter().all(|d| d.abs() <= 3.0), "{b:?}");
    }
    #[test]
    fn what_cannot_be_stretched_keeps_its_size() {
        // In the middle, at the right edge, and larger than the other screen.
        let c = carry(rect(1620.0, 900.0, 600.0, 300.0), BIG, SMALL, false);
        assert_eq!((c.w, c.h, c.cx(), c.cy()), (400.0, 200.0, SMALL.work.cx(), SMALL.work.cy()));
        assert_eq!(carry(rect(3240.0, 0.0, 600.0, 300.0), BIG, SMALL, false).right(), SMALL.work.right());
        let all = carry(rect(0.0, 0.0, 3840.0, 2100.0), BIG, SMALL, false);
        assert!(all.w <= SMALL.work.w && all.h <= SMALL.work.h);
    }
    #[test]
    fn nothing_hangs_over_an_edge() {
        for stretch in [true, false] {
            for r in [rect(-500.0, -80.0, 1000.0, 800.0), rect(3500.0, 1900.0, 1000.0, 800.0), rect(-100.0, 0.0, 9000.0, 9000.0)] {
                let c = carry(r, BIG, SMALL, stretch);
                let w = SMALL.work;
                assert!(c.x >= w.x && c.y >= w.y && c.right() <= w.right() && c.bottom() <= w.bottom(), "{r:?} to {c:?}");
            }
        }
        assert_eq!(inside(rect(5000.0, 100.0, 940.0, 500.0), SMALL.work), rect(4820.0, 130.0, 940.0, 500.0));
        // Larger than the screen: the corner with the title stays.
        assert_eq!(inside(rect(5000.0, 400.0, 2500.0, 2000.0), SMALL.work), rect(3840.0, 130.0, 2500.0, 2000.0));
    }
    fn four() -> Vec<Rect> {
        vec![rect(0.0, 0.0, 3840.0, 2160.0), rect(974.0, -1080.0, 1920.0, 1080.0), rect(-3840.0, 0.0, 3840.0, 2160.0), rect(3840.0, 130.0, 1920.0, 1080.0)]
    }
    #[test]
    fn a_map_of_the_desk() {
        let into = rect(10.0, 10.0, 520.0, 200.0);
        let m = map(&four(), into, 4.0);
        assert!(m.iter().all(|r| r.x >= into.x && r.right() <= into.right() && r.y >= into.y && r.bottom() <= into.bottom()));
        assert!(m[2].right() < m[0].x && m[1].bottom() < m[0].y && m[0].right() < m[3].x);
        assert!((m[0].w / m[0].h - 16.0 / 9.0).abs() < 0.1);
        assert!(map(&[], into, 4.0).is_empty());
        let pairs: Vec<_> = seams(&four()).into_iter().map(|s| (s.0, s.1)).collect();
        assert_eq!(pairs, [(0, 1), (0, 2), (0, 3)]);
        assert_eq!(seams(&four())[2].2, (3840.0, 670.0));
        // Only a corner in common.
        assert!(seams(&[rect(0.0, 0.0, 10.0, 10.0), rect(10.0, 10.0, 10.0, 10.0)]).is_empty());
    }
    fn mark(id: &str, x: i32) -> Mark {
        Mark { id: id.into(), place: [x, 0, 100, 100] }
    }
    #[test]
    fn screens_are_known_again() {
        let were = [mark("a", 0), mark("b", 100), mark("c", 200)];
        assert_eq!(again(&were, &[mark("b", 0), mark("a", 100), mark("c", 200)]), [Some(1), Some(0), Some(2)]);
        // One is off, and one hangs on another plug.
        assert_eq!(again(&were, &[mark("a", 0), mark("x", 200)]), [Some(0), None, Some(1)]);
        assert_eq!(again(&[mark("", 0)], &[mark("", 5)]), [None]);
    }
    #[test]
    fn windows_go_back_to_their_places() {
        let spot = |app: &str, title: &str| Spot { app: app.into(), title: title.into(), ..Default::default() };
        let places = [spot("web", "News - Browser"), spot("web", "Mail - Browser"), spot("note", "a.txt"), spot("chat", "Chat")];
        let open = [("note", "b.txt"), ("web", "Mail (3) - Browser"), ("web", "News - Browser"), ("web", "Third - Browser"), ("other", "Chat")];
        assert_eq!(pair(&places, &open), [(0, 2), (1, 1), (2, 0)]);
        assert!(pair(&places, &[]).is_empty() && pair(&[], &open).is_empty());
        let l = Layout { windows: places.to_vec(), ..Default::default() };
        assert_eq!(l.apps(), ["web", "note", "chat"]);
    }
    #[test]
    fn names_and_files() {
        let l = |n: &str| Layout { name: n.into(), screens: vec![mark("a", 0)], windows: vec![Spot { shape: Shape::Maximized, ..Default::default() }] };
        assert_eq!(unused("Layout {}", &[l("Layout 1"), l("Work"), l("Layout 3")]), "Layout 2");
        let text = serde_json::to_string(&vec![l("Work")]).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Layout>>(&text).unwrap(), [l("Work")]);
        // From a version that knows more, or less.
        assert_eq!(serde_json::from_str::<Layout>(r#"{"name":"x","colour":1}"#).unwrap().name, "x");
    }
}
