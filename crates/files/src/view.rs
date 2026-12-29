//! How the window looks.
use crate::app::*;
use crate::data::keep;
use crate::disk::{self, Drive, DriveKind, Entry};
use crate::pane::{self, By, Grid, Pane, State};
use crate::pics;
use crate::recent::Recent;
use crate::zip::Progress;
use smooth_core::files;
use smooth_kit::ui::{bytes, Tone};
use smooth_kit::{g, rect, Color, Look, Rect, Role, Spot, Ui};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

type U<'a, 'p> = Ui<'a, 'p, Act>;

fn look() -> std::rc::Rc<Look> {
    smooth_kit::win::kit().look()
}
fn get(key: &str) -> Option<std::rc::Rc<smooth_kit::Bitmap>> {
    smooth_kit::win::kit().pics.get(key)
}
/// Pixels for a picture of this size on this screen.
fn px(ui: &U, size: f32) -> u32 {
    (size * ui.p.scale).ceil() as u32
}

// ---- the parts of the window

pub fn draw(f: &Files, ui: &mut U) {
    f.crumbs.borrow_mut().clear();
    let lay = f.lay((ui.w, ui.h));
    tabs(f, ui);
    bar(f, ui);
    if lay.side.w > 0.0 {
        let total = f.side_items().last().map_or(0.0, |i| i.0 + i.1) + 8.0;
        ui.region(SIDE, lay.side, total as f64);
        ui.sizer(rect(lay.side.right() - 3.0, lay.side.y, 6.0, lay.side.h));
    }
    for (i, p) in f.tab().panes.iter().enumerate() {
        pane(f, ui, i, p, lay.panes[i], lay.lists[i]);
    }
    if let Some(r) = lay.peek {
        about(f, ui, r);
    }
    status(f, ui, lay.status);
}

fn tabs(f: &Files, ui: &mut U) {
    ui.handle(rect(0.0, 0.0, ui.w, TABS));
    let rects = f.tab_rects(ui.w);
    for (i, (t, r)) in f.tabs.iter().zip(&rects).enumerate() {
        let (on, p) = (i == f.tab, &t.panes[t.on]);
        if on {
            ui.p.fill(*r, 9.0, ui.c.raised);
        }
        if f.drop == Some(At::Tab(i)) {
            ui.p.stroke(r.inset(1.0, 1.0), 8.0, 1.5, ui.c.accent);
        }
        let col = if on { ui.c.text } else { ui.c.dim };
        let close = r.w > 80.0 && (on || r.w > 120.0);
        let mut a = r.inset(10.0, 0.0);
        ui.p.icon(if p.home() { g::HOME } else { g::FOLDER }, a.cut_left(16.0), 13.0, col);
        a.cut_left(7.0);
        if close {
            a.cut_right(18.0);
        }
        let title = p.title();
        ui.text(&title, a, 12.5, if on { 600 } else { 400 }, col);
        let s = ui.spot(*r, &title, 9.0, Act::Tab(i));
        s.role = Role::Radio(on);
        s.tip = Some(p.path.clone()).filter(|p| !p.is_empty());
        if close {
            let c = rect(r.right() - 27.0, r.cy() - 11.0, 22.0, 22.0);
            ui.p.icon(g::CLOSE, c, 9.0, ui.c.faint);
            ui.spot(c, "Close the tab", 7.0, Act::CloseTab(i));
        }
    }
    let x = rects.last().map_or(8.0, |r| r.right() + 4.0);
    ui.icon_button(rect(x, 8.0, 30.0, 30.0), g::ADD, "New tab", false, Act::NewTab);
    ui.window_buttons(4.0, Act::Min, Act::Max, Act::Close);
}

/// Where the path and the filter are in the bar.
fn bar_rects(w: f32) -> (Rect, Rect) {
    let mut a = rect(8.0, TABS + 5.0, w - 16.0, 34.0);
    a.cut_left(3.0 * 34.0 + 6.0);
    a.cut_right(5.0 * 34.0 + 6.0);
    let filter = a.cut_right((w * 0.24).clamp(130.0, 280.0));
    a.cut_right(8.0);
    (a, filter)
}
fn bar(f: &Files, ui: &mut U) {
    let p = f.pane();
    let mut a = rect(8.0, TABS + 6.0, ui.w - 16.0, 32.0);
    for (glyph, label, act, on) in [(g::BACK, "Back", Act::Back, !p.back.is_empty()), (g::FORWARD, "Forward", Act::Forth, !p.forth.is_empty()), (g::UP, "Up", Act::Up, !p.home())] {
        let r = a.cut_left(34.0).inset(1.0, 0.0);
        if on {
            ui.icon_button(r, glyph, label, false, act);
        } else {
            ui.icon_off(r, glyph);
        }
    }
    let (split, preview) = (f.tab().panes.len() == 2, keep(|k| k.preview));
    for (glyph, label, act, on) in [
        (g::MORE, "More", Act::More, false),
        (g::PANE, "Preview (Ctrl+P)", Act::Preview, preview),
        (g::SPLIT, "Two folders side by side (Ctrl+E)", Act::Split, split),
        if p.view.grid { (g::LIST, "Show as a list (Ctrl+1)", Act::View(false), false) } else { (g::GRID, "Show as pictures (Ctrl+2)", Act::View(true), false) },
        (g::ADD, "New", Act::New, false),
    ] {
        let r = a.cut_right(34.0).inset(1.0, 0.0);
        if p.home() && matches!(act, Act::Preview | Act::View(_)) {
            ui.icon_off(r, glyph);
        } else {
            ui.icon_button(r, glyph, label, on, act);
        }
    }
    let (path, filter) = bar_rects(ui.w);
    ui.p.fill(path, 10.0, ui.c.well);
    let hit = ui.spot(path, "Path", 10.0, Act::EditPath);
    hit.glow = None;
    crumbs(f, ui, path);
    if p.home() {
        ui.p.fill(filter, 10.0, ui.c.well);
        ui.p.icon(g::SEARCH, rect(filter.x + 11.0, filter.y, 16.0, filter.h), 13.0, ui.c.faint);
        ui.text("Go to a folder", rect(filter.x + 35.0, filter.y, filter.w - 40.0, filter.h), 13.0, 400, ui.c.faint);
        ui.spot(filter, "Go to a folder", 10.0, Act::EditPath);
        return;
    }
    let room = if p.filter.is_empty() { 0.0 } else { 26.0 };
    let on = ui.io.focus == Some(FILTER);
    ui.p.fill(filter, 10.0, if on || !p.filter.is_empty() { ui.c.raised } else { ui.c.well });
    if on {
        ui.p.stroke(filter, 10.0, 1.5, ui.c.accent.alpha(0.8));
    }
    ui.p.icon(g::SEARCH, rect(filter.x + 11.0, filter.y, 16.0, filter.h), 13.0, ui.c.dim);
    let deep = rect(filter.right() - 32.0, filter.y + 4.0, 27.0, filter.h - 8.0);
    let text = rect(filter.x + 35.0, filter.y, filter.w - 35.0 - 36.0 - room, filter.h);
    ui.edit(text, rect(filter.x, filter.y, filter.w - 36.0 - room, filter.h), FILTER, if p.deep { "Search in here" } else { "Filter" }, 13.0);
    if room > 0.0 {
        let c = rect(deep.x - 26.0, deep.y, 24.0, deep.h);
        ui.p.icon(g::CLOSE, c, 9.0, ui.c.dim);
        ui.spot(c, "Clear", 7.0, Act::ClearFilter);
    }
    if p.deep {
        ui.p.fill(deep, 7.0, ui.c.accent);
    }
    ui.p.icon(g::FOLDER, deep, 13.0, if p.deep { ui.c.on_accent } else { ui.c.dim });
    ui.spot(deep, "In all folders below", 7.0, Act::Deep).tip = Some("In all folders below (Ctrl+Shift+F)".into());
}
fn crumbs(f: &Files, ui: &mut U, r: Rect) {
    let all = files::crumbs(&f.pane().path);
    let mut x = r.x + 4.0;
    let h = rect(x, r.y + 3.0, 32.0, r.h - 6.0);
    ui.p.icon(g::HOME, h, 14.0, ui.c.dim);
    ui.spot(h, "Home", 8.0, Act::Go(String::new())).tip = Some("Home".into());
    x += 32.0;
    if f.pane().home() {
        return ui.text("Home", rect(x + 6.0, r.y, 200.0, r.h), 13.0, 600, ui.c.text);
    }
    let last = all.len() - 1;
    let w: Vec<f32> = all.iter().enumerate().map(|(i, c)| ui.width(&c.0, 13.0, if i == last { 600 } else { 400 }).min(260.0) + 14.0).collect();
    // As many as fit, the last ones first. Room to click for typing stays free.
    let room = r.right() - x - 34.0;
    let mut from = last;
    let mut sum = w[last] + 18.0;
    while from > 0 && sum + w[from - 1] + 18.0 <= room - if from > 1 { 18.0 } else { 0.0 } {
        from -= 1;
        sum += w[from] + 18.0;
    }
    if from > 0 {
        ui.center("…", rect(x, r.y, 18.0, r.h), 13.0, 400, ui.c.faint);
        x += 18.0;
    }
    for i in from..=last {
        let (label, path) = &all[i];
        let c = rect(x, r.y + 5.0, 18.0, r.h - 10.0);
        ui.p.icon(g::RIGHT, c, 8.0, ui.c.faint);
        if i > 0 {
            ui.spot(c, "Folders next to this one", 6.0, Act::Beside(path.clone()));
        }
        x += 18.0;
        let c = rect(x, r.y + 3.0, w[i].min(room - 18.0).max(20.0), r.h - 6.0);
        if f.drop == Some(At::Crumb(f.crumbs.borrow().len())) {
            ui.p.stroke(c.inset(1.0, 1.0), 7.0, 1.5, ui.c.accent);
        }
        ui.center(label, c.inset(4.0, 0.0), 13.0, if i == last { 600 } else { 400 }, if i == last { ui.c.text } else { ui.c.dim });
        ui.spot(c, label, 8.0, if i == last { Act::EditPath } else { Act::Go(path.clone()) });
        f.crumbs.borrow_mut().push((c, path.clone()));
        x += c.w;
    }
}

/// The columns of a list: by what they sort, where they begin and how wide they are.
fn columns(w: f32, deep: bool) -> Vec<(Option<By>, &'static str, f32, f32)> {
    let w = w - 16.0;
    let mut v = vec![];
    let mut end = w - 10.0;
    let mut add = |by, label, each: f32| {
        end -= each;
        v.push((by, label, end + 8.0, each - 16.0));
    };
    if w >= 320.0 {
        add(Some(By::Size), "Size", 92.0);
    }
    if w >= 620.0 && !deep {
        add(Some(By::Kind), "Type", 150.0);
    }
    if w >= 440.0 {
        add(Some(By::Time), "Modified", 172.0);
    }
    if deep && w >= 560.0 {
        add(None, "Folder", (w * 0.28).max(150.0));
    }
    v.push((Some(By::Name), "Name", 44.0, end - 52.0));
    v
}
fn pane(f: &Files, ui: &mut U, i: usize, p: &Pane, r: Rect, list: Rect) {
    let two = f.tab().panes.len() == 2;
    let on = f.tab().on == i;
    if two {
        let h = rect(r.x + 8.0, r.y + 1.0, r.w - 16.0, 27.0);
        ui.text(&p.title(), h.inset(10.0, 0.0), 12.5, 600, if on { ui.c.text } else { ui.c.faint });
        ui.p.fill(rect(h.x + 10.0, h.bottom() - 1.0, h.w - 20.0, 1.5), 0.75, if on { ui.c.accent } else { ui.c.line });
    }
    if f.drop == Some(At::Pane(i)) {
        ui.p.fill(list.inset(4.0, 2.0), 10.0, ui.c.accent.alpha(0.08));
        ui.p.stroke(list.inset(4.0, 2.0), 10.0, 1.5, ui.c.accent.alpha(0.8));
    }
    if p.home() {
        return ui.region(PANE + i as u32, list, f.home_items(list.w).1);
    }
    if !p.view.grid {
        for (by, label, x, w) in columns(r.w, p.deep) {
            let c = rect(r.x + 8.0 + x, list.y - HEAD, w, HEAD - 2.0);
            let mine = by == Some(p.view.by);
            let col = if mine { ui.c.dim } else { ui.c.faint };
            if by == Some(By::Size) {
                ui.right(label, c, 12.0, if mine { 600 } else { 400 }, col);
            } else {
                ui.text(label, c, 12.0, if mine { 600 } else { 400 }, col);
            }
            if mine {
                let lw = ui.width(label, 12.0, 600);
                let ax = if by == Some(By::Size) { c.right() - lw - 16.0 } else { c.x + lw + 5.0 };
                ui.p.icon(if p.view.down { g::DOWN } else { g::UP }, rect(ax, c.y + 1.0, 10.0, c.h), 7.0, col);
            }
            if let Some(b) = by {
                ui.spot(c.inset(-8.0, 1.0), &format!("Sort by {}", label.to_lowercase()), 7.0, Act::By(i, b));
            }
        }
        ui.line(r.x + 16.0, list.y - 1.0, r.w - 32.0);
    }
    match &p.state {
        State::Loading(since) if p.rows.is_empty() => {
            if since.elapsed() > Duration::from_millis(280) {
                ui.empty(list, g::FOLDER, "Reading the folder…", "");
            }
        }
        State::Failed(e) => ui.empty(list, g::INFO, "This folder can't be opened", e),
        _ if p.rows.is_empty() => {
            if p.searching {
                ui.empty(list, g::SEARCH, "Searching…", "");
            } else if !p.filter.trim().is_empty() {
                ui.empty(list, g::SEARCH, "Nothing found", if p.deep { "No name in this folder or below fits." } else { "Ctrl+Shift+F also looks in the folders below." });
            } else {
                let hidden = p.all.len();
                let sub = if hidden > 0 { format!("{hidden} hidden, Ctrl+H shows them") } else { "Drop files here, or press Ctrl+V".into() };
                ui.empty(list, g::FOLDER, "This folder is empty", &sub);
            }
        }
        _ => {}
    }
    // Also when it is empty: a rubber band begins in it.
    let n = p.rows.len();
    ui.region(PANE + i as u32, list, Grid::new(p.view.grid, list.w).total(n).max(1.0));
}

// ---- what scrolls

pub fn body(f: &Files, id: u32, ui: &mut U, top: f64) {
    match id {
        SIDE => side(f, ui, top as f32),
        PEEK => lines(f, ui, top),
        OVER => match &f.over {
            Some(Over::Rename(b)) => plan(b, ui, top),
            _ => lines(f, ui, top),
        },
        _ => {
            let i = (id - PANE) as usize;
            let Some(p) = f.tab().panes.get(i) else { return };
            if p.home() {
                home(f, ui, top as f32);
            } else {
                rows(f, i, p, ui, top);
            }
        }
    }
}

fn side(f: &Files, ui: &mut U, top: f32) {
    let here = f.pane().path.trim_end_matches('\\').to_string();
    for (n, (y, h, it)) in f.side_items().into_iter().enumerate() {
        let r = rect(8.0, y - top, ui.w - 12.0, h - 2.0);
        if !ui.p.sees(r) {
            continue;
        }
        let into = f.drop == Some(At::Side(n)) || f.drop == Some(At::Pins) && matches!(it, SideItem::Head("Pinned"));
        if into {
            ui.p.stroke(r.inset(1.0, 1.0), 8.0, 1.5, ui.c.accent);
        }
        match it {
            SideItem::Head("") => ui.line(18.0, r.cy(), ui.w - 32.0),
            SideItem::Head(t) => ui.text(t, rect(r.x + 10.0, r.y + 6.0, r.w - 20.0, r.h - 6.0), 11.5, 600, ui.c.faint),
            SideItem::Place { path, label, glyph } => {
                let on = path.trim_end_matches('\\').eq_ignore_ascii_case(&here);
                if on {
                    ui.p.fill(r, 9.0, ui.c.raised);
                }
                ui.p.icon(glyph, rect(r.x + 9.0, r.y, 18.0, r.h), 14.5, if on { ui.c.accent } else { ui.c.dim });
                ui.text(&label, rect(r.x + 37.0, r.y, r.w - 44.0, r.h), 13.0, if on { 600 } else { 400 }, ui.c.text);
                ui.spot(r, &label, 9.0, Act::Go(path));
            }
            SideItem::Drive(d) => {
                let d = &f.drives[d];
                let on = d.path.trim_end_matches('\\').eq_ignore_ascii_case(&here);
                if on {
                    ui.p.fill(r, 9.0, ui.c.raised);
                }
                ui.p.icon(drive_glyph(d), rect(r.x + 9.0, r.y, 18.0, r.h - 8.0), 14.5, if on { ui.c.accent } else { ui.c.dim });
                ui.text(&d.name, rect(r.x + 37.0, r.y + 2.0, r.w - 44.0, r.h - 12.0), 13.0, if on { 600 } else { 400 }, ui.c.text);
                if d.total > 0 {
                    gauge(ui, d, rect(r.x + 37.0, r.bottom() - 9.0, r.w - 48.0, 3.0));
                }
                ui.spot(r, &d.name, 9.0, Act::Go(d.path.clone()));
            }
        }
    }
}
fn drive_glyph(d: &Drive) -> char {
    match d.kind {
        DriveKind::Fixed => g::DRIVE,
        DriveKind::Removable => g::USB,
        DriveKind::Network => g::NETWORK,
        DriveKind::Disc => g::MUSIC,
    }
}
fn gauge(ui: &U, d: &Drive, r: Rect) {
    let part = 1.0 - d.free as f32 / d.total.max(1) as f32;
    ui.p.fill(r, r.h / 2.0, ui.c.track);
    let col = if part > 0.92 { ui.c.bad } else { ui.c.accent };
    ui.p.fill(rect(r.x, r.y, (r.w * part).max(r.h), r.h), r.h / 2.0, col);
}

fn home(f: &Files, ui: &mut U, top: f32) {
    let size = px(ui, 28.0);
    let mut n = 0;
    for (r, it) in f.home_items(ui.w).0 {
        let r = r.offset(0.0, -top);
        let at = n;
        if it.live() {
            n += 1;
        }
        if !ui.p.sees(r) {
            continue;
        }
        if let HomeItem::Head(t) = it {
            ui.text(t, rect(r.x + 2.0, r.y + 6.0, r.w, r.h - 6.0), 14.0, 600, ui.c.text);
            continue;
        }
        if let HomeItem::Hint(t) = it {
            ui.text(t, rect(r.x + 2.0, r.y, r.w, 18.0), 12.5, 400, ui.c.dim);
            continue;
        }
        ui.p.fill(r, 12.0, ui.c.card);
        if f.home_at == Some(at) {
            ui.p.stroke(r.inset(0.75, 0.75), 11.5, 1.5, ui.c.accent);
        }
        let icon = rect(r.x + 12.0, r.cy() - 14.0, 28.0, 28.0);
        let text = rect(r.x + 52.0, r.y, r.w - 62.0, r.h);
        let two = |ui: &U, a: &str, b: &str, y: f32| {
            ui.text(a, rect(text.x, y, text.w, 18.0), 13.0, 600, ui.c.text);
            ui.text(b, rect(text.x, y + 17.0, text.w, 16.0), 11.5, 400, ui.c.dim);
        };
        match it {
            HomeItem::Drive(i) => {
                let d = &f.drives[i];
                ui.p.icon(drive_glyph(d), icon, 22.0, ui.c.dim);
                if d.total > 0 {
                    two(ui, &d.name, &format!("{} free of {}", bytes(d.free), bytes(d.total)), r.y + 12.0);
                    gauge(ui, d, rect(text.x, r.bottom() - 17.0, text.w - 6.0, 5.0));
                } else {
                    two(ui, &d.name, "", r.cy() - 10.0);
                }
                ui.spot(r, &d.name, 12.0, Act::Go(d.path.clone()));
            }
            HomeItem::Folder(p) => {
                ui.picture(&get(&pics::icon(&p, "", true, size)), icon, g::FOLDER);
                let name = Some(files::name(&p)).filter(|n| !n.is_empty()).unwrap_or(&p);
                two(ui, name, files::parent(&p).unwrap_or("Drive"), r.cy() - 17.0);
                ui.spot(r, name, 12.0, Act::Go(p.clone())).tip = Some(p.clone());
            }
            HomeItem::File(Recent { path: p, at }) => {
                let name = files::name(&p);
                let e = files::split(files::name(&p)).1.to_string();
                let pic = pics::shows(&e).then(|| get(&pics::preview(&p, 0, size))).flatten().or_else(|| get(&pics::icon(&p, &e, false, size)));
                ui.picture(&pic, icon, g::FILE);
                let dir = files::parent(&p).unwrap_or("");
                let place = Some(files::name(dir)).filter(|n| !n.is_empty()).unwrap_or(dir);
                two(ui, name, &format!("{} · {place}", pane::when(smooth_platform::util::to_local(at), f.now, look().h24)), r.cy() - 17.0);
                ui.spot(r, name, 12.0, Act::File(p.clone())).tip = Some(p.clone());
            }
            HomeItem::Head(_) | HomeItem::Hint(_) => {}
        }
    }
    if n == 0 {
        ui.empty(rect(0.0, -top, ui.w, 300.0), g::HOME, "Looking around…", "");
    }
}

fn rows(f: &Files, side: usize, p: &Pane, ui: &mut U, top: f64) {
    let gr = Grid::new(p.view.grid, ui.w);
    let seen = ui.seen();
    let on = f.tab().on == side;
    let sizes = keep(|k| k.sizes);
    let h24 = look().h24;
    let cols = columns(ui.w, p.deep);
    let renaming = f.rename.as_ref().filter(|r| r.0 == p.id).map(|r| r.1.as_str());
    for i in gr.between(top + seen.y as f64, top + seen.bottom() as f64, p.rows.len()) {
        let r = gr.rect(i, top);
        let Some(e) = p.entry(i).filter(|_| ui.p.sees(r)) else { continue };
        let path = p.path_of(e);
        let marked = p.is_marked(i);
        let dim = if e.hidden || f.cut.contains(&path) { 0.5 } else { 1.0 };
        let q = if p.view.grid { 12.0 } else { 8.0 };
        let a = if p.view.grid { r.inset(3.0, 3.0) } else { r.inset(0.0, 1.0) };
        if marked {
            ui.p.fill(a, q, ui.c.accent.alpha(if on { 0.26 } else { 0.14 }));
        }
        if f.drop == Some(At::Row(side, i)) {
            ui.p.fill(a, q, ui.c.accent.alpha(0.12));
            ui.p.stroke(a.inset(0.75, 0.75), q, 1.5, ui.c.accent);
        } else if on && p.at == Some(i) && !marked {
            ui.p.stroke(a.inset(0.75, 0.75), q, 1.0, ui.c.faint);
        }
        let name = renaming.is_some_and(|n| n == path);
        ui.spot(a, &e.name, q, Act::Row(side, i));
        if p.view.grid {
            cell(ui, e, &path, a, dim, name);
        } else {
            line(f, ui, p, e, &path, a, dim, name, &cols, sizes, h24);
        }
    }
    if let Some(b) = f.band.as_ref().filter(|b| b.side == side && b.a != b.b) {
        let (x, y) = (b.a.0.min(b.b.0), b.a.1.min(b.b.1));
        let r = rect(x, (y - top) as f32, (b.a.0 - b.b.0).abs(), (b.a.1 - b.b.1).abs() as f32);
        ui.p.fill(r, 3.0, ui.c.accent.alpha(0.12));
        ui.p.stroke(r, 3.0, 1.0, ui.c.accent.alpha(0.7));
    }
}
fn picture(ui: &U, e: &Entry, path: &str, r: Rect, dim: f32, see: bool) {
    let size = px(ui, r.h);
    // What the file shows, else the sign of its kind.
    let shown = (see && !e.dir && e.size > 0 && pics::shows(e.ending())).then(|| get(&pics::preview(path, e.time, size))).flatten();
    match shown.or_else(|| get(&pics::icon(path, e.ending(), e.dir, size))) {
        Some(b) => ui.p.image_fit(&b, r, dim),
        None => ui.p.icon(if e.dir { g::FOLDER } else { g::FILE }, r, r.h * 0.72, ui.c.faint),
    }
}
#[allow(clippy::too_many_arguments)]
fn line(f: &Files, ui: &mut U, p: &Pane, e: &Entry, path: &str, r: Rect, dim: f32, name: bool, cols: &[(Option<By>, &str, f32, f32)], sizes: bool, h24: bool) {
    picture(ui, e, path, rect(r.x + 11.0, r.cy() - 10.0, 20.0, 20.0), dim, false);
    for (by, _, x, w) in cols {
        let c = rect(r.x + x, r.y, *w, r.h);
        let col = ui.c.dim.alpha(ui.c.dim.a * dim);
        match by {
            Some(By::Name) if name => {
                let b = rect(c.x - 7.0, r.y + 1.0, (c.w + 7.0).min(460.0), r.h - 2.0);
                ui.p.fill(b, 6.0, ui.c.solid);
                ui.p.stroke(b, 6.0, 1.5, ui.c.accent);
                ui.edit(b.inset(7.0, 0.0), b, NAME, "Name", 13.0);
            }
            Some(By::Name) => {
                ui.text(&e.name, c, 13.0, 400, ui.c.text.alpha(ui.c.text.a * dim));
                if e.link {
                    let w = ui.width(&e.name, 13.0, 400);
                    if w + 20.0 < c.w {
                        ui.p.icon(g::LINK, rect(c.x + w + 6.0, c.y, 12.0, c.h), 10.0, ui.c.faint);
                    }
                }
            }
            Some(By::Time) => ui.text(&pane::when(smooth_platform::util::to_local(e.secs()), f.now, h24), c, 12.5, 400, col),
            Some(By::Kind) => ui.text(&disk::kind(e.ending(), e.dir, &mut f.kinds.borrow_mut()), c, 12.5, 400, col),
            Some(By::Size) => {
                let s = match (e.dir, p.sizes.get(&e.name)) {
                    (false, _) => bytes(e.size),
                    (true, Some(n)) if sizes => bytes(*n),
                    (true, _) if sizes && !e.link && !p.deep => "…".into(),
                    _ => String::new(),
                };
                ui.right(&s, c, 12.5, 400, col);
            }
            None => ui.text(e.sub.as_deref().filter(|s| !s.is_empty()).unwrap_or("Here"), c, 12.5, 400, col),
        }
    }
}
fn cell(ui: &mut U, e: &Entry, path: &str, r: Rect, dim: f32, name: bool) {
    picture(ui, e, path, rect(r.x + 10.0, r.y + 9.0, r.w - 20.0, 76.0), dim, true);
    let t = rect(r.x + 7.0, r.y + 90.0, r.w - 14.0, 34.0);
    if name {
        let b = rect(r.x + 1.0, t.y, r.w - 2.0, 26.0);
        ui.p.fill(b, 6.0, ui.c.solid);
        ui.p.stroke(b, 6.0, 1.5, ui.c.accent);
        ui.edit(b.inset(6.0, 0.0), b, NAME, "Name", 12.5);
        return;
    }
    let col = ui.c.text.alpha(ui.c.text.a * dim);
    // Two lines, the second one with as much as fits.
    let (a, b) = halves(&e.name, |s| ui.width(s, 12.0, 400) <= t.w);
    ui.center(a, rect(t.x, t.y, t.w, 16.0), 12.0, 400, col);
    if !b.is_empty() {
        ui.center(b, rect(t.x, t.y + 16.0, t.w, 16.0), 12.0, 400, col);
    }
}
/// Break a name in two where it is best.
fn halves(s: &str, fits: impl Fn(&str) -> bool) -> (&str, &str) {
    if fits(s) {
        return (s, "");
    }
    let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).skip(1).collect();
    let n = ends.partition_point(|i| fits(&s[..*i]));
    let cut = ends.get(n.saturating_sub(1)).copied().unwrap_or(s.len());
    // Rather after a space or a dash, unless that leaves the line nearly empty.
    let nice = s[..cut].rfind([' ', '-', '_', '.']).map(|i| i + 1).filter(|i| *i * 2 > cut);
    let cut = nice.unwrap_or(cut);
    (s[..cut].trim_end(), s[cut..].trim_start())
}

// ---- about what is chosen

fn about(f: &Files, ui: &mut U, r: Rect) {
    let a = r.inset(6.0, 4.0);
    ui.card(a);
    let mut a = a.inset(16.0, 14.0);
    let p = f.pane();
    let v = p.chosen();
    let Some(e) = v.first() else {
        let sub = if p.rows.len() == 1 { "1 item".to_string() } else { format!("{} items", pane::thousands(p.rows.len() as u64)) };
        return ui.empty(a, g::EYE, "Nothing selected", &sub);
    };
    if v.len() > 1 {
        let (n, size, open) = p.sum();
        let sub = if open { format!("{} and folders", bytes(size)) } else { bytes(size) };
        return ui.empty(a, g::COPY, &format!("{} items", pane::thousands(n as u64)), &sub);
    }
    let path = p.path_of(e);
    let pic = a.cut_top((a.w * 0.72).min(a.h * 0.42));
    let shown = !e.dir && pics::shows(e.ending());
    if shown {
        picture(ui, e, &path, pic, 1.0, true);
        ui.spot(pic, "Look closer", 10.0, Act::Look).tip = Some("Look closer (Space)".into());
    } else {
        picture(ui, e, &path, pic.center(88.0, 88.0), 1.0, false);
    }
    a.cut_top(12.0);
    let h = ui.p.height(&e.name, 14.0, 600, a.w).min(56.0);
    let t = a.cut_top(h + 2.0);
    ui.p.text(&e.name, t, smooth_kit::TextStyle { size: 14.0, weight: 600, align: smooth_kit::Align::Left, color: ui.c.text, wrap: true });
    let kind = disk::kind(e.ending(), e.dir, &mut f.kinds.borrow_mut());
    let here = f.peek.path == path;
    let size = match (e.dir, &f.peek.inside) {
        (false, _) => bytes(e.size),
        (true, Some((n, ..))) if here => bytes(*n),
        _ => String::new(),
    };
    let sub = if size.is_empty() { kind } else { format!("{kind} · {size}") };
    ui.text(&sub, a.cut_top(20.0), 12.5, 400, ui.c.dim);
    a.cut_top(8.0);
    let mut facts = vec![("Modified", pane::when(smooth_platform::util::to_local(e.secs()), f.now, look().h24))];
    if here {
        if let Some((_, n, d)) = f.peek.inside {
            facts.push(("Holds", inside(n, d)));
        }
        facts.extend(f.peek.facts.iter().cloned());
    }
    for (k, t) in facts {
        if a.h < 60.0 {
            break;
        }
        let l = a.cut_top(20.0);
        ui.text(k, rect(l.x, l.y, 76.0, l.h), 12.0, 400, ui.c.faint);
        ui.text(&t, rect(l.x + 78.0, l.y, l.w - 78.0, l.h), 12.0, 400, ui.c.text);
    }
    if let Some(lines) = f.peek.lines.as_ref().filter(|l| here && !l.is_empty() && a.h > 90.0) {
        a.cut_top(8.0);
        let mut b = a;
        let buttons = b.cut_bottom(38.0);
        ui.p.fill(b, 8.0, ui.c.well);
        ui.region(PEEK, b, lines.len() as f64 * LINE + 12.0);
        a = buttons;
    }
    let mut row = a.cut_bottom(30.0);
    let w = (row.w - 8.0) / 2.0;
    let (l, r) = (row.cut_left(w), row.cut_right(w));
    ui.button(l, None, "Open", Tone::Normal, Act::Open);
    ui.button(r, None, "Properties", Tone::Quiet, Act::Props(vec![path]));
}
fn inside(files: u64, folders: u64) -> String {
    let n = |n: u64, one: &str| if n == 1 { format!("1 {one}") } else { format!("{} {one}s", pane::thousands(n)) };
    if folders == 0 {
        n(files, "file")
    } else {
        format!("{}, {}", n(files, "file"), n(folders, "folder"))
    }
}
const LINE: f64 = 16.0;
fn lines(f: &Files, ui: &mut U, top: f64) {
    let Some(v) = &f.peek.lines else { return };
    let seen = ui.seen();
    let from = ((top + seen.y as f64 - 6.0) / LINE).max(0.0) as usize;
    for (i, s) in v.iter().enumerate().skip(from) {
        let y = (6.0 + i as f64 * LINE - top) as f32;
        if y > seen.bottom() {
            break;
        }
        ui.p.sample("Consolas", s, rect(10.0, y, ui.w - 20.0, LINE as f32), Ui::<Act>::style(11.5, 400, ui.c.text, smooth_kit::Align::Left));
    }
}

fn status(f: &Files, ui: &mut U, r: Rect) {
    let mut a = r.inset(18.0, 0.0);
    a.cut_bottom(4.0);
    let p = f.pane();
    if !p.home() {
        if let Some((free, _)) = f.rooms.get(&p.id) {
            let s = format!("{} free", bytes(*free));
            let w = ui.width(&s, 12.0, 400) + 4.0;
            ui.right(&s, a.cut_right(w), 12.0, 400, ui.c.faint);
            a.cut_right(14.0);
        }
        let n = pane::thousands(p.rows.len() as u64);
        let (c, size, open) = p.sum();
        let count = |n: &str| if n == "1" { "1 item".to_string() } else { format!("{n} items") };
        let mut s = match (p.searching, p.deep && !p.filter.is_empty()) {
            (true, _) => format!("{n} found so far"),
            (_, true) if p.rows.len() >= disk::MOST => format!("The first {n} found"),
            (_, true) => format!("{n} found"),
            _ if !p.filter.is_empty() => format!("{n} of {}", count(&pane::thousands(p.all.iter().filter(|e| p.hidden || !e.hidden).count() as u64))),
            _ => count(&n),
        };
        if c > 0 {
            s += &format!("   ·   {} selected", pane::thousands(c as u64));
            if size > 0 || !open {
                s += &format!(", {}", bytes(size));
            }
        }
        let w = (ui.width(&s, 12.0, 400) + 4.0).min(a.w * 0.6);
        ui.text(&s, a.cut_left(w), 12.0, 400, ui.c.dim);
        a.cut_left(18.0);
    }
    if a.w < 120.0 {
        return;
    }
    if let Some(w) = f.works.iter().find(|w| w.since.elapsed() > Duration::from_millis(230)) {
        let stop = a.cut_right(24.0);
        ui.p.icon(g::CLOSE, stop, 9.0, ui.c.dim);
        ui.spot(stop.inset(0.0, 2.0), "Stop", 7.0, Act::Stop(w.id)).tip = Some("Stop".into());
        let part = progress(&w.progress);
        if let Some(part) = part {
            let mut t = a.cut_right((a.w * 0.4).min(160.0));
            t.cut_right(8.0);
            let t = rect(t.x, t.cy() - 2.0, t.w, 4.0);
            ui.p.fill(t, 2.0, ui.c.track);
            ui.p.fill(rect(t.x, t.y, (t.w * part).max(4.0), 4.0), 2.0, ui.c.accent);
            a.cut_right(10.0);
        }
        let more = if f.works.len() > 1 { format!(" and {} more", f.works.len() - 1) } else { String::new() };
        ui.right(&format!("{}{more}…", w.label), a, 12.0, 400, ui.c.dim);
    } else if let Some(n) = &f.note {
        let w = ui.width(&n.text, 12.0, 600);
        let undo = if n.undo { 58.0 } else { 0.0 };
        let mut b = a.cut_right((w + 58.0 + undo).min(a.w));
        ui.p.fill(b.inset(0.0, 1.0), 9.0, if n.bad { ui.c.bad.alpha(0.18) } else { ui.c.raised });
        let c = b.cut_right(26.0);
        ui.p.icon(g::CLOSE, c, 9.0, ui.c.dim);
        ui.spot(c.inset(2.0, 3.0), "Dismiss", 7.0, Act::Dismiss);
        if n.undo {
            let u = b.cut_right(undo).inset(2.0, 4.0);
            ui.center("Undo", u, 12.0, 600, ui.c.accent);
            ui.spot(u, "Undo", 7.0, Act::Undo);
        }
        b.cut_left(8.0);
        ui.p.icon(
            if n.undo { g::CHECK } else { g::INFO },
            b.cut_left(14.0),
            11.0,
            if n.bad {
                ui.c.bad
            } else if n.undo {
                ui.c.good
            } else {
                ui.c.dim
            },
        );
        b.cut_left(6.0);
        ui.text(&n.text, b, 12.0, 600, ui.c.text);
    }
}
fn progress(p: &Progress) -> Option<f32> {
    (p.total.load(Relaxed) > 0).then(|| p.part())
}

// ---- what lies above

/// Everything behind it steps back; a click there means never mind.
fn scrim(ui: &mut U, w: f32, h: f32) -> Rect {
    let all = ui.area();
    ui.p.fill(all, 0.0, Color::BLACK.alpha(if ui.c.dark { 0.5 } else { 0.28 }));
    ui.spot(all, "Close", 0.0, Act::Shut).glow = None;
    let r = all.center(w.min(all.w - 40.0), h.min(all.h - 40.0));
    ui.p.fill(r, 16.0, ui.c.solid);
    ui.p.fill(r, 16.0, ui.c.card);
    ui.p.stroke(r, 16.0, 1.0, ui.c.line);
    ui.out.spots.push(Spot { r, act: None, label: String::new(), role: Role::Button, glow: None, tip: None });
    r
}
pub fn over(f: &Files, ui: &mut U) {
    match &f.over {
        Some(Over::Path) => path(f, ui),
        Some(Over::Rename(b)) => rename(b, ui),
        Some(Over::Look) => look_closer(f, ui),
        Some(Over::Keys) => keys(ui),
        Some(Over::Sure { title, text, label, act: _ }) => {
            let r = scrim(ui, 440.0, 176.0);
            let mut a = r.inset(24.0, 20.0);
            ui.text(title, a.cut_top(24.0), 16.0, 600, ui.c.text);
            a.cut_top(8.0);
            ui.para(text, a, 13.0, ui.c.dim);
            let mut b = a.cut_bottom(34.0);
            let w = ui.button_width(false, label);
            let t = if label.starts_with("Delete") { Tone::Danger } else { Tone::Primary };
            ui.button(b.cut_right(w), None, label, t, Act::Do);
            b.cut_right(8.0);
            let w = ui.button_width(false, "Cancel");
            ui.button(b.cut_right(w), None, "Cancel", Tone::Normal, Act::Shut);
        }
        None => {}
    }
}
fn path(f: &Files, ui: &mut U) {
    let (r, _) = bar_rects(ui.w);
    ui.p.fill(r, 10.0, ui.c.solid);
    ui.p.fill(r, 10.0, ui.c.raised);
    ui.p.stroke(r, 10.0, 1.5, ui.c.accent);
    ui.p.icon(g::FOLDER, rect(r.x + 10.0, r.y, 16.0, r.h), 13.0, ui.c.dim);
    ui.edit(rect(r.x + 34.0, r.y, r.w - 44.0, r.h), r, PATH, "Type a folder, or a part of its name", 13.0);
    if f.offers.is_empty() {
        return;
    }
    let l = rect(r.x, r.bottom() + 6.0, r.w.max(300.0), f.offers.len() as f32 * 40.0 + 12.0);
    ui.p.fill(l, 12.0, ui.c.solid);
    ui.p.fill(l, 12.0, ui.c.card);
    ui.p.stroke(l, 12.0, 1.0, ui.c.line);
    let size = px(ui, 20.0);
    for (i, p) in f.offers.iter().enumerate() {
        let c = rect(l.x + 6.0, l.y + 6.0 + i as f32 * 40.0, l.w - 12.0, 38.0);
        if f.offer == Some(i) {
            ui.p.fill(c, 8.0, ui.c.raised);
        }
        ui.picture(&get(&pics::icon(p, "", true, size)), rect(c.x + 10.0, c.cy() - 10.0, 20.0, 20.0), g::FOLDER);
        let name = Some(files::name(p)).filter(|n| !n.is_empty()).unwrap_or(p);
        let t = rect(c.x + 42.0, c.y, c.w - 52.0, c.h);
        ui.text(name, rect(t.x, t.y + 3.0, t.w, 17.0), 13.0, 600, ui.c.text);
        ui.text(files::parent(p).unwrap_or("Drive"), rect(t.x, t.y + 19.0, t.w, 15.0), 11.5, 400, ui.c.dim);
        ui.spot(c, name, 8.0, Act::Suggest(i));
    }
}
fn rename(b: &Batch, ui: &mut U) {
    let r = scrim(ui, 640.0, 540.0);
    let mut a = r.inset(24.0, 20.0);
    ui.text(&format!("Rename {} items", b.of.len()), a.cut_top(24.0), 16.0, 600, ui.c.text);
    a.cut_top(12.0);
    let label = |ui: &U, s: &str, r: Rect| ui.text(s, rect(r.x + 2.0, r.y, r.w, 18.0), 12.0, 400, ui.c.dim);
    let row = a.cut_top(54.0).columns(2, 12.0);
    label(ui, "Find", row[0]);
    label(ui, "Replace with", row[1]);
    ui.field(rect(row[0].x, row[0].y + 20.0, row[0].w, 34.0), FIND, "Any text in the names", None);
    ui.field(rect(row[1].x, row[1].y + 20.0, row[1].w, 34.0), WITH, "Nothing", None);
    a.cut_top(10.0);
    let row = a.cut_top(54.0).columns(2, 12.0);
    label(ui, "New name:  * is the old one, # a number, ### 001", row[0]);
    label(ui, "Count from", row[1]);
    ui.field(rect(row[0].x, row[0].y + 20.0, row[0].w, 34.0), FORM, "*", None);
    ui.field(rect(row[1].x, row[1].y + 20.0, 110.0, 34.0), FIRST, "1", None);
    a.cut_top(14.0);
    let mut foot = a.cut_bottom(34.0);
    a.cut_bottom(14.0);
    ui.p.fill(a, 10.0, ui.c.well);
    ui.region(OVER, a, b.of.len() as f64 * 28.0 + 8.0);
    let bad = b.bad.iter().flatten().count();
    let new = b.of.iter().zip(&b.new).filter(|(o, n)| o.1 != **n).count();
    if bad == 0 && new > 0 {
        let s = format!("Rename {new}");
        let w = ui.button_width(false, &s);
        ui.button(foot.cut_right(w), None, &s, Tone::Primary, Act::Do);
    } else {
        let c = foot.cut_right(92.0);
        ui.p.fill(c, 11.0, ui.c.track);
        ui.center("Rename", c, 13.0, 600, ui.c.faint);
    }
    foot.cut_right(8.0);
    ui.button(foot.cut_right(80.0), None, "Cancel", Tone::Normal, Act::Shut);
    let s = if bad > 0 {
        format!("{bad} can't be used")
    } else if new == 0 {
        "Nothing changes yet".into()
    } else {
        String::new()
    };
    ui.text(&s, foot, 12.5, 400, if bad > 0 { ui.c.bad } else { ui.c.faint });
}
fn plan(b: &Batch, ui: &mut U, top: f64) {
    for (i, ((_, old, _), new)) in b.of.iter().zip(&b.new).enumerate() {
        let r = rect(12.0, (4.0 + i as f64 * 28.0 - top) as f32, ui.w - 24.0, 28.0);
        if !ui.p.sees(r) {
            continue;
        }
        let half = (r.w - 30.0) / 2.0;
        ui.text(old, rect(r.x, r.y, half, r.h), 12.5, 400, ui.c.dim);
        ui.p.icon(g::FORWARD, rect(r.x + half + 5.0, r.y, 20.0, r.h), 10.0, ui.c.faint);
        let to = rect(r.x + half + 30.0, r.y, half, r.h);
        match b.bad.get(i).copied().flatten() {
            Some(why) => ui.text(&format!("{new}  –  {why}"), to, 12.5, 600, ui.c.bad),
            None => ui.text(new, to, 12.5, if new == old { 400 } else { 600 }, if new == old { ui.c.faint } else { ui.c.text }),
        }
    }
}
fn look_closer(f: &Files, ui: &mut U) {
    let r = scrim(ui, ui.w - 90.0, ui.h - 70.0);
    let p = f.pane();
    let v = p.chosen();
    let Some(e) = v.first() else { return };
    let path = p.path_of(e);
    let mut a = r.inset(16.0, 12.0);
    let mut head = a.cut_top(34.0);
    let c = head.cut_right(32.0);
    ui.icon_button(c, g::CLOSE, "Close (Space)", false, Act::Shut);
    let o = head.cut_right(86.0).inset(4.0, 1.0);
    ui.button(o, None, "Open", Tone::Normal, Act::Open);
    ui.text(&e.name, rect(head.x + 4.0, head.y, head.w - 8.0, head.h), 14.0, 600, ui.c.text);
    a.cut_top(8.0);
    if f.peek.path == path && f.peek.lines.is_some() {
        ui.p.fill(a, 10.0, ui.c.well);
        return ui.region(OVER, a, f.peek.lines.as_ref().map_or(0, Vec::len) as f64 * LINE + 12.0);
    }
    let foot = a.cut_bottom(24.0);
    let mut s = vec![disk::kind(e.ending(), e.dir, &mut f.kinds.borrow_mut())];
    if !e.dir {
        s.push(bytes(e.size));
    }
    if f.peek.path == path {
        s.extend(f.peek.facts.iter().map(|x| x.1.clone()));
        if let Some((n, files, folders)) = f.peek.inside {
            s.push(format!("{}   ·   {}", bytes(n), inside(files, folders)));
        }
    }
    ui.center(&s.join("   ·   "), foot, 12.5, 400, ui.c.dim);
    a.cut_bottom(8.0);
    if !e.dir && pics::shows(e.ending()) {
        // The small one until the large one is there.
        let size = (a.w.max(a.h) * ui.p.scale).min(2560.0) as u32;
        match get(&pics::preview(&path, e.time, size)) {
            Some(b) => ui.p.image_fit(&b, a, 1.0),
            None => picture(ui, e, &path, a, 0.7, false),
        }
    } else {
        picture(ui, e, &path, a.center(160.0, 160.0), 1.0, false);
    }
}
fn keys(ui: &mut U) {
    const ALL: [(&str, &str); 32] = [
        ("Just type", "Filter this folder"),
        ("Ctrl+Shift+F", "Search the folders below too"),
        ("Ctrl+L", "Type a path"),
        ("Enter", "Open"),
        ("Backspace", "Up"),
        ("Alt+← →", "Back, forward"),
        ("Space", "Look closer"),
        ("F2", "Rename, also many at once"),
        ("Del", "To the Recycle Bin"),
        ("Shift+Del", "Delete for good"),
        ("Ctrl+Z", "Undo"),
        ("Ctrl+C  X  V", "Copy, cut, paste"),
        ("Ctrl+Shift+C", "Copy the path"),
        ("Ctrl+Shift+N", "New folder"),
        ("Ctrl+A", "Select all"),
        ("Ctrl+I", "Select the others instead"),
        ("Ctrl+T", "New tab"),
        ("Ctrl+W", "Close the tab"),
        ("Ctrl+Shift+T", "Open the closed tab again"),
        ("Ctrl+Tab", "Next tab"),
        ("Ctrl+Enter", "Open in a new tab"),
        ("Ctrl+N", "New window"),
        ("Ctrl+E", "Two folders side by side"),
        ("Tab", "To the other folder"),
        ("Ctrl+1  2", "List, pictures"),
        ("Ctrl+P", "Preview on or off"),
        ("Ctrl+H", "Hidden files"),
        ("Ctrl+D", "Pin this folder"),
        ("Alt+Enter", "Properties"),
        ("F5", "Read again"),
        ("Shift+right click", "Menu of Windows"),
        ("F1", "This list"),
    ];
    let r = scrim(ui, 720.0, 510.0);
    let mut a = r.inset(24.0, 20.0);
    ui.text("Keyboard shortcuts", a.cut_top(24.0), 16.0, 600, ui.c.text);
    a.cut_top(12.0);
    let each = (a.h / 16.0).min(28.0);
    for (c, part) in a.columns(2, 24.0).into_iter().zip(ALL.chunks(16)) {
        for (i, (k, what)) in part.iter().enumerate() {
            let y = c.y + i as f32 * each;
            ui.text(k, rect(c.x, y, 120.0, each), 12.5, 600, ui.c.text);
            ui.text(what, rect(c.x + 124.0, y, c.w - 124.0, each), 12.5, 400, ui.c.dim);
        }
    }
}

/// Paint one of the states of the window into a picture.
pub fn render(args: &[String]) {
    use smooth_kit::{ui::Io, win, Kind};
    let (what, dir) = (args.first().map_or("", String::as_str), args.get(1).map_or("", String::as_str));
    let out = args.get(2).map_or("out.png", String::as_str);
    let chosen: Vec<&str> = args.iter().skip(3).map(String::as_str).collect();
    let mut f = Files::new(vec![dir.to_string()]);
    let mut io = Io { active: true, size: (1120.0, 720.0), ..Default::default() };
    f.set_up(what, &mut io);
    f.offline(&chosen);
    f.set_over(what, &mut io);
    let (w, h) = io.size;
    match win::picture(&f, &io, Kind::Main, w, h, 1.5) {
        Ok(p) => println!("{:?}", smooth_platform::image::save_png(std::path::Path::new(out), &p).map(|_| out)),
        Err(e) => println!("{e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_break_well() {
        let fits = |n: usize| move |s: &str| s.chars().count() <= n;
        assert_eq!(halves("short.txt", fits(12)), ("short.txt", ""));
        assert_eq!(halves("A rather long name.txt", fits(12)), ("A rather", "long name.txt"));
        assert_eq!(halves("aaaaaaaaaaaaaaaaaaaa", fits(12)), ("aaaaaaaaaaaa", "aaaaaaaa"));
        assert_eq!(halves("ä日本語日本語日本語", fits(4)), ("ä日本語", "日本語日本語"));
    }
    #[test]
    fn columns_never_overlap() {
        for w in [200.0, 340.0, 460.0, 640.0, 1400.0] {
            for deep in [false, true] {
                let mut v = columns(w, deep);
                v.sort_by(|a, b| a.2.total_cmp(&b.2));
                assert!(v.windows(2).all(|p| p[0].2 + p[0].3 <= p[1].2), "{w} {deep} {v:?}");
                assert!(v[0].0 == Some(By::Name) && v[0].3 > 100.0, "{w} {deep} {v:?}");
            }
        }
    }
}
