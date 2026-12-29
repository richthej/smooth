//! What lies on the desktop, as Smooth Desktop writes it down and the settings of Smooth read it.
use crate::papers::Scene;
use serde::{Deserialize, Serialize};

/// The file with all this, in the data folder. Only Smooth Desktop writes it.
pub const FILE: &str = "desktop.json";
pub const PROGRAM: &str = "smooth-desktop.exe";
/// What Windows knows it by when it starts it.
pub const NAME: &str = "Smooth Desktop";
/// The argument Windows starts it with.
pub const SIGN_IN: &str = "--sign-in";

/// The class of its windows. A copy with data of its own stands beside the real one.
pub fn class(trial: bool) -> &'static str {
    if trial {
        "SmoothDesktopTrial"
    } else {
        "SmoothDesktop"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Clock,
    Calendar,
    List,
}
impl What {
    pub const ALL: [What; 3] = [What::Clock, What::Calendar, What::List];
    pub fn word(self) -> &'static str {
        match self {
            What::Clock => "clock",
            What::Calendar => "calendar",
            What::List => "list",
        }
    }
    pub fn of(word: &str) -> Option<What> {
        What::ALL.into_iter().find(|w| w.word() == word)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widget {
    pub id: u32,
    pub what: What,
    /// Top left corner in pixels. `None`: not placed yet.
    pub at: Option<(i32, i32)>,
    pub zoom: f32,
    /// A clock with hands.
    pub hands: bool,
    pub seconds: bool,
    /// The calendar lists the events of a day.
    pub events: bool,
}
impl Default for Widget {
    fn default() -> Self {
        Widget { id: 0, what: What::Clock, at: None, zoom: 1.0, hands: false, seconds: false, events: true }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Papers {
    /// Change by itself, as the scenes say.
    pub on: bool,
    pub folders: Vec<String>,
    pub starred: Vec<String>,
    pub scenes: Vec<Scene>,
    /// What the scenes have put up last, so that a picture chosen by hand stays until the next change.
    pub done: String,
    /// The folders have been filled in once.
    pub begun: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desk {
    pub begun: bool,
    pub widgets: Vec<Widget>,
    /// Those that were taken off last, so that they come back where and as they were.
    pub away: Vec<Widget>,
    pub papers: Papers,
    /// Size of the window with the wallpapers.
    pub window: Option<(i32, i32, i32, i32)>,
    /// Start with Windows. `None`: nobody has decided yet.
    pub start: Option<bool>,
    /// Where the program is, so that Smooth finds it.
    pub program: String,
}
impl Desk {
    pub fn add(&mut self, what: What) -> u32 {
        let id = self.widgets.iter().chain(&self.away).map(|w| w.id).max().unwrap_or(0) + 1;
        self.widgets.push(Widget { id, what, ..Default::default() });
        id
    }
    pub fn shows(&self, what: What) -> bool {
        self.widgets.iter().any(|w| w.what == what)
    }
    /// Take one off.
    pub fn hide(&mut self, id: u32) {
        if let Some(i) = self.widgets.iter().position(|w| w.id == id) {
            let w = self.widgets.remove(i);
            self.away.retain(|x| x.what != w.what);
            self.away.push(w);
        }
    }
    /// Have these on the desktop and no others. What is there already stays as it is.
    pub fn only(&mut self, these: &[What]) {
        for what in What::ALL {
            let (from, to) = match (these.contains(&what), self.shows(what)) {
                (true, false) => (&mut self.away, &mut self.widgets),
                (false, true) => {
                    self.away.retain(|w| w.what != what);
                    (&mut self.widgets, &mut self.away)
                }
                _ => continue,
            };
            to.extend(from.extract_if(.., |w| w.what == what));
            if these.contains(&what) && !self.shows(what) {
                self.add(what);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use What::*;

    fn ids(v: &[Widget]) -> Vec<u32> {
        v.iter().map(|w| w.id).collect()
    }
    #[test]
    fn what_is_switched_off_comes_back_as_it_was() {
        let mut d = Desk::default();
        d.only(&What::ALL);
        assert_eq!(ids(&d.widgets), [1, 2, 3]);
        d.widgets[0].at = Some((7, 9));
        d.widgets[0].hands = true;
        let clock = d.widgets[0].clone();
        d.only(&[Calendar, List]);
        assert!(!d.shows(Clock) && d.shows(Calendar) && d.shows(List));
        assert_eq!(d.away, std::slice::from_ref(&clock));
        // Asked for twice, it still is one.
        d.only(&What::ALL);
        d.only(&What::ALL);
        assert_eq!((ids(&d.widgets), d.away.len()), (vec![2, 3, 1], 0));
        assert!(d.widgets.contains(&clock));
    }
    #[test]
    fn several_of_a_kind_stay_together() {
        let mut d = Desk::default();
        d.only(&[Clock]);
        d.add(Clock);
        d.only(&[]);
        assert!(d.widgets.is_empty());
        d.only(&[Clock]);
        assert_eq!(ids(&d.widgets), [1, 2]);
        // One was taken off by itself, and later the other one: only that is what was there last.
        d.hide(1);
        d.hide(2);
        d.only(&[Clock]);
        assert_eq!(ids(&d.widgets), [2]);
        d.hide(2);
        // A new one is never taken for one that is away.
        assert_eq!(d.add(List), 3);
        d.hide(99);
        assert_eq!((d.widgets.len(), d.away.len()), (1, 1));
    }
    #[test]
    fn an_older_file_still_reads() {
        let d: Desk = serde_json::from_str(r#"{"begun":true,"widgets":[{"id":1,"what":"Clock","at":[2414,-1050],"zoom":1.0}],"window":null}"#).unwrap();
        assert!(d.shows(Clock) && d.away.is_empty() && d.start.is_none() && d.program.is_empty());
    }
    #[test]
    fn words() {
        assert!(What::ALL.into_iter().all(|w| What::of(w.word()) == Some(w)));
        assert_eq!(What::of("clocks"), None);
    }
}
