//! Where the islands go: a row at each end of the bar and one in the middle of the screen.

use crate::{rect, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<K> {
    pub kind: K,
    pub w: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed<K> {
    pub kind: K,
    pub x: f32,
    pub w: f32,
}

/// The left, middle and right part of the bar. The middle one is centred on the screen, and makes way when
/// one of the others gets that far. If `anchor` is in it, that one is in the centre and the others beside it.
pub fn spread<K: Copy + PartialEq>(parts: [&[Item<K>]; 3], anchor: Option<K>, width: f32, gap: f32, margin: f32) -> Vec<Placed<K>> {
    let mut out = Vec::with_capacity(parts.iter().map(|p| p.len()).sum());
    // Lays out one part and says where the next thing could begin.
    let mut lay = |part: &[Item<K>], mut x: f32| {
        for i in part {
            out.push(Placed { kind: i.kind, x, w: i.w });
            x += i.w + gap;
        }
        x
    };
    // Each with the gap to its neighbour.
    let [_, middle, right] = parts.map(|p| p.iter().map(|i| i.w + gap).sum::<f32>());
    let first = lay(parts[0], margin);
    let last = width - margin - right;
    let centred = match parts[1].iter().position(|i| Some(i.kind) == anchor) {
        Some(n) => (width - parts[1][n].w) / 2.0 - parts[1][..n].iter().map(|i| i.w + gap).sum::<f32>(),
        None => (width - middle + gap) / 2.0,
    };
    let next = lay(parts[1], centred.round().min((last - middle + gap).floor()).max(first));
    lay(parts[2], (last + gap).floor().max(if parts[1].is_empty() { first } else { next }));
    out
}

/// Which part of the bar a dragged thing belongs to, and how many of the others there come before it. `parts` are those
/// others. The border between two parts is halfway between them.
pub fn drop_zone<K: Copy + PartialEq>(parts: [&[Item<K>]; 3], anchor: Option<K>, x: f32, width: f32, gap: f32, margin: f32) -> (usize, usize) {
    let all = spread(parts, anchor, width, gap, margin);
    let (left, rest) = all.split_at(parts[0].len());
    let (middle, right) = rest.split_at(parts[1].len());
    let begin = |p: &[Placed<K>], none: f32| p.first().map_or(none, |p| p.x);
    let end = |p: &[Placed<K>], none: f32| p.last().map_or(none, |p| p.x + p.w);
    let zone = if x < (end(left, margin) + begin(middle, width / 2.0)) / 2.0 {
        0
    } else if x <= (end(middle, width / 2.0) + begin(right, width - margin)) / 2.0 {
        1
    } else {
        2
    };
    (zone, [left, middle, right][zone].iter().filter(|p| p.x + p.w / 2.0 <= x).count())
}

/// One island takes a different width, and those in its way make room for it. `hold` says which
/// point of it stays where it was: 0 is the left edge, 1 the right one. Who no longer fits is left out.
pub fn grow<K: Copy + PartialEq>(row: &[Placed<K>], who: K, w: f32, hold: f32, width: f32, gap: f32, margin: f32) -> Vec<Placed<K>> {
    let Some(at) = row.iter().position(|p| p.kind == who) else { return row.to_vec() };
    let (old, last) = (row[at], (width - margin - w).max(margin));
    let new = Placed { x: (old.x + (old.w - w) * hold).round().clamp(margin, last), w, ..old };
    let mut out = vec![new];
    let mut x = new.x;
    for p in row[..at].iter().rev() {
        x = p.x.min(x - gap - p.w);
        if x < margin {
            break;
        }
        out.insert(0, Placed { x, ..*p });
    }
    let mut x = new.x + new.w + gap;
    for p in &row[at + 1..] {
        x = x.max(p.x);
        if x + p.w > width - margin {
            break;
        }
        out.push(Placed { x, ..*p });
        x += p.w + gap;
    }
    out
}

/// How many apps fit. With overflow one slot goes to the "more" button.
pub fn fit_apps(count: usize, slot: f32, pad: f32, room: f32) -> usize {
    let slots = ((room - pad) / slot).floor().max(1.0) as usize;
    if count <= slots {
        count
    } else {
        slots.saturating_sub(1)
    }
}

/// Where a dragged thing belongs, given the centres of all things in order (its own included).
/// A neighbour gives way only once the pointer passes its centre.
pub fn drop_index(centres: &[f32], from: usize, x: f32) -> usize {
    let mut i = from;
    while i + 1 < centres.len() && x > centres[i + 1] {
        i += 1;
    }
    while i > 0 && x < centres[i - 1] {
        i -= 1;
    }
    i
}

/// Where a dragged app belongs, and whether it is a pin there. `apps` are the centres and whether each is pinned,
/// the pins first; `reach` is from the centre of an app to the line between the two kinds. `open`: only an app with a
/// window can be among the others. `other`: there are, or were, others without the dragged one.
pub fn drop_app(apps: &[(f32, bool)], from: usize, x: f32, reach: f32, open: bool, other: bool) -> (usize, bool) {
    let centres: Vec<f32> = apps.iter().map(|a| a.0).collect();
    let pins = apps.iter().filter(|a| a.1).count();
    let to = drop_index(&centres, from, x);
    if !apps[from].1 {
        // Beyond the line it is a pin, even if no neighbour has given way yet.
        return (to, to < pins || pins > 0 && from == pins && x < centres[from] - reach);
    }
    if !open {
        return (to.min(pins - 1), true);
    }
    let over = to >= pins || other && to + 1 == pins && x > centres[to] + reach;
    (to, !over)
}

pub fn move_item<T>(v: &mut Vec<T>, from: usize, to: usize) {
    if from != to && from < v.len() && to < v.len() {
        let x = v.remove(from);
        v.insert(to, x);
    }
}

/// Where a window of that size goes when it is dropped at a point: around it, but never over the
/// edges of `work`, and no larger than that.
pub fn land(size: (f32, f32), at: (f32, f32), work: Rect) -> Rect {
    let (w, h) = (size.0.min(work.w), size.1.min(work.h));
    let within = |v: f32, a: f32, b: f32| v.clamp(a, b.max(a)).round();
    rect(within(at.0 - w / 2.0, work.x, work.right() - w), within(at.1 - h / 2.0, work.y, work.bottom() - h), w, h)
}

/// Tight bounding box `(x, y, w, h)` covering `boxes`, clamped to `0..w` and `0..h`.
/// Empty input yields `(0, 0, 1, 1)` so an input window stays tiny and never spans the screen.
pub fn input_bounds(boxes: &[(i32, i32, i32, i32, i32)], w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (mw, mh) = (w.max(0), h.max(0));
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for &(l, t, r, b, _) in boxes {
        let (l, t, r, b) = (l.clamp(0, mw), t.clamp(0, mh), r.clamp(0, mw), b.clamp(0, mh));
        if r > l && b > t {
            min_x = min_x.min(l);
            min_y = min_y.min(t);
            max_x = max_x.max(r);
            max_y = max_y.max(b);
        }
    }
    if min_x < max_x && min_y < max_y {
        (min_x, min_y, max_x - min_x, max_y - min_y)
    } else {
        (0, 0, 1, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_dropped_window_stays_on_its_screen() {
        let work = rect(-1920.0, 360.0, 1920.0, 1040.0);
        assert_eq!(land((800.0, 600.0), (-960.0, 880.0), work), rect(-1360.0, 580.0, 800.0, 600.0));
        assert_eq!(land((800.0, 600.0), (-1919.0, 361.0), work), rect(-1920.0, 360.0, 800.0, 600.0));
        assert_eq!(land((800.0, 600.0), (-1.0, 1399.0), work), rect(-800.0, 800.0, 800.0, 600.0));
        assert_eq!(land((2560.0, 1400.0), (-5.0, 900.0), work), work);
    }
    #[test]
    fn dragging_over_the_line_pins_and_unpins() {
        let apps = [(100.0, true), (140.0, true), (190.0, false), (230.0, false)];
        let at = |from, x| drop_app(&apps, from, x, 25.0, true, true);
        // Among their own kind.
        assert_eq!([at(0, 100.0), at(0, 145.0), at(3, 185.0), at(2, 170.0)], [(0, true), (1, true), (2, false), (2, false)]);
        // Over the line, with and without a neighbour that gives way.
        assert_eq!([at(1, 166.0), at(1, 200.0), at(2, 164.0), at(3, 120.0)], [(1, false), (2, false), (2, true), (1, true)]);
        // What is closed would be gone from the bar.
        assert_eq!(drop_app(&apps, 1, 400.0, 25.0, false, true), (1, true));
        // The last place of the pins is not beyond a line that is not there, unless it was a moment ago.
        assert_eq!(drop_app(&apps[..2], 1, 400.0, 25.0, true, false), (1, true));
        assert_eq!(drop_app(&apps[..2], 1, 400.0, 25.0, true, true), (1, false));
        assert_eq!(drop_app(&apps[2..], 0, 0.0, 25.0, true, true), (0, false));
    }
    fn it(k: char, w: f32) -> Item<char> {
        Item { kind: k, w }
    }
    fn even(p: &[Placed<char>]) -> bool {
        p.windows(2).all(|w| (w[1].x - w[0].x - w[0].w - 8.0).abs() < 1e-3)
    }
    fn row(items: &[Item<char>], width: f32, gap: f32) -> Vec<Placed<char>> {
        spread([&[], items, &[]], None, width, gap, 8.0)
    }
    #[test]
    fn each_part_has_its_place() {
        let (l, m, r) = ([it('m', 160.0), it('c', 140.0)], [it('a', 600.0)], [it('p', 200.0), it('s', 220.0)]);
        let v = spread([&l, &m, &r], None, 1920.0, 8.0, 8.0);
        assert_eq!(v.iter().map(|p| p.x).collect::<Vec<_>>(), [8.0, 176.0, 660.0, 1484.0, 1692.0]);
        // The middle stays there whatever is beside it, until it would be covered.
        assert_eq!(spread([&[], &m, &r], None, 1920.0, 8.0, 8.0)[0].x, 660.0);
        let v = spread([&l, &m, &r], None, 1366.0, 8.0, 8.0);
        assert_eq!((v[2].x, v[2].x + v[2].w + 8.0), (324.0, 932.0));
        assert_eq!(v[3].x, 930.0_f32.max(932.0));
        let v = spread([&l, &[], &r], None, 1000.0, 8.0, 8.0);
        assert_eq!((v[1].x + v[1].w, v[2].x, v[3].x + v[3].w), (316.0, 564.0, 992.0));
        // Nothing lies on top of anything, however narrow it is.
        for w in [300.0, 700.0, 1000.0, 1300.0, 1340.0] {
            let v = spread([&l, &m, &r], None, w, 8.0, 8.0);
            assert!(v.windows(2).all(|p| p[0].x + p[0].w + 8.0 <= p[1].x), "{v:?}");
        }
    }
    #[test]
    fn the_anchor_is_in_the_centre_whatever_is_beside_it() {
        let (l, r) = ([it('m', 160.0)], [it('s', 220.0)]);
        for m in [vec![it('a', 600.0)], vec![it('w', 150.0), it('a', 600.0)], vec![it('a', 600.0), it('p', 200.0)], vec![it('x', 40.0), it('w', 90.0), it('a', 600.0), it('p', 200.0)]] {
            let v = spread([&l, &m, &r], Some('a'), 1920.0, 8.0, 8.0);
            let a = v.iter().find(|p| p.kind == 'a').unwrap();
            assert_eq!(a.x + a.w / 2.0, 960.0, "{v:?}");
            assert!(v.windows(2).all(|p| p[0].x + p[0].w + 8.0 <= p[1].x), "{v:?}");
        }
    }
    #[test]
    fn a_dragged_island_finds_its_part() {
        let (l, m, r) = ([it('m', 160.0), it('c', 140.0)], [it('a', 600.0)], [it('p', 200.0), it('s', 220.0)]);
        let at = |x: f32| drop_zone([&l, &m, &r], None, x, 1920.0, 8.0, 8.0);
        assert_eq!([at(0.0), at(100.0), at(300.0), at(480.0)], [(0, 0), (0, 1), (0, 2), (0, 2)]);
        assert_eq!([at(500.0), at(900.0), at(1000.0), at(1370.0)], [(1, 0), (1, 0), (1, 1), (1, 1)]);
        assert_eq!([at(1380.0), at(1600.0), at(1919.0)], [(2, 0), (2, 1), (2, 2)]);
        // Also into a part with nothing in it.
        let at = |x: f32| drop_zone([&[], &m, &[]], None, x, 1920.0, 8.0, 8.0);
        assert_eq!([at(100.0), at(700.0), at(1800.0)], [(0, 0), (1, 0), (2, 0)]);
        let at = |x: f32| drop_zone([&l, &[], &r], None, x, 1920.0, 8.0, 8.0);
        assert_eq!([at(100.0), at(960.0), at(1900.0)], [(0, 1), (1, 0), (2, 2)]);
    }
    #[test]
    fn a_panel_moves_only_what_is_in_its_way() {
        let (l, m, r) = ([it('m', 160.0)], [it('a', 600.0)], [it('p', 200.0), it('s', 220.0)]);
        let v = spread([&l, &m, &r], None, 1920.0, 8.0, 8.0);
        let p = grow(&v, 'p', 400.0, 1.0, 1920.0, 8.0, 8.0);
        assert_eq!((p[0], p[1], p[2].x + p[2].w, p[3]), (v[0], v[1], v[2].x + v[2].w, v[3]));
        let p = grow(&v, 'p', 700.0, 1.0, 1920.0, 8.0, 8.0);
        assert_eq!((p[0], p[1].x + p[1].w + 8.0), (v[0], p[2].x));
    }
    #[test]
    fn the_row_is_centred_whatever_is_in_it() {
        for items in [vec![it('p', 230.0)], vec![it('s', 232.0), it('p', 230.0), it('a', 346.0), it('i', 96.0)], vec![it('p', 200.0), it('a', 300.0)]] {
            let p = row(&items, 1920.0, 8.0);
            let last = p.last().unwrap();
            assert!(even(&p) && p.len() == items.len(), "{p:?}");
            assert!((p[0].x - (1920.0 - last.x - last.w)).abs() <= 1.0, "{p:?}");
        }
    }
    #[test]
    fn neighbours_step_back_from_the_one_that_grows() {
        let r = row(&[it('s', 200.0), it('p', 200.0), it('a', 300.0)], 1200.0, 8.0);
        let p = grow(&r, 'p', 400.0, 0.5, 1200.0, 8.0, 8.0);
        assert!(even(&p) && p.len() == 3);
        assert_eq!(p[1].x + 200.0, r[1].x + 100.0, "it stays over the same place");
        // The one at the end grows outwards and nobody has to move.
        let p = grow(&r, 's', 300.0, 1.0, 1200.0, 8.0, 8.0);
        assert_eq!((p[0].x + p[0].w, p[1], p[2]), (r[0].x + r[0].w, r[1], r[2]));
    }
    #[test]
    fn what_grows_stays_on_the_screen() {
        let r = row(&[it('w', 100.0), it('s', 200.0), it('p', 200.0), it('a', 300.0)], 1000.0, 8.0);
        let p = grow(&r, 's', 400.0, 1.0, 1000.0, 8.0, 8.0);
        assert_eq!(p[0], Placed { kind: 's', x: 8.0, w: 400.0 });
        assert!(even(&p) && p.last().unwrap().x + p.last().unwrap().w <= 992.0);
        assert_eq!(p.iter().map(|p| p.kind).collect::<String>(), "spa", "the outermost gives way");
    }
    #[test]
    fn overflow_keeps_room_for_more() {
        assert_eq!(fit_apps(5, 40.0, 10.0, 210.0), 5);
        assert_eq!(fit_apps(6, 40.0, 10.0, 210.0), 4);
        assert_eq!(fit_apps(3, 40.0, 10.0, 0.0), 0);
    }
    #[test]
    fn neighbours_wait_for_the_pointer() {
        let c = [20.0, 60.0, 100.0, 140.0];
        assert_eq!(drop_index(&c, 1, 95.0), 1);
        assert_eq!(drop_index(&c, 1, 101.0), 2);
        assert_eq!(drop_index(&c, 1, 500.0), 3);
        assert_eq!(drop_index(&c, 3, 19.0), 0);
        let mut v = vec![1, 2, 3, 4];
        move_item(&mut v, 0, 2);
        assert_eq!(v, [2, 3, 1, 4]);
    }
    #[test]
    fn input_bounds_tightly_wraps_active_regions() {
        assert_eq!(input_bounds(&[], 1920, 1080), (0, 0, 1, 1));
        assert_eq!(input_bounds(&[(500, 500, 500, 520, 0), (-50, -50, -10, -10, 0)], 1920, 1080), (0, 0, 1, 1));
        let bar_and_panel = [(400, 1020, 1520, 1080, 20), (760, 420, 1160, 1020, 24)];
        let b = input_bounds(&bar_and_panel, 1920, 1080);
        assert_eq!(b, (400, 420, 1120, 660));
        assert!(b.2 < 1920 && b.3 < 1080);
        assert_eq!(input_bounds(&[(-40, 1030, 2000, 1120, 18)], 1920, 1080), (0, 1030, 1920, 50));
    }
}
