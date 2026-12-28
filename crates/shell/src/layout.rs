//! Where the islands of one screen go.
use crate::state::{Pill, State};
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{Bar, Edge, Island, Zone};
use smooth_core::layout::{fit_apps, grow, spread, Item, Placed};
use smooth_core::{rect, Rect};

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// The strip kept free for the bar.
pub const STRIP: f32 = bar::PILL_H + MARGIN * 2.0 - 4.0;

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps` and `ctx.pill`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let zones = &st.cfg.bar;
    let order: Vec<Island> = Bar::ZONES.iter().flat_map(|z| zones.in_zone(*z)).collect();
    let mid = order.iter().position(|i| *i == Island::Apps).unwrap_or(0);
    let at = |i: Island| order.iter().position(|o| *o == i).unwrap_or(mid);
    let width = |i: Island| match i {
        Island::Apps => 0.0,
        Island::Pill => bar::reserve(st, sh, *ctx),
        _ => bar::size(st, sh, *ctx, i).0,
    };
    let mut items: Vec<_> = order.iter().map(|i| Item { kind: *i, w: width(*i) }).collect();
    // With nothing to tell there is no pill, unless a panel grows from where it would be.
    let tells = st.pill() != Pill::Idle;
    let from_pill = grown.is_some_and(|g| g.0 == Island::Pill);
    // Keep the user's position in the order even when all favourite apps are closed.
    items.retain(|i| match i.kind {
        Island::Tray | Island::Screens => i.w > 0.0,
        Island::Pill => tells || from_pill,
        _ => true,
    });
    // How far the islands on one side of the apps reach.
    let side = |items: &[Item<Island>], left: bool| {
        let there = items.iter().filter(|i| i.kind != Island::Apps && i.w > 0.0 && (at(i.kind) < mid) == left);
        MARGIN + there.map(|i| i.w + GAP).sum::<f32>()
    };
    // The apps are in the middle of the screen, so the longer side says how much there is for them.
    let centred = zones.zone(Island::Apps) == Zone::Middle;
    let tasks = st.tasks_on(ctx.monitor);
    let n = tasks.len();
    // This much of the screen is theirs before any widget gets a place.
    let enough = n.min(((ctx.w * 0.4 / bar::SLOT) as usize).max(4));
    let least = 10.0 + bar::SLOT + if smooth_core::tasks::mixed(&tasks) { bar::LINE } else { 0.0 };
    let even = loop {
        let (l, r) = (side(&items, true), side(&items, false));
        let both = ctx.w - 2.0 * l.max(r) - 1.0;
        // On a very narrow screen the middle would leave them next to nothing.
        let even = centred && both >= least && fit_apps(n, bar::SLOT, least, both) >= n.min(4);
        let room = if even { both } else { ctx.w - l - r };
        ctx.apps = fit_apps(n, bar::SLOT, least, room);
        let tight = ctx.apps < enough || room < least;
        if !tight && even == centred {
            break even;
        }
        // Apps matter more than the widgets, and those furthest from them go first. Only the longer side is in the way.
        let far = |any: bool| {
            let loose = items.iter().filter(|i| !i.kind.fixed() && i.kind != Island::Screens && (any || (at(i.kind) < mid) == (l > r)));
            loose.max_by_key(|i| at(i.kind).abs_diff(mid)).map(|i| i.kind)
        };
        let Some(out) = far(!centred).or_else(|| far(true).filter(|_| tight && !even)) else { break even };
        items.retain(|i| i.kind != out);
    };
    let apps = bar::size(st, sh, *ctx, Island::Apps).0;
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = apps;
    }
    // What is left beside them is for the words in the pill.
    let (l, r) = (side(&items, true), side(&items, false));
    let left = at(Island::Pill) < mid;
    let spare = if even { (ctx.w - apps) / 2.0 - if left { l } else { r } - 1.0 } else { ctx.w - l - r - apps };
    let kept = items.iter().find(|i| i.kind == Island::Pill).map_or(0.0, |i| i.w);
    // What comes to an empty place has no room of its own, and no gap yet either.
    let guest = tells && kept == 0.0;
    ctx.pill = kept + (spare - if guest { GAP } else { 0.0 }).max(0.0).floor();
    let mut full = bar::size(st, sh, *ctx, Island::Pill).0;
    // A message that does not fit stays above the bar for its few seconds.
    let up = full > ctx.pill.max(kept) && (guest || matches!(st.pill(), Pill::Toast | Pill::Shot)) && !from_pill;
    if up && guest {
        ctx.pill = f32::MAX;
        full = bar::size(st, sh, *ctx, Island::Pill).0;
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Pill && !up) {
        i.w = kept.max(full);
    }
    let row = |pill: bool| {
        let parts = Bar::ZONES.map(|z| items.iter().filter(|i| zones.zone(i.kind) == z && (pill || i.kind != Island::Pill)).copied().collect::<Vec<_>>());
        spread([&parts[0], &parts[1], &parts[2]], Some(Island::Apps), ctx.w, GAP, MARGIN)
    };
    let mut placed = row(true);
    if up && guest {
        // It is not among them, so they do not even make a gap for it.
        for still in row(false) {
            placed.iter_mut().filter(|p| p.kind == still.kind).for_each(|p| p.x = still.x);
        }
    }
    if let Some((i, s)) = grown {
        // A panel stays over its island, and one at the end of the bar opens towards the middle.
        let hold = match zones.zone(i) {
            Zone::Left => 0.0,
            Zone::Middle => 0.5,
            Zone::Right => 1.0,
        };
        placed = grow(&placed, i, s.0, hold, ctx.w, GAP, MARGIN);
    }
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let line = line(st, *ctx);
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill => bar::pill_height(st),
            _ => bar::H,
        };
        // Panels grow away from the edge.
        let y = if bottom { line + rest / 2.0 - h } else { line - rest / 2.0 };
        if p.kind != Island::Pill || from_pill {
            return (p.kind, rect(p.x, y, p.w, h));
        }
        // Over its place, which may be wider or narrower than what is in it now.
        let x = (p.x + (p.w - full) / 2.0).round().min(ctx.w - MARGIN - full).max(MARGIN);
        let off = if up { bar::PILL_H + clear(st) } else { 0.0 };
        (p.kind, rect(x, if bottom { y - off } else { y + off }, full, h))
    };
    placed.into_iter().map(place).collect()
}
/// The middle of the row.
fn line(st: &State, ctx: Ctx) -> f32 {
    let d = MARGIN + bar::PILL_H / 2.0;
    if st.cfg.bar.edge == Edge::Bottom {
        ctx.h - d
    } else {
        d
    }
}
/// The distance between the row and what floats over it. Magnified apps reach above the bar.
fn clear(st: &State) -> f32 {
    if st.cfg.bar.magnify {
        16.0
    } else {
        10.0
    }
}
/// The pill when the rest of the bar is away: in the middle, and it may say everything.
pub fn lone(st: &State, sh: &Shared, ctx: &mut Ctx) -> Rect {
    ctx.pill = f32::MAX;
    let (w, h) = bar::size(st, sh, *ctx, Island::Pill);
    let y = line(st, *ctx) + if st.cfg.bar.edge == Edge::Bottom { bar::PILL_H / 2.0 - h } else { -bar::PILL_H / 2.0 };
    rect(((ctx.w - w) / 2.0).round(), y, w, h)
}
/// Whether the pill there has left the row for the place above it.
pub fn raised(st: &State, ctx: Ctx, r: Rect) -> bool {
    if st.cfg.bar.edge == Edge::Bottom {
        r.bottom() <= ctx.h - STRIP
    } else {
        r.y >= STRIP
    }
}

/// Keep the whole row clear, even when a notification makes the pill taller. `over`: one that is above the row.
pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32), over: Option<Rect>) -> Rect {
    let gap = clear(st);
    let w = size.0.min((ctx.w - 2.0 * MARGIN).max(1.0));
    let x = (from.cx() - w / 2.0).clamp(MARGIN, (ctx.w - w - MARGIN).max(MARGIN));
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let inset = match over {
        None => MARGIN + bar::pill_height(st) + gap,
        Some(o) if o.x < x + w + gap && x < o.right() + gap => gap + if bottom { ctx.h - o.y } else { o.bottom() },
        Some(_) => MARGIN + bar::PILL_H + gap,
    };
    let h = size.1.min((ctx.h - inset - MARGIN).max(1.0));
    rect(x, if bottom { ctx.h - inset - h } else { inset }, w, h)
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let x = (from.cx() - s.0 / 2.0).clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN));
    let bottom = ctx.h - MARGIN - bar::PILL_H;
    let y = if st.cfg.bar.edge == Edge::Bottom { from.y.min(bottom + 3.0) - gap - s.1 } else { from.bottom().max(MARGIN + bar::PILL_H - 3.0) + gap };
    rect(x, y.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    if if bottom { y > ctx.h - STRIP } else { y < STRIP } {
        return above(st, ctx, rect(x, if bottom { ctx.h - STRIP } else { STRIP }, 0.0, 0.0), s, 4.0);
    }
    let top = if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y };
    rect(x.clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN)), top.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx { apps: 0, pill: f32::MAX, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
    }

    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert_eq!(v.iter().any(|i| i.0 == Island::Pill), grown.is_some_and(|g| g.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn popovers_clear_the_bar_on_both_edges() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size, None);
                        assert!(r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= MARGIN && r.bottom() <= h - MARGIN, "{r:?} on {w}x{h}");
                        for (_, island) in &row {
                            match edge {
                                Edge::Bottom => assert!(r.bottom() + 10.0 <= island.y),
                                Edge::Top => assert!(r.y >= island.bottom() + 10.0),
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = popover(&st, ctx, button, size, None);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), button.cx());
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::PILL_H - 10.0);
        }
    }
    #[test]
    fn apps_are_in_the_middle_and_the_clock_in_the_corner() {
        let sh = shared();
        for w in [1536.4, 1920.0, 2560.0] {
            let (mut ctx, mut st) = screen(w, 864.0);
            let v = islands(&st, &sh, &mut ctx, None);
            let of = |v: &[(Island, Rect)], i: Island| v.iter().find(|x| x.0 == i).unwrap().1;
            assert!((of(&v, Island::Apps).cx() - w / 2.0).abs() <= 1.0);
            assert_eq!(v[0].1.x, MARGIN);
            let end = |v: &[(Island, Rect)]| (v[v.len() - 1].0, w - MARGIN - v[v.len() - 1].1.right());
            assert!(matches!(end(&v), (Island::Status, 0.0..=1.0)));
            // The button for the desktop is behind it, where Windows has its own.
            st.cfg.bar.order.push(Island::ShowDesktop);
            let v = islands(&st, &sh, &mut ctx, None);
            assert!(matches!(end(&v), (Island::ShowDesktop, 0.0..=1.0)));
            // An open panel leaves the clock alone.
            let clock = of(&v, Island::Status);
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (456.0, 700.0))));
            assert_eq!(of(&v, Island::Status), clock);
        }
    }
    fn tasks(n: usize) -> Vec<smooth_core::tasks::Task> {
        (0..n).map(|i| smooth_core::tasks::Task { id: i.to_string(), windows: vec![], pinned: true }).collect()
    }
    fn toast(title: &str) -> crate::state::Toast {
        let note = smooth_platform::notify::Note {
            title: title.into(),
            body: "Are you coming tonight? We start at eight.".into(),
            app: "Chat".into(),
            id: 1,
            aumid: String::new(),
            at: 0,
            face: None,
            link: None,
        };
        crate::state::Toast { note, until: std::time::Instant::now() + std::time::Duration::from_secs(60), to: crate::state::To::Sender }
    }
    fn song(st: &mut State) {
        let (app, title, artist) = ("player".into(), "A rather long title of a song".into(), "Somebody".into());
        let at = std::time::Instant::now();
        st.track =
            Some(smooth_platform::media::Track { app, title, artist, cover: None, playing: true, position: 0.0, duration: 200.0, at, can_next: true, can_prev: true, can_seek: true, sources: 1 });
    }
    fn volume(st: &mut State) {
        st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
    }
    /// However many apps there are and whatever is beside them.
    #[test]
    fn the_apps_never_leave_the_middle() {
        let sh = shared();
        let mut checked = 0;
        for w in [1097.0, 1280.0, 1536.4, 1706.7, 1920.0, 2560.0] {
            for set in 0..7 {
                let (mut ctx, mut st) = screen(w, 1080.0);
                st.cfg.weather.town = Some(smooth_core::feeds::Town { name: "Oslo".into(), region: "NO".into(), lat: 59.9, lon: 10.7 });
                match set {
                    1 => song(&mut st),
                    2 => st.toast = Some(toast("Message from somebody with a long name")),
                    // Everything there is, and two of them beside the apps.
                    3 => st.cfg.bar.order = Island::ALL.to_vec(),
                    4 => {
                        st.cfg.bar.put(Island::Weather, Zone::Middle, None);
                        st.cfg.bar.put(Island::Pill, Zone::Middle, Some(Island::Apps));
                        song(&mut st);
                    }
                    5 => volume(&mut st),
                    // It comes and goes between two others.
                    6 => {
                        st.cfg.bar.put(Island::Pill, Zone::Right, Some(Island::Status));
                        volume(&mut st);
                    }
                    _ => {}
                }
                for n in 0..45 {
                    st.tasks = tasks(n);
                    let v = islands(&st, &sh, &mut ctx, None);
                    let apps = v.iter().find(|i| i.0 == Island::Apps).unwrap().1;
                    assert!((apps.cx() - w / 2.0).abs() <= 1.0, "{apps:?} with {n} on {w}, {set}");
                    let row: Vec<_> = v.iter().filter(|i| !raised(&st, ctx, i.1)).collect();
                    assert!(row.windows(2).all(|p| p[0].1.right() + GAP <= p[1].1.x + 0.01), "{v:?}");
                    assert!(v.iter().all(|i| i.1.x >= MARGIN && i.1.right() <= w - MARGIN + 0.01), "{v:?}");
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 6 * 7 * 45);
    }
    #[test]
    fn the_pill_says_less_before_an_app_has_to_go() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        // Nothing on the left, so that the pill is on the longer side.
        st.cfg.bar.order = vec![Island::Apps, Island::Pill, Island::Status];
        let pill = |v: &[(Island, Rect)]| v.iter().find(|i| i.0 == Island::Pill).unwrap().1;
        song(&mut st);
        st.tasks = tasks(5);
        let words = pill(&islands(&st, &sh, &mut ctx, None)).w;
        st.tasks = tasks(40);
        let few = pill(&islands(&st, &sh, &mut ctx, None)).w;
        assert!(few <= 120.0 && words > few + 60.0, "{words} {few}");
    }
    #[test]
    fn with_nothing_to_tell_there_is_no_pill() {
        let sh = shared();
        for (n, before) in [(3, None), (40, None), (40, Some(Island::Status))] {
            let (mut ctx, mut st) = screen(1920.0, 1080.0);
            // Nothing on the left, so that the pill is on the longer side.
            st.cfg.bar.order = vec![Island::Apps, Island::Pill, Island::Status];
            if before.is_some() {
                st.cfg.bar.order.push(Island::ShowDesktop);
                st.cfg.bar.put(Island::Pill, Zone::Right, Some(Island::ShowDesktop));
            }
            st.tasks = tasks(n);
            let calm = islands(&st, &sh, &mut ctx, None);
            let apps = ctx.apps;
            assert!(calm.iter().all(|i| i.0 != Island::Pill), "{calm:?}");
            // The volume comes and goes without moving an app, and on a full bar without moving anything.
            volume(&mut st);
            let v = islands(&st, &sh, &mut ctx, None);
            let (pill, rest): (Vec<_>, Vec<_>) = v.into_iter().partition(|i| i.0 == Island::Pill);
            assert!(pill[0].1.w > bar::PILL_H, "it is told in full: {pill:?}");
            assert_eq!(ctx.apps, apps);
            assert_eq!(raised(&st, ctx, pill[0].1), n == 40);
            if n == 40 {
                assert_eq!(rest, calm);
            }
            // A song has a place of its own.
            st.volume_until = None;
            song(&mut st);
            assert!(islands(&st, &sh, &mut ctx, None).iter().any(|i| i.0 == Island::Pill && !raised(&st, ctx, i.1)));
        }
    }
    #[test]
    fn a_message_moves_nothing_on_a_full_bar() {
        let sh = shared();
        for edge in [Edge::Bottom, Edge::Top] {
            let (mut ctx, mut st) = screen(1920.0, 1080.0);
            st.cfg.bar.edge = edge;
            let rest = |v: Vec<(Island, Rect)>| v.into_iter().partition::<Vec<_>, _>(|i| i.0 != Island::Pill);
            for (n, above) in [(40, true), (3, false)] {
                (st.tasks, st.toast) = (tasks(n), None);
                let (before, _) = rest(islands(&st, &sh, &mut ctx, None));
                let apps = ctx.apps;
                st.toast = Some(toast("Message from somebody"));
                let (after, pill) = rest(islands(&st, &sh, &mut ctx, None));
                assert_eq!((before, apps), (after, ctx.apps));
                let r = pill[0].1;
                assert_eq!(raised(&st, ctx, r), above, "{r:?}");
                // A panel goes over it, or stays where it is when it is beside it.
                let over = above.then_some(r);
                let p = popover(&st, ctx, rect(r.cx(), 0.0, 0.0, 0.0), (384.0, 500.0), over);
                assert!(if edge == Edge::Bottom { p.bottom() + 10.0 <= r.y } else { p.y >= r.bottom() + 10.0 }, "{p:?} {r:?}");
                if above {
                    st.toast = None;
                    let was = popover(&st, ctx, rect(300.0, 0.0, 0.0, 0.0), (384.0, 500.0), None);
                    assert_eq!(popover(&st, ctx, rect(300.0, 0.0, 0.0, 0.0), (384.0, 500.0), over), was);
                }
            }
        }
    }
    #[test]
    fn apps_come_before_widgets_on_much_of_the_screen() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1280.0, 720.0);
        st.tasks = tasks(18);
        let v = islands(&st, &sh, &mut ctx, None);
        assert!(ctx.apps >= 12, "{}", ctx.apps);
        for must in [Island::Status, Island::Apps] {
            assert!(v.iter().any(|i| i.0 == must), "{must:?}");
        }
        assert!(v.windows(2).all(|p| p[0].1.right() + GAP <= p[1].1.x + 0.01) && v[v.len() - 1].1.right() <= 1272.0, "{v:?}");
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        st.cfg.bar.order = Island::ALL.to_vec();
        song(&mut st);
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (v[0].1, v[v.len() - 1].1);
            assert!(first.x >= MARGIN && (0.0..=1.0).contains(&(w - MARGIN - last.right())), "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
}
