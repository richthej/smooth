//! What all widgets have in common: their menu, their place, and how they snap to it.
use crate::data::{self, What, Widget};
use crate::{engine, host};
use smooth_kit::{g, App, Cx, Item, Kind, Mouse, MouseKind, Spec};
use smooth_platform::util::{self, monitors, Monitor};

/// What the menu of any widget can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Common {
    Zoom(f32),
    Add(What),
    Remove,
    Papers,
    Next,
    Autostart,
    Quit,
}

pub fn menu<A: Clone>(id: u32, own: Vec<Item<A>>, wrap: impl Fn(Common) -> A) -> Vec<Item<A>> {
    let w = data::widget(id);
    let mut m = own;
    if !m.is_empty() {
        m.push(Item::line());
    }
    m.push(Item::heading("Size"));
    for (name, z) in [("Small", 0.8), ("Medium", 1.0), ("Large", 1.3)] {
        m.push(Item::choice(name, w.zoom == z, wrap(Common::Zoom(z))));
    }
    m.push(Item::line());
    m.push(Item::heading("Add to the desktop"));
    for (glyph, name, what) in [(g::CLOCK, "Clock", What::Clock), (g::CALENDAR, "Calendar", What::Calendar), (g::LIST, "List", What::List)] {
        m.push(Item::new(glyph, name, wrap(Common::Add(what))));
    }
    m.push(Item::line());
    m.push(Item::new(g::PICTURE, "Wallpapers…", wrap(Common::Papers)));
    if data::desk(|d| d.papers.on) {
        m.push(Item::new(g::NEXT, "Next wallpaper", wrap(Common::Next)));
    }
    m.push(Item::choice("Start with Windows", host::autostart(), wrap(Common::Autostart)));
    m.push(Item::line());
    m.push(Item::new(g::BIN, "Remove this widget", wrap(Common::Remove)));
    m.push(Item::new(g::POWER, "Close all widgets", wrap(Common::Quit)));
    m
}
pub fn act<A: 'static>(id: u32, cx: &mut Cx<A>, a: Common, size: (f32, f32)) {
    match a {
        Common::Zoom(z) => {
            data::change_widget(id, |w| w.zoom = z);
            cx.zoom(z, size.0, size.1);
        }
        Common::Add(what) => {
            data::change(|d| {
                d.add(what);
            });
            cx.job(|_| {
                host::sync();
                None
            });
        }
        Common::Remove => {
            data::change(|d| d.widgets.retain(|w| w.id != id));
            cx.job(|_| {
                host::sync();
                None
            });
        }
        Common::Papers => cx.job(|_| {
            crate::papers::show();
            None
        }),
        Common::Next => engine::next(),
        Common::Autostart => host::set_autostart(!host::autostart()),
        Common::Quit => cx.job(|_| {
            host::quit();
            None
        }),
    }
}
/// The right button opens the menu; everything else is up to the widget.
pub fn right<A>(m: &Mouse<A>) -> bool {
    m.kind == MouseKind::Right
}

/// Distance from the edges of the screen, and between two widgets.
const EDGE: i32 = 20;
const GAP: i32 = 12;

fn near(at: (i32, i32, i32, i32)) -> Option<Monitor> {
    let (cx, cy) = (at.0 + at.2 / 2, at.1 + at.3 / 2);
    monitors().into_iter().min_by_key(|m| {
        let dx = (m.x - cx).max(cx - (m.x + m.w)).max(0) as i64;
        let dy = (m.y - cy).max(cy - (m.y + m.h)).max(0) as i64;
        dx * dx + dy * dy
    })
}
/// The nearest of some places within reach.
fn pull(at: i32, to: &[i32], reach: i32) -> i32 {
    to.iter().copied().min_by_key(|t| (t - at).abs()).filter(|t| (t - at).abs() <= reach).unwrap_or(at)
}
pub fn snap(id: u32, at: &mut (i32, i32, i32, i32)) {
    let Some(m) = near(*at) else { return };
    let k = m.scale;
    let (edge, gap) = ((EDGE as f32 * k) as i32, (GAP as f32 * k) as i32);
    let (w, h) = (at.2, at.3);
    let (mut xs, mut ys) = (vec![m.x + edge, m.x + m.w - edge - w, m.x + (m.w - w) / 2], vec![m.y + edge, m.y + m.h - edge - h]);
    for (x, y, ow, oh) in host::places(id) {
        // Only those beside or above it.
        if y < at.1 + h + gap * 4 && at.1 < y + oh + gap * 4 {
            xs.extend([x + ow + gap, x - gap - w, x, x + ow - w]);
        }
        if x < at.0 + w + gap * 4 && at.0 < x + ow + gap * 4 {
            ys.extend([y + oh + gap, y - gap - h, y, y + oh - h]);
        }
    }
    let reach = (12.0 * k) as i32;
    (at.0, at.1) = (pull(at.0, &xs, reach), pull(at.1, &ys, reach));
}
/// Where a new widget goes: down the right edge of the main screen, then to the left.
fn free(id: u32, w: i32, h: i32) -> (i32, i32) {
    let Some(m) = monitors().into_iter().find(|m| m.primary) else { return (80, 80) };
    let (edge, gap) = ((EDGE as f32 * m.scale) as i32, (GAP as f32 * m.scale) as i32);
    let taken = host::places(id);
    // Room for the bar at the bottom.
    let bottom = m.y + m.h - (90.0 * m.scale) as i32;
    let mut x = m.x + m.w - edge - w;
    while x > m.x {
        let mut y = m.y + edge;
        while y + h <= bottom {
            match taken.iter().find(|t| x < t.0 + t.2 && t.0 < x + w && y < t.1 + t.3 && t.1 < y + h) {
                Some(t) => y = t.1 + t.3 + gap,
                None => return (x, y),
            }
        }
        x = taken.iter().filter(|t| t.0 < x + w && x < t.0 + t.2).map(|t| t.0 - gap - w).min().unwrap_or(m.x);
    }
    (m.x + edge, m.y + edge)
}
/// Where a widget belongs. If its screen is gone, on the one that is nearest.
pub fn place(id: u32, w: i32, h: i32) -> (i32, i32) {
    let Some((x, y)) = data::widget(id).at else { return free(id, w, h) };
    if monitors().iter().any(|m| x < m.x + m.w && m.x < x + w && y < m.y + m.h && m.y < y + h) {
        return (x, y);
    }
    match near((x, y, w, h)) {
        Some(m) => (x.clamp(m.x, (m.x + m.w - w).max(m.x)), y.clamp(m.y, (m.y + m.h - h).max(m.y))),
        None => (x, y),
    }
}
pub fn open<T: App>(w: &Widget, app: T, size: (f32, f32)) -> windows::core::Result<isize> {
    // Its scale is that of the screen it will be on, so that is worked out first.
    let scale = |x: i32, y: i32| monitors().iter().find(|m| m.id == util::monitor_at(x, y)).map_or(1.0, |m| m.scale) * smooth_kit::win::kit().look().cfg.general.size.factor() * w.zoom;
    let first = w.at.unwrap_or((0, 0));
    let k = scale(first.0, first.1);
    let px = ((size.0 * k).round() as i32, (size.1 * k).round() as i32);
    let at = place(w.id, px.0, px.1);
    if w.at.is_none() {
        data::change_widget(w.id, |x| x.at = Some(at));
    }
    smooth_kit::win::open(app, Spec { kind: Kind::Widget, title: format!("{:?}", w.what), size, at: Some(at), zoom: w.zoom, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pulled_only_from_close_by() {
        assert_eq!(pull(103, &[100, 300], 12), 100);
        assert_eq!(pull(150, &[100, 300], 12), 150);
        assert_eq!(pull(295, &[100, 300], 12), 300);
        assert_eq!(pull(5, &[], 12), 5);
    }
}
