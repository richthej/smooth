//! The list of everything installed: to find, to compare and to be rid of it.
use super::start::{pinned_icon, ENTRY};
use crate::state::*;
use crate::ui::*;
use smooth_core::date::Date;
use smooth_core::i18n::{plural, tr};
use smooth_core::programs::{sorted, Order};
use smooth_core::removal::Remove;
use smooth_core::search::fold;
use smooth_core::{rect, Rect};
use smooth_platform::programs::{key, Program};
use std::collections::BTreeMap;

/// The way back and the orders; above the list, so that it stays while that moves.
const HEAD: f32 = 46.0;
/// Names of the columns.
const NAMES: f32 = 28.0;
/// The letter in front of a line, and how many programs are next to each other.
const LETTER: f32 = 40.0;
const ABREAST: f32 = 240.0;
/// A line with everything there is to know.
const LINE: f32 = 52.0;
/// The columns of it, from the right: the button, when it was installed and used, its size.
const COLUMNS: [f32; 4] = [44.0, 112.0, 112.0, 92.0];
/// High enough to read in, with so many short lines.
pub const HIGH: f32 = HEAD + 12.0 * ENTRY;

pub fn title(o: Order) -> &'static str {
    match o {
        Order::Name => tr("Name"),
        Order::Size => tr("Size"),
        Order::Used => tr("Last used"),
        Order::Since => tr("Installed"),
    }
}
/// What is listed, in the order that was chosen, and only what was typed.
fn rows(st: &State) -> Vec<&Program> {
    let q = key(st.draft(Field::Search).trim());
    let words: Vec<&str> = q.split_whitespace().collect();
    let has = |p: &&Program| {
        let all = key(&format!("{} {} {}", p.app.name, p.facts.publisher, p.part));
        words.iter().all(|w| all.contains(w))
    };
    let v: Vec<&Program> = st.programs.iter().filter(|p| words.is_empty() || has(p)).collect();
    let facts: Vec<_> = v.iter().map(|p| &p.facts).collect();
    sorted(&facts, st.cfg.search.order, st.cfg.search.back).into_iter().map(|i| v[i]).collect()
}
/// By the letter they begin with; first those that begin with none.
fn letters<'a>(v: &[&'a Program]) -> Vec<(Option<char>, Vec<&'a Program>)> {
    let mut all = BTreeMap::<_, Vec<_>>::new();
    for p in v {
        // Writing without capitals has too many first characters to give each a line.
        let first = p.app.name.chars().next().map(fold).filter(|c| c.is_lowercase()).and_then(|c| c.to_uppercase().next());
        all.entry(first).or_default().push(*p);
    }
    all.into_iter().collect()
}
/// The parts of the list: with letters if it goes by name, else one without.
fn parts<'a>(st: &State, v: &[&'a Program]) -> Vec<(Option<char>, Vec<&'a Program>)> {
    if st.cfg.search.order != Order::Name {
        return vec![(None, v.to_vec())];
    }
    let mut all = letters(v);
    if st.cfg.search.back {
        all.reverse();
        all.iter_mut().for_each(|l| l.1.sort_by_key(|p| std::cmp::Reverse(key(&p.app.name))));
    }
    all
}
fn abreast(w: f32) -> usize {
    (((w - LETTER) / ABREAST) as usize).max(1)
}
pub fn length(st: &State, w: f32) -> f32 {
    let v = rows(st);
    if v.is_empty() {
        0.0
    } else if st.cfg.search.details {
        v.len() as f32 * LINE
    } else {
        parts(st, &v).iter().map(|p| p.1.len().div_ceil(abreast(w))).sum::<usize>() as f32 * ENTRY
    }
}
/// What a click does. Without a place in Start there is nothing to open.
fn act(p: &Program) -> Act {
    if p.start {
        Act::Launch(p.app.id.clone())
    } else {
        Act::Open(What::Menu(Menu::StartApp(p.app.id.clone())))
    }
}
/// What Enter opens: the first one of those that were typed.
pub fn first(st: &State) -> Option<Act> {
    (!st.draft(Field::Search).trim().is_empty()).then(|| rows(st).first().map(|p| act(p)))?
}
/// `Yesterday`, or the day as Windows writes it.
fn day(st: &State, at: Option<i64>) -> String {
    let Some(d) = at.map(Date::of) else { return "–".into() };
    match st.today().days() - d.days() {
        // The clock may have been wrong.
        ..=0 => tr("Today").into(),
        1 => tr("Yesterday").into(),
        _ => smooth_platform::util::short_date(d),
    }
}
fn size(p: &Program) -> String {
    p.facts.size.map_or("–".into(), bytes)
}

/// Its picture; without one the first letter of its name.
fn icon(st: &State, p: &Program) -> String {
    pinned_icon(st, if p.icon.is_empty() { &p.app.id } else { &p.icon })
}

/// What stays above the list.
pub fn head(ui: &mut Ui, a: &mut Rect) {
    let (st, c) = (ui.st, ui.c);
    let s = &st.cfg.search;
    let mut h = a.cut_top(HEAD);
    h.cut_bottom(10.0);
    ui.icon_button(h.cut_left(36.0).center(34.0, 34.0), g::BACK, tr("Back"), Act::Shelf(None));
    h.cut_left(8.0);
    let other = if s.details { tr("Short list") } else { tr("Details") };
    ui.icon_button(h.cut_right(36.0).center(34.0, 34.0), if s.details { g::APPS } else { g::LIST }, other, Act::Details).tip = Some(other.into());
    h.cut_right(8.0);
    let label = |o: Order| if s.order == o { format!("{} {}", title(o), if s.back { '↑' } else { '↓' }) } else { title(o).into() };
    if !s.details {
        let items = Order::ALL.map(|o| (label(o), s.order == o, Act::Order(o)));
        ui.segments(h.cut_right(436.0).center(436.0, 34.0), &items);
        h.cut_right(12.0);
    }
    let name = tr("All apps");
    let w = ui.p.measure(name, 15.0, 600) + 12.0;
    ui.text(name, h.cut_left(w), 15.0, 600, c.text);
    ui.text(&plural(rows(st).len() as u64, "app", "apps"), h, 12.0, 400, c.faint);
    if s.details {
        let mut n = a.cut_top(NAMES);
        n.cut_bottom(4.0);
        n.cut_right(COLUMNS[0]);
        for (o, w) in [(Order::Since, COLUMNS[1]), (Order::Used, COLUMNS[2]), (Order::Size, COLUMNS[3])] {
            let r = n.cut_right(w);
            ui.spot(r.inset(2.0, 0.0), title(o), 8.0, Act::Order(o)).role = Role::Radio(s.order == o);
            ui.right(&label(o), r.inset(10.0, 0.0), 12.0, if s.order == o { 600 } else { 400 }, if s.order == o { c.text } else { c.dim });
        }
        let r = n.cut_left(160.0);
        ui.spot(r.inset(2.0, 0.0), title(Order::Name), 8.0, Act::Order(Order::Name)).role = Role::Radio(s.order == Order::Name);
        ui.text(&label(Order::Name), r.inset(10.0, 0.0), 12.0, if s.order == Order::Name { 600 } else { 400 }, if s.order == Order::Name { c.text } else { c.dim });
    }
}
/// Instead of a list with nothing in it.
pub fn nothing(ui: &mut Ui, a: Rect) {
    let q = ui.st.draft(Field::Search).trim();
    if q.is_empty() || !rows(ui.st).is_empty() {
        return;
    }
    let a = a.center(a.w, 140.0);
    ui.empty(rect(a.x, a.y, a.w, 90.0), g::SEARCH, tr("Nothing found"), q);
    let label = tr("Search everywhere");
    let w = ui.p.measure(label, 13.0, 600) + 40.0;
    ui.button(rect(a.cx() - w / 2.0, a.y + 100.0, w, 34.0), None, label, Kind::Normal, Act::Everywhere);
}

pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    let v = rows(st);
    let menu = |p: &Program| Act::Open(What::Menu(Menu::StartApp(p.app.id.clone())));
    if !st.cfg.search.details {
        let n = abreast(a.w);
        for (letter, apps) in parts(st, &v) {
            for (i, row) in apps.chunks(n).enumerate() {
                let mut line = a.cut_top(ENTRY);
                if st.cfg.search.order == Order::Name {
                    let l = line.cut_left(LETTER);
                    if i == 0 {
                        ui.center(&letter.unwrap_or('#').to_string(), l, 14.0, 600, c.accent);
                    }
                }
                for (p, r) in row.iter().zip(line.columns(n, 4.0)) {
                    let mut q = r.inset(0.0, 1.0);
                    let value = match st.cfg.search.order {
                        Order::Name => String::new(),
                        Order::Size => size(p),
                        Order::Used => day(st, p.facts.used),
                        Order::Since => day(st, p.facts.since),
                    };
                    let s = ui.spot(q, &p.app.name, 11.0, act(p));
                    (s.alt, s.detail) = (menu(p), value.clone());
                    q.cut_left(8.0);
                    ui.picture(&IconRef::App(icon(st, p)), q.cut_left(26.0).center(26.0, 26.0));
                    q.cut_left(10.0);
                    if !value.is_empty() {
                        q.cut_right(10.0);
                        let w = ui.p.measure(&value, 11.5, 400) + 8.0;
                        ui.right(&value, q.cut_right(w), 11.5, 400, c.faint);
                    }
                    q.cut_right(6.0);
                    ui.text(&p.app.name, q, 13.0, 400, if p.start { c.text } else { c.dim });
                }
            }
        }
        return;
    }
    for p in v {
        let mut q = a.cut_top(LINE).inset(0.0, 1.0);
        let (used, since) = (day(st, p.facts.used), day(st, p.facts.since));
        let s = ui.spot(q, &p.app.name, 12.0, act(p));
        s.alt = menu(p);
        s.detail = format!("{}: {}, {}: {used}, {}: {since}", title(Order::Size), size(p), title(Order::Used), title(Order::Since));
        let bin = q.cut_right(COLUMNS[0]);
        if let Some((gl, l, act)) = crate::search::gone(st, &p.app.id).filter(|_| p.part.is_empty() && p.app.remove != Remove::List) {
            ui.icon_button(bin.center(34.0, 34.0), gl, &format!("{l} {}", p.app.name), act).tip = Some(l.into());
        }
        for (t, w) in [(since, COLUMNS[1]), (used, COLUMNS[2]), (size(p), COLUMNS[3])] {
            ui.right(&t, q.cut_right(w).inset(10.0, 0.0), 12.5, 400, if t == "–" { c.faint } else { c.dim });
        }
        q.cut_left(10.0);
        ui.picture(&IconRef::App(icon(st, p)), q.cut_left(30.0).center(30.0, 30.0));
        q.cut_left(12.0);
        let part = if p.part.is_empty() { String::new() } else { tr("Part of {}").replace("{}", &p.part) };
        let sub: Vec<&str> = [part.as_str(), &p.facts.publisher, &p.facts.version].into_iter().filter(|s| !s.is_empty()).collect();
        if sub.is_empty() {
            ui.text(&p.app.name, q, 13.5, 600, c.text);
        } else {
            ui.text(&p.app.name, rect(q.x, q.y + 6.0, q.w, 20.0), 13.5, 600, c.text);
            ui.text(&sub.join(" · "), rect(q.x, q.y + 26.0, q.w, 17.0), 11.5, 400, c.dim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::edit::TextBox;
    use smooth_core::programs::Facts;
    use smooth_platform::apps::App;

    fn state(names: &[&str]) -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.shelf = Some(Shelf::All);
        st.programs = names.iter().map(|n| Program { app: App { id: n.to_string(), name: n.to_string(), ..Default::default() }, start: true, ..Default::default() }).collect();
        st.programs.sort_by_key(|p| key(&p.app.name));
        st
    }
    fn names(st: &State) -> Vec<&str> {
        parts(st, &rows(st)).into_iter().flat_map(|p| p.1).map(|p| p.app.name.as_str()).collect()
    }
    #[test]
    fn every_app_from_a_to_z() {
        let mut st = state(&["7-Zip", "Édith", "eBay", "Excel", "Zoom", "メモ帳", "Łódź"]);
        let all: Vec<_> = letters(&rows(&st)).into_iter().map(|(l, v)| (l.unwrap_or('#'), v.len())).collect();
        assert_eq!(all, [('#', 2), ('E', 3), ('L', 1), ('Z', 1)]);
        assert_eq!([818.0, 740.0, 240.0].map(abreast), [3, 2, 1]);
        assert_eq!((length(&st, 818.0), length(&st, 740.0)), (4.0 * ENTRY, 5.0 * ENTRY));
        assert_eq!(names(&st), ["7-Zip", "メモ帳", "eBay", "Édith", "Excel", "Łódź", "Zoom"]);
        st.cfg.search.back = true;
        assert_eq!(names(&st), ["Zoom", "Łódź", "Excel", "Édith", "eBay", "メモ帳", "7-Zip"]);
        st.cfg.search.details = true;
        assert_eq!(length(&st, 818.0), 7.0 * LINE);
    }
    #[test]
    fn typing_leaves_what_was_typed() {
        let mut st = state(&["Excel", "Édith", "Steam", "Steam VR"]);
        st.programs[1].facts = Facts { publisher: "Microsoft".into(), ..Default::default() };
        assert!(first(&st).is_none() && !st.searching());
        for (q, found) in [("ste", vec!["Steam", "Steam VR"]), ("vr STE", vec!["Steam VR"]), ("edi", vec!["Édith"]), ("micro", vec!["Excel"]), ("x y", vec![])] {
            st.drafts.insert(Field::Search, TextBox::new(q));
            assert_eq!(names(&st), found, "{q}");
            // It narrows this list down; the search is another one.
            assert!(!st.searching());
        }
        assert_eq!((length(&st, 818.0), first(&st).is_none()), (0.0, true));
        st.drafts.insert(Field::Search, TextBox::new("steam"));
        assert!(matches!(first(&st), Some(Act::Launch(id)) if id == "Steam"));
        st.programs.iter_mut().for_each(|p| p.start = false);
        assert!(matches!(first(&st), Some(Act::Open(What::Menu(Menu::StartApp(id)))) if id == "Steam"));
        st.shelf = None;
        assert!(st.searching());
    }
    #[test]
    fn days_are_named_while_they_are_near() {
        let st = state(&[]);
        let t = st.today();
        assert_eq!([t.at(5), t.add(1).at(0), t.add(-1).at(1439)].map(|s| day(&st, Some(s))), ["Today", "Today", "Yesterday"]);
        assert_eq!(day(&st, None), "–");
        assert!(day(&st, Some(Date::new(2024, 5, 17).at(0))).contains("17"));
    }
}
