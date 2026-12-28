//! The folders of Start: when Claude Haiku is asked, and where its key is kept.
use crate::app::{file, App, Tick};
use crate::jobs::{self, Ask};
use crate::state::*;
use crate::views::topic;
use smooth_core::folders::{self, Answer, Item, Sorted, Why};
use smooth_core::i18n::{self, tr};
use smooth_core::stash::StashKind;
use smooth_core::store;
use smooth_platform::util;

/// Where to get a key.
pub const KEYS: &str = "https://platform.claude.com/keys/api-keys";
/// After this many minutes the same question may work, and then it has to wait for something new.
const AGAIN: [u64; 3] = [1, 5, 30];

/// How sorting with Claude Haiku is going.
#[derive(Clone, Debug, Default)]
pub struct Haiku {
    /// There is a key. It is never held here, only read where it is sent.
    pub key: bool,
    pub busy: bool,
    pub why: Option<Why>,
    /// What it has sorted so far.
    pub sorted: Sorted,
    tries: usize,
    /// Answers to an older question are dropped.
    turn: u64,
}
impl Haiku {
    pub fn load() -> Haiku {
        Haiku { key: file("claude.key").exists(), sorted: store::load(&file("folders.json")), ..Default::default() }
    }
}

/// The key, for the thread that sends it.
pub fn key() -> Option<String> {
    let k = String::from_utf8(util::unseal(&std::fs::read(file("claude.key")).ok()?).ok()?).ok()?;
    folders::is_key(&k).then_some(k)
}

/// Put the apps into their folders again.
pub fn arrange(st: &mut State) {
    let items: Vec<Item> = st.apps.iter().map(|a| Item { id: &a.id, name: &a.name, target: &a.target, place: &a.place }).collect();
    // Without a key nobody will ever translate what it sorted.
    let none = Sorted::default();
    let sorted = if st.haiku.key || st.haiku.sorted.language == i18n::language_code() { &st.haiku.sorted } else { &none };
    let now = folders::arrange(&items, sorted);
    st.folders = now;
    if matches!(&st.shelf, Some(Shelf::Folder(n)) if !st.folders.iter().any(|f| f.name == *n)) {
        st.shelf = None;
    }
}

impl App {
    pub fn arrange_apps(&mut self) {
        arrange(&mut self.st);
        self.dirty |= topic::APPS | topic::VIEW;
    }
    /// Ask about what is new. `wanted`: somebody pressed a button, so if nothing is, ask about everything.
    pub fn sort_apps(&mut self, wanted: bool) {
        let st = &mut self.st;
        // What a wrong key or an empty account answers does not change by asking again.
        let stuck = !wanted && st.haiku.why.as_ref().is_some_and(|w| !w.passes());
        if !st.haiku.key || st.haiku.busy || stuck || !st.foldered() {
            return;
        }
        let (none, language) = (Sorted::default(), i18n::language_code());
        let items: Vec<Item> = st.apps.iter().map(|a| Item { id: &a.id, name: &a.name, ..Default::default() }).collect();
        let all = wanted && folders::unsorted(&items, &st.haiku.sorted, language).is_empty();
        let sorted = if all { &none } else { &st.haiku.sorted };
        let new = folders::unsorted(&items, sorted, language);
        if new.is_empty() {
            return;
        }
        let names: Vec<&str> = new.iter().map(|i| items[*i].name).collect();
        let known: Vec<&str> = if sorted.language == language { sorted.folders.iter().map(|f| f.name.as_str()).collect() } else { vec![] };
        let spoken = i18n::find(language).map_or("English", |l| l.name());
        st.haiku.turn += 1;
        let ask = Ask { turn: st.haiku.turn, ids: new.iter().map(|i| items[*i].id.to_string()).collect(), language, all, body: folders::request(&names, &known, spoken) };
        (st.haiku.busy, st.haiku.why) = (true, None);
        if wanted {
            st.haiku.tries = 0;
        }
        jobs::sort_apps(&self.link, ask);
        self.dirty |= topic::VIEW;
    }
    pub fn apps_sorted(&mut self, ask: Ask, answer: Result<Answer, Why>) {
        let h = &mut self.st.haiku;
        if ask.turn != h.turn {
            return;
        }
        h.busy = false;
        self.dirty |= topic::VIEW;
        match answer {
            Ok(v) => {
                if ask.all {
                    h.sorted = Sorted::default();
                }
                let here: Vec<&str> = self.st.apps.iter().map(|a| a.id.as_str()).collect();
                folders::merge(&mut h.sorted, &ask.ids, v, &here, ask.language);
                h.tries = 0;
                let _ = store::save(&file("folders.json"), &h.sorted);
                self.arrange_apps();
                // Something may have been installed meanwhile, or the language is another one.
                self.later(Tick::Sort, 0);
            }
            Err(w) => {
                if let Some(m) = AGAIN.get(h.tries).filter(|_| w.passes()) {
                    h.tries += 1;
                    self.later(Tick::Sort, m * 60_000);
                }
                self.st.haiku.why = Some(w);
            }
        }
    }
    /// Keep a key that was typed or pasted. `false` if it is none.
    pub fn keep_key(&mut self, k: &str) -> bool {
        if !folders::is_key(k) {
            self.say(tr("This does not look like a key"), "");
            return false;
        }
        let kept = util::seal(k.as_bytes()).map_err(|e| e.message()).and_then(|b| store::write_atomic(&file("claude.key"), &b).map_err(|e| e.to_string()));
        if let Err(e) = kept {
            self.say(tr("That did not work"), &e);
            return false;
        }
        // Who copied it does not want it in the list of copied things.
        let copies: Vec<u64> = self.st.stash.items.iter().filter(|i| matches!(&i.kind, StashKind::Text(t) if t.trim() == k)).map(|i| i.id).collect();
        for id in copies {
            let gone = self.st.stash.remove(id);
            self.forget_pictures(gone);
        }
        self.new_key(true);
        self.sort_apps(false);
        true
    }
    /// The folders stay as they are.
    pub fn forget_key(&mut self) {
        match std::fs::remove_file(file("claude.key")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => self.say(tr("That did not work"), &e.to_string()),
            _ => self.new_key(false),
        }
    }
    fn new_key(&mut self, there: bool) {
        let h = &mut self.st.haiku;
        // Whatever is still on its way was asked with the old one.
        *h = Haiku { key: there, turn: h.turn + 1, sorted: std::mem::take(&mut h.sorted), ..Default::default() };
        self.cancel(Tick::Sort);
        self.arrange_apps();
    }
}
