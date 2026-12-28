//! Start and search are one panel: typing turns the first into the second.
use super::programs;
use crate::state::*;
use crate::ui::*;
use smooth_core::folders::Folder;
use smooth_core::i18n::{plural, tr};
use smooth_core::{rect, Rect};
use smooth_platform::apps::App;

const PAD: f32 = 18.0;
/// The panel, on a screen that has room for it.
const WIDE: f32 = 854.0;
/// A tile is at least this wide, and this high.
const COL: f32 = 100.0;
const TILE: f32 = 92.0;
/// What is above the apps of an open folder.
const HEAD: f32 = 46.0;
/// A line of the list of everything.
pub const ENTRY: f32 = 42.0;
pub const ROWS: usize = 7;
const ROW: f32 = 50.0;
/// The card next to the results: its picture, names and button, and a line for everything else that can be done.
const CARD: f32 = 198.0;
const LINE: f32 = 34.0;

/// What is pinned in Start: the user's choice, or else the taskbar's pins.
pub fn pinned(st: &State) -> Vec<String> {
    match &st.cfg.bar.start_pins {
        Some(p) => p.clone(),
        None => st.pins().to_vec(),
    }
}
/// The apps listed below the pins.
fn listed(st: &State) -> &[App] {
    if st.cfg.search.all_apps {
        &st.apps
    } else {
        &[]
    }
}
/// The folders all apps are in, unless they are shown one by one.
fn folders(st: &State) -> &[Folder] {
    if st.foldered() {
        &st.folders
    } else {
        &[]
    }
}
fn open(st: &State) -> Option<&Folder> {
    let Some(Shelf::Folder(name)) = &st.shelf else { return None };
    folders(st).iter().find(|f| f.name == *name)
}
/// Tiles next to each other in a list this wide.
fn cols(w: f32) -> usize {
    ((w / COL) as usize).max(3)
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let wide = WIDE.min(ctx.w - 24.0);
    let cols = cols(wide - 2.0 * PAD);
    if st.searching() {
        let list = (st.results.len().min(ROWS) as f32 * ROW).max(CARD + 3.0 * LINE);
        // Enough for any of them, so that it stays as it is while going through the list.
        let list = st.results.iter().take(ROWS).map(|h| CARD + h.more.len() as f32 * LINE).fold(list, f32::max);
        return (wide, PAD + 48.0 + 12.0 + list + 12.0 + 20.0 + PAD);
    }
    let pins = pinned(st).len().div_ceil(cols).clamp(1, 3) as f32;
    let recent = recent(st).div_ceil(2) as f32;
    // Pins, recent files and the folders, or the beginning of all apps, so that it is clear there is more below.
    let apps = match folders(st).len().div_ceil(cols) {
        _ if listed(st).is_empty() => 0.0,
        n @ 1..=3 => 34.0 + n as f32 * TILE,
        _ => 34.0 + 2.4 * TILE,
    };
    let list = 30.0 + pins * TILE + if recent > 0.0 { 34.0 + recent * 48.0 } else { 0.0 } + apps;
    // Without folders and files the first page can be too low for a list.
    let list = if st.shelf == Some(Shelf::All) { list.max(programs::HIGH) } else { list };
    (wide, (PAD + 48.0 + 12.0 + list + 10.0 + 40.0 + PAD).min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let top = a.cut_top(48.0);
    let hint = if st.shelf == Some(Shelf::All) { tr("Search installed apps") } else { tr("Search apps, files and the web") };
    ui.field(top, Field::Search, hint, Some(g::SEARCH), 15.0);
    a.cut_top(12.0);
    if st.searching() {
        return results(ui, a);
    }
    let mut foot = a.cut_bottom(40.0);
    a.cut_bottom(10.0);
    let all = st.shelf == Some(Shelf::All);
    if all {
        programs::head(ui, &mut a);
        programs::nothing(ui, a);
    }
    ui.out.body = Some((a, if all { programs::length(st, a.w) } else { length(st, a.w) }));

    let me = foot.cut_left(260.0);
    let pic = rect(me.x, me.cy() - 15.0, 30.0, 30.0);
    ui.p.fill(pic, 15.0, c.accent);
    let name = if st.user.is_empty() { &st.cfg.general.name } else { &st.user };
    let initial: String = name.chars().next().unwrap_or('S').to_uppercase().collect();
    ui.center(&initial, pic, 13.5, 600, c.on_accent);
    ui.text(name, rect(pic.right() + 10.0, me.y, me.w - 40.0, me.h), 13.0, 600, c.text);
    ui.spot(me.inset(-4.0, 1.0), tr("Account settings"), 16.0, Act::Url("ms-settings:yourinfo".into()));
    for (gl, l, act) in [
        // Behind a menu, so that no single click turns the computer off.
        (g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power))),
        (g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
        (g::SETTINGS, tr("Windows settings"), Act::Url("ms-settings:".into())),
    ] {
        let b = foot.cut_right(40.0);
        ui.icon_button(b.center(36.0, 36.0), gl, l, act).tip = Some(l.into());
    }
}
/// How long the list is that `body` paints.
fn length(st: &State, w: f32) -> f32 {
    let rows = |n: usize| n.div_ceil(cols(w)) as f32 * TILE;
    if let Some(f) = open(st) {
        return HEAD + rows(f.apps.len());
    }
    let apps = if folders(st).is_empty() { listed(st).len() } else { folders(st).len() };
    30.0 + rows(pinned(st).len().max(1)) + if recent(st) > 0 { 34.0 + recent(st).div_ceil(2) as f32 * 48.0 } else { 0.0 } + if apps > 0 { 34.0 + rows(apps) } else { 0.0 }
}
fn recent(st: &State) -> usize {
    if st.cfg.search.recent {
        st.recent.len().min(6)
    } else {
        0
    }
}

fn tile(ui: &mut Ui, r: Rect, id: &str) {
    let name = ui.st.app_name(id);
    let q = r.inset(4.0, 3.0);
    ui.spot(q, &name, 16.0, Act::Launch(id.into())).alt = Act::Open(What::Menu(Menu::StartApp(id.into())));
    ui.picture(&IconRef::App(pinned_icon(ui.st, id)), rect(q.cx() - 20.0, q.y + 12.0, 40.0, 40.0));
    ui.center(&name, rect(q.x + 5.0, q.bottom() - 28.0, q.w - 10.0, 20.0), 12.0, 400, ui.c.text);
}

/// The key of the picture of an app: the user's choice, or else its own.
pub fn pinned_icon(st: &State, id: &str) -> String {
    st.cfg.bar.icons.get(id).map_or(id, |s| s).to_string()
}

/// A folder, with its first apps on it.
fn folder(ui: &mut Ui, r: Rect, f: &Folder) {
    let q = r.inset(4.0, 3.0);
    ui.spot(q, &f.name, 16.0, Act::Shelf(Some(Shelf::Folder(f.name.clone())))).detail = plural(f.apps.len() as u64, "app", "apps");
    let b = rect(q.cx() - 24.0, q.y + 6.0, 48.0, 48.0);
    ui.p.fill(b, 14.0, ui.c.track);
    for (i, id) in f.apps.iter().take(4).enumerate() {
        let key = ui.st.cfg.bar.icons.get(id).map_or(id, |s| s);
        ui.picture(&IconRef::App(key.clone()), rect(b.x + 5.0 + (i % 2) as f32 * 20.0, b.y + 5.0 + (i / 2) as f32 * 20.0, 18.0, 18.0));
    }
    ui.center(&f.name, rect(q.x + 3.0, q.bottom() - 28.0, q.w - 6.0, 20.0), 12.0, 400, ui.c.text);
}
/// The way back, what this is and how much of it there is.
fn head(ui: &mut Ui, a: &mut Rect, name: &str, n: usize) {
    let mut h = a.cut_top(HEAD);
    h.cut_bottom(8.0);
    ui.icon_button(h.cut_left(36.0).center(34.0, 34.0), g::BACK, tr("Back"), Act::Shelf(None));
    h.cut_left(8.0);
    ui.right(&plural(n as u64, "app", "apps"), h.cut_right(120.0).inset(8.0, 0.0), 12.0, 400, ui.c.faint);
    ui.text(name, h, 15.0, 600, ui.c.text);
}
/// What is in the folder that is open.
fn inside(ui: &mut Ui, mut a: Rect, f: &Folder) {
    head(ui, &mut a, &f.name, f.apps.len());
    let n = cols(a.w);
    for row in f.apps.chunks(n) {
        for (id, r) in row.iter().zip(a.cut_top(TILE).columns(n, 0.0)) {
            tile(ui, r, id);
        }
    }
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    if let Some(f) = open(st) {
        return inside(ui, a, f);
    }
    if st.shelf == Some(Shelf::All) {
        return programs::body(ui);
    }
    let n = cols(a.w);
    let mut h = a.cut_top(30.0).inset(6.0, 0.0);
    if !st.apps.is_empty() {
        // At the top, so that it is there without scrolling.
        let label = tr("All apps");
        let r = h.cut_right(ui.p.measure(label, 12.5, 600) + 40.0);
        let q = rect(r.x, r.y, r.w, 27.0);
        ui.p.fill(q, 10.0, c.track);
        ui.spot(q, label, 10.0, Act::Shelf(Some(Shelf::All)));
        ui.p.icon(g::RIGHT, rect(q.right() - 25.0, q.y, 16.0, q.h), 10.0, c.dim);
        ui.text(label, rect(q.x + 12.0, q.y, q.w - 36.0, q.h), 12.5, 600, c.text);
    }
    ui.text(tr("Pinned"), h, 13.0, 600, c.dim);
    let pins = pinned(st);
    if pins.is_empty() {
        ui.text(tr("Right-click an app to pin it here"), a.cut_top(TILE).inset(6.0, 0.0), 13.0, 400, c.faint);
    }
    for row in pins.chunks(n) {
        for (id, r) in row.iter().zip(a.cut_top(TILE).columns(n, 0.0)) {
            tile(ui, r, id);
        }
    }
    if recent(st) > 0 {
        ui.text(tr("Recent"), a.cut_top(34.0).inset(6.0, 0.0), 13.0, 600, c.dim);
        for row in st.recent[..recent(st)].chunks(2) {
            for ((name, path), mut r) in row.iter().zip(a.cut_top(48.0).columns(2, 6.0)) {
                r = r.inset(2.0, 2.0);
                ui.spot(r, name, 12.0, Act::Url(path.clone())).alt = Act::Open(What::Menu(Menu::File(path.clone())));
                r.cut_left(8.0);
                ui.picture(&IconRef::File(path.clone()), r.cut_left(28.0).center(26.0, 26.0));
                r.cut_left(10.0);
                ui.text(name, r, 12.5, 400, c.text);
            }
        }
    }
    // The list takes a moment after the start.
    if !listed(st).is_empty() {
        ui.text(tr("Apps"), a.cut_top(34.0).inset(6.0, 0.0), 13.0, 600, c.dim);
    }
    if !folders(st).is_empty() {
        for row in folders(st).chunks(n) {
            for (f, r) in row.iter().zip(a.cut_top(TILE).columns(n, 0.0)) {
                folder(ui, r, f);
            }
        }
        return;
    }
    for row in listed(st).chunks(n) {
        for (app, r) in row.iter().zip(a.cut_top(TILE).columns(n, 0.0)) {
            tile(ui, r, &app.id);
        }
    }
}

fn results(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let mut foot = a.cut_bottom(20.0);
    for (key, what) in [("Enter", tr("Open")), ("Ctrl + Enter", tr("As administrator")), ("↑ ↓", tr("Choose")), ("Esc", tr("Close"))] {
        let w = ui.p.measure(key, 11.0, 600) + 12.0;
        let k = foot.cut_left(w);
        ui.p.fill(k, 6.0, c.track);
        ui.center(key, k, 11.0, 600, c.dim);
        foot.cut_left(7.0);
        let w = ui.p.measure(what, 11.5, 400) + 18.0;
        ui.text(what, foot.cut_left(w), 11.5, 400, c.faint);
    }
    a.cut_bottom(12.0);
    let mut side = a.cut_right(a.w * 0.4);
    a.cut_right(14.0);
    if st.results.is_empty() {
        ui.empty(a, g::SEARCH, tr("Nothing found"), st.draft(Field::Search));
        return;
    }
    for (i, h) in st.results.iter().take(ROWS).enumerate() {
        let r = a.cut_top(ROW);
        let q = r.inset(0.0, 1.5);
        if i == st.selected {
            ui.out.ring = Some((q, 13.0));
        }
        let s = ui.spot(q, &format!("{}. {}", h.title, h.kind), 13.0, Act::Result(i));
        s.role = Role::Radio(i == st.selected);
        s.alt = match (&h.act, &h.icon) {
            (Act::Launch(id), _) => Act::Open(What::Menu(Menu::StartApp(id.clone()))),
            (_, IconRef::File(p)) => Act::Open(What::Menu(Menu::File(p.clone()))),
            _ => Act::None,
        };
        let mut r = q.inset(10.0, 0.0);
        ui.picture(&h.icon, r.cut_left(30.0).center(28.0, 28.0));
        r.cut_left(12.0);
        let w = ui.p.measure(h.kind, 11.5, 400) + 4.0;
        ui.right(h.kind, r.cut_right(w), 11.5, 400, c.faint);
        r.cut_right(8.0);
        if h.sub.is_empty() {
            ui.text(&h.title, r, 13.5, 600, c.text);
        } else {
            ui.text(&h.title, rect(r.x, r.y + 5.0, r.w, 20.0), 13.5, 600, c.text);
            ui.text(&h.sub, rect(r.x, r.y + 24.0, r.w, 17.0), 11.5, 400, c.dim);
        }
    }
    let Some(h) = st.results.get(st.selected) else { return };
    ui.card(side);
    side = side.inset(14.0, 16.0);
    let file = matches!(h.icon, IconRef::File(_));
    let pic = side.cut_top(if file { 76.0 } else { 62.0 });
    match &h.icon {
        IconRef::File(p) => ui.picture(&IconRef::File(format!("preview:{p}")), pic.center(110.0, 72.0)),
        i => ui.picture(i, pic.center(58.0, 58.0)),
    }
    side.cut_top(10.0);
    ui.center(&h.title, side.cut_top(24.0), 16.0, 600, c.text);
    ui.center(if h.sub.is_empty() { h.kind } else { &h.sub }, side.cut_top(20.0), 12.0, 400, c.dim);
    side.cut_top(12.0);
    ui.button(side.cut_top(36.0), None, tr("Open"), Kind::Primary, Act::Result(st.selected));
    for (gl, l, act) in &h.more {
        if side.h < LINE {
            break;
        }
        side.cut_top(2.0);
        let mut r = side.cut_top(32.0);
        let bad = *gl == g::DELETE;
        ui.spot(r, l, 10.0, act.clone());
        r.cut_left(10.0);
        ui.p.icon(*gl, r.cut_left(18.0), 14.0, if bad { c.bad } else { c.dim });
        r.cut_left(10.0);
        ui.text(l, r, 13.0, 400, if bad { c.bad } else { c.text });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(apps: usize) -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.apps = (0..apps).map(|i| App { id: i.to_string(), name: format!("{} {i}", ["Steam", "Excel", "Spotify"][i % 3]), ..Default::default() }).collect();
        crate::folders::arrange(&mut st);
        st
    }
    fn on(w: f32) -> Ctx {
        Ctx { apps: 10, pill: f32::MAX, monitor: 1, w, h: 1040.0 }
    }

    #[test]
    fn start_fits_its_screen() {
        let st = state(30);
        for (screen, wide, n) in [(1920.0, WIDE, 8), (1097.0, WIDE, 8), (800.0, 776.0, 7), (300.0, 276.0, 3)] {
            let (w, h) = size(&st, on(screen));
            assert_eq!((w, cols(w - 2.0 * PAD)), (wide, n));
            assert!(h <= 1016.0);
        }
    }
    #[test]
    fn typing_and_folders_leave_the_width_alone() {
        let mut st = state(30);
        let all = size(&st, on(1920.0));
        st.shelf = Some(Shelf::Folder("Games".into()));
        assert_eq!(size(&st, on(1920.0)), all);
        st.drafts.insert(Field::Search, smooth_core::edit::TextBox::new("ex"));
        assert_eq!(size(&st, on(1920.0)).0, all.0);
    }
    #[test]
    fn the_list_is_as_long_as_what_is_in_it() {
        let mut st = state(30);
        assert_eq!(folders(&st).iter().map(|f| f.apps.len()).collect::<Vec<_>>(), [10, 10, 10]);
        // A row for the hint that nothing is pinned, and one for the folders.
        assert_eq!(length(&st, WIDE - 2.0 * PAD), 30.0 + TILE + 34.0 + TILE);
        st.shelf = Some(Shelf::Folder("Games".into()));
        assert_eq!(length(&st, WIDE - 2.0 * PAD), HEAD + 2.0 * TILE);
        // One that is gone is not open.
        st.shelf = Some(Shelf::Folder("Gone".into()));
        assert_eq!(length(&st, WIDE - 2.0 * PAD), 30.0 + TILE + 34.0 + TILE);
        crate::folders::arrange(&mut st);
        assert_eq!(st.shelf, None);
        st.cfg.search.folders = false;
        assert_eq!(length(&st, WIDE - 2.0 * PAD), 30.0 + TILE + 34.0 + 4.0 * TILE);
        st.cfg.search.all_apps = false;
        assert!(open(&st).is_none());
        assert_eq!(length(&st, WIDE - 2.0 * PAD), 30.0 + TILE);
    }
    #[test]
    fn the_list_of_everything_is_high_enough() {
        let mut st = state(0);
        // It is there whatever the first page shows.
        (st.cfg.search.all_apps, st.shelf) = (false, Some(Shelf::All));
        assert!(size(&st, on(1920.0)).1 > programs::HIGH);
        crate::folders::arrange(&mut st);
        assert_eq!(st.shelf, Some(Shelf::All));
        // What is typed there narrows the list down, in the same panel.
        let before = size(&st, on(1920.0));
        st.drafts.insert(Field::Search, smooth_core::edit::TextBox::new("ex"));
        assert_eq!(size(&st, on(1920.0)), before);
    }
}
