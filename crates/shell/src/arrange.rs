//! Windows on several screens: swapping them, sending them over, and layouts to come back to.
use crate::app::{file, App, Tick};
use crate::jobs::Msg;
use crate::state::*;
use crate::views::topic;
use smooth_core::config::Island;
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_core::screens::{self, Layout, Shape, Spot, Turn};
use smooth_core::store;
use smooth_platform::screens::{self as os, Moved, Screen, Seen};
use smooth_platform::{keys, util, wins};
use std::collections::HashSet;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// As many as there are digits to call them with.
pub const MOST: usize = 9;
/// So long an app that was started may take to show its window.
const PATIENCE: Duration = Duration::from_secs(45);
pub const PANEL: What = What::Widget(Island::Screens);

/// A window on the map that hangs on the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mini {
    pub win: isize,
    /// Where the pointer is in the panel, and where on the window it took hold.
    pub at: (f32, f32),
    pub grip: (f32, f32),
    pub over: Option<isize>,
}

pub enum Plan {
    Swap(isize, isize),
    /// One window to a screen.
    Send(isize, isize),
    /// All windows to a screen.
    Gather(isize),
    /// The first of these that is elsewhere to a screen, to be worked with there.
    Bring(Vec<isize>, isize),
    /// Windows to places on a screen.
    Places(Vec<(isize, Spot, isize)>),
    Back,
}
pub struct Done {
    pub moved: Moved,
    /// There was a game among them, which is left alone.
    pub game: bool,
    /// Whose keyboard it was before a panel took it, and who is to get it instead, being in front of that now.
    pub heir: Option<(isize, isize)>,
    /// The window that is to have the keyboard now.
    wanted: Option<isize>,
}

/// A window that fills the screen it was moved to.
pub struct Guest {
    stay: screens::Guest,
    /// Where it was before it filled a screen.
    was: Option<Seen>,
}

/// Apps that were started for a layout, whose windows are still to come.
pub struct Waiting {
    until: Instant,
    known: HashSet<isize>,
    /// Each place with its screen, and the window that got it.
    places: Vec<(Spot, isize, Option<isize>)>,
}

impl App {
    pub fn look_at_screens(&mut self) {
        self.st.desk = os::screens();
        self.look_at_windows();
        self.screen_keys();
    }
    pub fn look_at_windows(&mut self) {
        let st = &mut self.st;
        st.seen = st.wins.iter().filter_map(|w| os::see(w.hwnd)).collect();
        self.dirty |= topic::DESK;
    }
    /// The shortcuts that have something to do.
    pub fn screen_keys(&self) {
        let on = !self.run.trial && !self.game && self.st.cfg.general.win_key;
        keys::SCREENS.store(on && self.st.desk.len() > 1, Relaxed);
        keys::LAYOUTS.store(if on { self.st.layouts.len().min(MOST) as u32 } else { 0 }, Relaxed);
    }
    pub fn swap_here(&mut self) {
        let (here, main) = (self.here(), self.st.main_screen());
        match self.st.desk.len() {
            2.. if here != main => self.rearrange(Plan::Swap(here, main)),
            // With two there is only one other to mean.
            2 => {
                if let Some(other) = self.st.desk.iter().map(|s| s.id).find(|s| *s != here) {
                    self.rearrange(Plan::Swap(here, other));
                }
            }
            _ => self.open(PANEL, Some(here), None),
        }
    }

    pub fn bring(&mut self, id: &str, to: isize) {
        let st = &self.st;
        let wins = st.wins.iter().map(|w| w.hwnd).filter(|h| st.owner.get(h).is_some_and(|o| o == id)).collect();
        self.close(false);
        self.rearrange(Plan::Bring(wins, to));
    }

    fn moving_now(&self) -> bool {
        self.moving.is_some_and(|t| t.elapsed() < Duration::from_secs(5))
    }
    /// Moving windows takes a moment, during which the bar has better things to do.
    pub fn rearrange(&mut self, plan: Plan) {
        if self.moving_now() {
            return;
        }
        self.moving = Some(Instant::now());
        let wins: Vec<(isize, String)> = self.st.wins.iter().map(|w| (w.hwnd, w.exe.to_lowercase())).collect();
        let (trail, link) = (self.trail.clone(), self.link.clone());
        let (before, games) = (self.before, self.st.cfg.games.exes.iter().map(|e| e.to_lowercase()).collect::<Vec<_>>());
        util::thread("screens", move || {
            let front = wins::foreground();
            let desk = os::screens();
            let mut done = carry_out(&plan, &desk, &wins, &games, &trail);
            // A game with other windows in front of it now is no longer what somebody wants to type into.
            done.heir = done.moved.over(before).map(|w| (before, w));
            match done.wanted {
                Some(h) => wins::activate(h),
                None => keep_in_front(done.moved.over(front).unwrap_or(front)),
            }
            link.send(Msg::Arranged(done));
        });
    }
    pub fn arranged(&mut self, d: Done) {
        self.moving = None;
        if !d.moved.trail.is_empty() {
            self.trail = d.moved.trail;
            self.welcome();
        }
        self.st.can_undo = !self.trail.is_empty();
        if let Some((_, w)) = d.heir.filter(|h| h.0 == self.before) {
            self.before = w;
        }
        if !d.moved.refused.is_empty() {
            self.say(tr("Not every window could be moved"), tr("Windows does not let others move programs that run as administrator."));
        } else if d.game {
            self.say(tr("The game stays where it is"), "");
        }
        self.after(Tick::Windows, 60);
        self.dirty |= topic::DESK;
    }

    /// Remember where windows are, for those that fill a screen later on.
    pub fn note_rests(&mut self) {
        let wins = &self.st.wins;
        self.rests.retain(|h, _| wins.iter().any(|w| w.hwnd == *h));
        for s in wins.iter().filter(|w| !w.minimized && wins::fullscreen(w.hwnd).is_none()).filter_map(|w| os::see(w.hwnd)).filter(|s| s.shape != Shape::Full) {
            self.rests.insert(s.win, s);
        }
    }
    /// Look after the windows that have just been moved and fill a screen: the programs do not know that they are to stay there.
    fn welcome(&mut self) {
        for (was, now) in &self.trail {
            let known = self.guests.iter().position(|g| g.stay.win == was.win).map(|i| self.guests.swap_remove(i));
            // One that was maximised still is while it shows a video, so its shape alone does not tell.
            let full = was.shape == now.shape && was.shape != Shape::Normal && wins::fullscreen(was.win) == Some(now.screen);
            if !full {
                continue;
            }
            let from = known.as_ref().map_or(was.screen, |g| g.stay.from);
            if from != now.screen {
                let rest = known.and_then(|g| g.was).or_else(|| self.rests.get(&was.win).copied());
                self.guests.push(Guest { stay: screens::Guest { win: was.win, from, on: now.screen }, was: rest });
            }
        }
        self.listen();
    }
    fn listen(&self) {
        wins::listen_to(self.guests.iter().map(|g| g.stay.win).collect());
    }
    /// One of them moved. When it no longer fills the screen it went back to where it came from, and has to be sent after what it showed.
    pub fn guests(&mut self) {
        if self.guests.is_empty() {
            return;
        }
        if self.moving_now() {
            return self.after(Tick::Guests, 200);
        }
        let mut go = vec![];
        self.guests.retain_mut(|g| {
            let Some(s) = os::see(g.stay.win) else { return false };
            if s.minimized || wins::hidden(s.win) {
                return true;
            }
            let turn = g.stay.turn(s.screen, wins::fullscreen(s.win).is_some());
            if turn == Turn::Follows {
                go.push((s.put_right(g.was), g.stay.on));
            }
            turn == Turn::Stays
        });
        self.listen();
        if go.is_empty() {
            return;
        }
        self.moving = Some(Instant::now());
        let link = self.link.clone();
        util::thread("screens", move || {
            let front = wins::foreground();
            let desk = os::screens();
            let screen = |id: isize| desk.iter().find(|d| d.id == id);
            let moved = os::follow(&go.iter().filter_map(|(s, on)| Some((*s, screen(s.screen)?, screen(*on)?))).collect::<Vec<_>>());
            keep_in_front(front);
            link.send(Msg::Followed(moved));
        });
    }
    pub fn followed(&mut self, m: Moved) {
        self.moving = None;
        for (was, now) in m.trail {
            // Swapping back is to bring it to the place it had, not to fill the screen again.
            if let Some(t) = self.trail.iter_mut().find(|t| t.0.win == was.win && (t.0.screen, t.1.screen) == (was.screen, now.screen)) {
                *t = (Seen { under: t.0.under, ..was }, now);
            }
        }
        self.after(Tick::Windows, 60);
        self.dirty |= topic::DESK;
    }

    /// Where everything is right now.
    fn layout_now(&self, name: String) -> Layout {
        let st = &self.st;
        let desk = os::screens();
        let several = |app: &str| st.owner.values().filter(|o| *o == app).count() > 1;
        let spot = |w: &wins::Win| {
            let (s, app) = (os::see(w.hwnd)?, st.owner.get(&w.hwnd)?);
            let screen = desk.iter().position(|d| d.id == s.screen)?;
            // What a window is called is nobody's business unless it takes that to tell it from another one.
            let title = if several(app) { w.title.clone() } else { String::new() };
            Some(Spot { app: app.clone(), title, screen, part: s.part(&desk[screen]), shape: s.shape, minimized: s.minimized })
        };
        Layout { name, screens: desk.iter().map(|d| d.mark.clone()).collect(), windows: st.wins.iter().filter_map(spot).collect() }
    }
    fn layouts_changed(&mut self) {
        if store::save(&file("layouts.json"), &self.st.layouts).is_err() {
            self.say(tr("That did not work"), "");
        }
        self.screen_keys();
        self.dirty |= topic::DESK | topic::SEARCH;
    }
    pub fn save_layout(&mut self) {
        if self.st.layouts.len() >= MOST {
            return;
        }
        let name = screens::unused(tr("Layout {}"), &self.st.layouts);
        self.st.layouts.push(self.layout_now(name));
        self.layouts_changed();
        self.name_layout(self.st.layouts.len() - 1);
    }
    pub fn refresh_layout(&mut self, i: usize) {
        let Some(name) = self.st.layouts.get(i).map(|l| l.name.clone()) else { return };
        self.st.layouts[i] = self.layout_now(name.clone());
        self.layouts_changed();
        self.say(&name, tr("Saved with the windows as they are now"));
    }
    pub fn drop_layout(&mut self, i: usize) {
        if i < self.st.layouts.len() {
            self.set_field(None);
            self.st.layouts.remove(i);
            self.layouts_changed();
        }
    }
    /// Give it a name of one's own.
    pub fn name_layout(&mut self, i: usize) {
        let Some(l) = self.st.layouts.get(i) else { return };
        let mut t = TextBox::new(&l.name);
        t.select_all();
        self.set_field(None);
        self.st.naming = Some(i);
        self.st.drafts.insert(Field::Layout, t);
        self.set_field(Some(Field::Layout));
        self.dirty |= topic::DESK;
    }
    /// The field with the name is being left.
    pub fn layout_named(&mut self, name: String) {
        let Some(i) = self.st.naming.take() else { return };
        self.dirty |= topic::DESK;
        if let Some(l) = self.st.layouts.get_mut(i).filter(|l| !name.is_empty() && l.name != name) {
            l.name = name;
            self.layouts_changed();
        }
    }

    pub fn use_layout(&mut self, i: usize) {
        let Some(l) = self.st.layouts.get(i).cloned() else { return };
        self.look_at_screens();
        let st = &self.st;
        let now: Vec<_> = st.desk.iter().map(|d| d.mark.clone()).collect();
        let screens: Vec<Option<isize>> = screens::again(&l.screens, &now).into_iter().map(|s| Some(st.desk[s?].id)).collect();
        let on = |w: &Spot| screens.get(w.screen).copied().flatten();
        let open: Vec<(isize, &str, &str)> = st.wins.iter().filter_map(|w| Some((w.hwnd, st.owner.get(&w.hwnd)?.as_str(), w.title.as_str()))).collect();
        let pairs = screens::pair(&l.windows, &open.iter().map(|o| (o.1, o.2)).collect::<Vec<_>>());
        let places = pairs.iter().filter_map(|(p, k)| Some((open[*k].0, l.windows[*p].clone(), on(&l.windows[*p])?))).collect();

        let closed: Vec<String> = l.apps().into_iter().filter(|a| !open.iter().any(|o| o.1 == *a) && self.may_start(a)).map(str::to_string).collect();
        let missing = l.windows.iter().any(|w| on(w).is_none());
        self.expecting = None;
        if st.cfg.layouts.open && !closed.is_empty() {
            let places = l.windows.iter().filter(|w| closed.contains(&w.app)).filter_map(|w| Some((w.clone(), on(w)?, None))).collect();
            self.expecting = Some(Waiting { until: Instant::now() + PATIENCE, known: st.wins.iter().map(|w| w.hwnd).collect(), places });
        }
        self.close(true);
        self.rearrange(Plan::Places(places));
        if self.expecting.is_some() {
            util::thread("launch", move || {
                // All at once would only make each of them slower.
                for app in closed {
                    smooth_platform::apps::launch(&app, false);
                    std::thread::sleep(Duration::from_millis(400));
                }
            });
        }
        if missing {
            self.say(&l.name, tr("A screen of this layout is not connected, so its windows stay where they are."));
        }
    }
    /// Whether a layout may open that app. Nobody wants a game to start because of its window.
    fn may_start(&self, id: &str) -> bool {
        let app = self.st.apps.iter().find(|a| a.id == id);
        let exe = app.map_or(id, |a| &a.target).to_lowercase();
        let game = id.starts_with("steam:") || exe.starts_with("steam:") || exe.contains("com.epicgames") || wins::listed_game(&exe);
        !game && (app.is_some() || id.contains(":\\") && std::path::Path::new(id).exists())
    }
    /// The windows have been looked at: is there one a layout waits for?
    pub fn meet(&mut self) {
        let Some(w) = &mut self.expecting else { return };
        if w.until < Instant::now() || w.places.is_empty() {
            self.expecting = None;
            return;
        }
        let st = &self.st;
        // A picture some programs show while they start is gone again when the real window comes.
        for p in &mut w.places {
            p.2 = p.2.filter(|h| st.wins.iter().any(|x| x.hwnd == *h));
        }
        let mut found = vec![];
        for x in &st.wins {
            if w.known.contains(&x.hwnd) {
                continue;
            }
            let Some(app) = st.owner.get(&x.hwnd) else { continue };
            if let Some(p) = w.places.iter_mut().find(|p| p.2.is_none() && p.0.app == *app) {
                p.2 = Some(x.hwnd);
                found.push((x.hwnd, p.0.clone(), p.1));
                w.known.insert(x.hwnd);
            }
        }
        if found.is_empty() {
            return;
        }
        util::thread("screens", move || {
            // Once it has put itself where it wants to be.
            std::thread::sleep(Duration::from_millis(700));
            let desk = os::screens();
            os::arrange(&goals(&found, &desk));
        });
    }

    // On the map.

    pub fn pick_screen(&mut self, id: isize) {
        match self.st.picked.take() {
            None => self.st.picked = Some(id),
            Some(a) if a != id => self.rearrange(Plan::Swap(a, id)),
            _ => {}
        }
        self.dirty |= topic::DESK;
    }
    pub fn drag_mini(&mut self, at: (f32, f32)) {
        if let Some(m) = &mut self.st.mini {
            m.at = at;
        }
        let over = crate::views::screens::over(&self.st, at);
        if let Some(m) = &mut self.st.mini {
            m.over = over;
        }
        self.dirty |= topic::DESK;
    }
    pub fn drop_mini(&mut self) {
        self.dirty |= topic::DESK;
        let Some(Mini { win, over: Some(to), .. }) = self.st.mini.take() else { return };
        if self.st.seen.iter().any(|s| s.win == win && s.screen != to) {
            self.rearrange(Plan::Send(win, to));
        }
    }
}

/// Maximising a window can bring it to the front.
fn keep_in_front(h: isize) {
    if h != 0 && wins::foreground() != h && wins::exists(h) {
        util::foreground(util::hwnd(h));
    }
}
fn goals(places: &[(isize, Spot, isize)], desk: &[Screen]) -> Vec<os::Goal> {
    let one = |(win, p, on): &(isize, Spot, isize)| os::at(*win, p.part, p.shape, p.minimized, desk, desk.iter().find(|d| d.id == *on)?);
    places.iter().filter_map(one).collect()
}
/// Whether that window is a game, which is left where it is. `own`: programs the user calls games, in small letters.
fn is_game(h: isize, exe: &str, own: &[String]) -> bool {
    let full = || os::see(h).is_some_and(|s| s.shape == Shape::Full);
    own.iter().any(|e| exe.ends_with(e)) || wins::listed_game(exe) || exe.contains("\\steamapps\\common\\") && full()
}
/// `wins`: front to back, with their programs in small letters.
fn carry_out(plan: &Plan, desk: &[Screen], wins: &[(isize, String)], games: &[String], trail: &[(Seen, Seen)]) -> Done {
    let screen = |id: isize| desk.iter().find(|d| d.id == id);
    let (mut game, mut wanted) = (false, None);
    let mut may = |h: isize| {
        let play = wins.iter().any(|w| w.0 == h && is_game(h, &w.1, games));
        game |= play;
        !play && !wins::hung(h)
    };
    let moved = match plan {
        Plan::Swap(a, b) => match (screen(*a), screen(*b)) {
            (Some(a), Some(b)) => {
                let both: Vec<isize> = wins.iter().map(|w| w.0).filter(|h| [a.id, b.id].contains(&os::of(*h)) && may(*h)).collect();
                os::swap(a, b, &both, trail)
            }
            _ => Moved::default(),
        },
        Plan::Send(..) | Plan::Gather(_) => {
            let (only, to) = match plan {
                Plan::Send(w, to) => (Some(*w), *to),
                Plan::Gather(to) => (None, *to),
                _ => unreachable!(),
            };
            let one = |h: isize| {
                let s = os::see(h).filter(|s| s.screen != to)?;
                Some((s, screen(s.screen)?, screen(to)?))
            };
            let list: Vec<_> = wins.iter().map(|w| w.0).filter(|h| only.is_none_or(|o| o == *h)).filter_map(one).filter(|s| may(s.0.win)).collect();
            os::send(&list, trail)
        }
        Plan::Bring(all, to) => {
            let one = all.iter().filter_map(|h| os::see(*h)).find(|s| s.screen != *to);
            // It may have got there by itself in the meantime.
            wanted = one.map_or(all.first().copied(), |s| may(s.win).then_some(s.win));
            let list = one.filter(|s| wanted == Some(s.win)).and_then(|s| Some((Seen { minimized: false, ..s }, screen(s.screen)?, screen(*to)?)));
            let moved = os::send(&list.into_iter().collect::<Vec<_>>(), trail);
            wanted = wanted.filter(|h| !moved.refused.contains(h));
            moved
        }
        Plan::Places(all) => os::arrange(&goals(&all.iter().filter(|p| may(p.0)).cloned().collect::<Vec<_>>(), desk)),
        Plan::Back => os::back(trail, desk),
    };
    Done { moved, game, heir: None, wanted }
}
