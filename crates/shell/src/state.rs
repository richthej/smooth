//! Everything the interface can show, and everything it can ask for.
use crate::folders::Haiku;
use smooth_compose::fonts::{plain, Typeface};
use smooth_compose::Bitmap;
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Agents, AppsOn, Config, Island};
use smooth_core::date::{minutes, Date};
use smooth_core::desk;
use smooth_core::edit::TextBox;
use smooth_core::feeds::{Town, Weather};
use smooth_core::folders::Folder;
use smooth_core::ics::Event;
use smooth_core::programs::Order;
use smooth_core::release::{Release, Version};
use smooth_core::stash::{Sort, Stash};
use smooth_core::store::{OwnEvent, ScreenTime, Todo};
use smooth_core::tasks::Task;
use smooth_core::usage::Plan;
use smooth_platform as os;
use smooth_platform::image::Pixels;
use smooth_platform::programs::Program;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Something that can be shown in a piece of glass.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Island(Island),
    Home,
    Start,
    Code,
    /// What was copied, to choose from.
    Clips,
    /// The screenshot that was just taken.
    Shot,
    /// A new version, and what is new in it.
    Update,
    Switcher,
    Quick(Quick),
    Widget(Island),
    Weather,
    /// The windows of one app.
    Windows(String),
    /// One of them, taken from there by the pointer.
    Carried(isize),
    Menu(Menu),
    Tip(String),
    Settings(Page),
    Welcome(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Main,
    Tray,
    Wifi,
    Bluetooth,
    Sound,
    Power,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    App(String),
    StartApp(String),
    /// Asks first: many uninstallers do not.
    Uninstall(String),
    File(String),
    Bar,
    Power,
    /// The languages to choose from.
    Language,
    Stash(u64),
    /// What can be done with the windows of a screen.
    Screen(isize),
    Layout(usize),
    /// A program that may have nothing but its icon in the notification area.
    Tray(Option<u32>, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Look,
    Bar,
    Home,
    Search,
    Alerts,
    Keys,
    Ai,
    Feeds,
    Privacy,
    /// What lies on the desktop.
    Desktop,
    About,
    /// The typefaces to choose from, a page behind `Look`.
    Fonts,
}
impl Page {
    pub const ALL: [Page; 12] = [Page::General, Page::Look, Page::Bar, Page::Desktop, Page::Home, Page::Search, Page::Alerts, Page::Keys, Page::Ai, Page::Feeds, Page::Privacy, Page::About];
    /// The one in the list on the left that it belongs to.
    pub fn top(self) -> Page {
        if self == Page::Fonts {
            Page::Look
        } else {
            self
        }
    }
}

/// What Smooth Desktop, a program of its own, has on the desktop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OnDesk {
    /// Where it is; empty if nobody knows.
    pub program: String,
    /// Nothing if it does not run.
    pub shown: Vec<desk::What>,
    /// Windows starts it.
    pub start: bool,
}
impl OnDesk {
    /// What is there once one of them is switched on or off.
    pub fn but(&self, one: desk::What) -> Vec<desk::What> {
        desk::What::ALL.into_iter().filter(|w| self.shown.contains(w) != (*w == one)).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Stash,
    Todo,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Search,
    Todo,
    Agenda,
    Timer,
    WifiPassword,
    Town,
    Github,
    Calendar,
    /// A key of the Claude API, to sort apps with.
    ClaudeKey,
    /// A file or address with limits.
    Limits,
    Name,
    /// The search in the typefaces.
    Fonts,
    Filter,
    /// The search in what was copied.
    Clips,
    /// The name of a layout.
    Layout,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slide {
    Volume,
    Brightness(isize),
    App(String),
    Seek,
    Tint,
    IconSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

/// A change to the settings.
pub type Change = Rc<dyn Fn(&mut Config)>;

/// Which programs of Claude tell its limits. Claude Code has to be connected; the app is read as well then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Claude {
    Off,
    App,
    Code,
}

/// What happens when something is clicked.
#[derive(Clone)]
pub enum Act {
    None,
    Open(What),
    Toggle(What),
    Close,
    App(String),
    Windows(String),
    Launch(String),
    Admin(String),
    NewWindow(String),
    Pin(String),
    Unpin(String),
    StartPin(String, bool),
    Uninstall(String),
    ChooseIcon(String),
    ResetIcon(String),
    CloseApp(String),
    EndTask(String),
    EndProcess(u32),
    Window(isize),
    ShowDesktop,
    /// Exchange the windows of two screens.
    Swap(isize, isize),
    /// Mark a screen on the map, or swap it with the marked one.
    PickScreen(isize),
    /// All windows to this screen.
    Gather(isize),
    /// That app to the screen this was asked for on, in front and with the keyboard.
    Bring(String),
    /// Undo the last of these.
    PutBack,
    SaveLayout,
    UseLayout(usize),
    NameLayout(usize),
    RefreshLayout(usize),
    DropLayout(usize),
    CloseWindow(isize),
    Media(os::media::Cmd),
    Timer(i64),
    Focus,
    TimerPause,
    TimerStop,
    Tab(Tab),
    /// Copy it and put it where the user was writing.
    Paste(u64),
    StashCopy(u64),
    StashPin(u64),
    StashDelete(u64),
    StashClear,
    Sort(Sort),
    /// Draw on a picture.
    Edit(String),
    TodoDone(usize),
    TodoDelete(usize),
    NoteOpen(u32),
    /// Show a thread of T3 Code.
    Agent(String),
    NoteDismiss(u32),
    NotesClear,
    CopyCode,
    Day(Date),
    Month,
    EventDelete(usize),
    Field(Field),
    Submit(Field),
    Slide(Slide),
    Result(usize),
    Session(Session),
    Wifi(bool),
    RefreshWifi,
    Bluetooth(bool),
    Connect(String, bool),
    Disconnect,
    Output(String),
    Mixer,
    Mute,
    MuteApp(String, bool),
    Mode(os::power::Mode),
    Plan(u128),
    Tray(usize),
    TrayMenu(usize),
    Wallpaper(String),
    ScreenDay(i64),
    Url(String),
    Reveal(String),
    Copy(String),
    Town(Town),
    Set(Change),
    Autostart(bool),
    /// Have these on the desktop and no others.
    OnDesk(Vec<desk::What>),
    /// Start Smooth Desktop with Windows.
    DeskStart(bool),
    /// Its window with the wallpapers.
    Papers,
    /// Open a folder in Start or the list of all apps, or go back out of it.
    Shelf(Option<Shelf>),
    /// Sort the list of everything by this, or the other way round if it is already.
    Order(Order),
    /// Everything there is to know in that list, or only names.
    Details,
    /// Look for the text typed there everywhere.
    Everywhere,
    /// Show that list with only those that have this in their name.
    Among(String),
    /// Have all apps sorted again.
    SortApps,
    ForgetKey,
    Claude(Claude),
    /// Ask for a new version now.
    LookForUpdate,
    Update,
    ColorPicker,
    Quit,
    RestartExplorer,
}

impl Field {
    /// Shown as dots, never copied out, read aloud or kept in the field.
    pub fn secret(self) -> bool {
        matches!(self, Field::WifiPassword | Field::ClaudeKey)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum IconRef {
    Glyph(char),
    App(String),
    File(String),
}

#[derive(Clone)]
pub struct Hit {
    pub title: String,
    pub sub: String,
    pub icon: IconRef,
    pub act: Act,
    pub kind: &'static str,
    /// Further things to do: glyph, name, action.
    pub more: Vec<(char, &'static str, Act)>,
    pub score: i32,
}

#[derive(Clone, Debug)]
pub struct Timer {
    pub total: i64,
    pub ends: Instant,
    pub paused: Option<Duration>,
    pub focus: bool,
}
impl Timer {
    pub fn left(&self) -> Duration {
        self.paused.unwrap_or_else(|| self.ends.saturating_duration_since(Instant::now()))
    }
}

/// Something the pill says for a few seconds.
#[derive(Clone, Debug)]
pub struct Toast {
    pub note: os::notify::Note,
    pub until: Instant,
    /// Where a click leads.
    pub to: To,
}
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// Whoever sent it.
    Sender,
    /// A thread of T3 Code.
    Thread(String),
    Update,
}

/// What is known about new versions.
#[derive(Clone, Debug, Default)]
pub struct Update {
    /// The newest one, which may be the one that is running.
    pub release: Option<Release>,
    pub stage: Stage,
    /// When GitHub answered last, in local time.
    pub looked: Option<i64>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Rest,
    Looking,
    Fetching(f32),
    /// In place; this copy is about to end.
    Ready,
    Failed(String),
}
impl Update {
    /// A version newer than this one.
    pub fn newer(&self) -> Option<&Release> {
        self.release.as_ref().filter(|r| r.version > Version::own())
    }
    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Fetching(_) | Stage::Ready)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub digits: String,
    pub from: String,
    pub copied: bool,
    pub until: Instant,
}

/// A screenshot the pill has on offer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub id: u64,
    pub until: Instant,
    /// Its picture is still on the way there.
    pub away: bool,
}

/// What the pill is showing while closed; the first that applies.
#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    /// Agents that wait or work, when there is nothing else to tell.
    Agents,
    Volume,
    Toast,
    Shot,
    Code,
    Timer,
    Media,
    /// When it starts, and its title.
    Next(i64, String),
    /// Nothing, so it is not on the bar.
    Idle,
}

/// What Start can show instead of its first page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shelf {
    /// Everything installed.
    All,
    /// The folder of this name.
    Folder(String),
}

/// What was found for the name of a town.
#[derive(Clone, Debug, Default)]
pub struct Towns {
    pub asked: String,
    /// `None` when nobody could be asked.
    pub found: Option<Vec<Town>>,
}
impl Towns {
    pub fn list(&self) -> &[Town] {
        self.found.as_deref().unwrap_or_default()
    }
    /// Why the list is empty.
    pub fn trouble(&self) -> Option<&'static str> {
        use smooth_core::i18n::tr;
        match &self.found {
            None => Some(tr("Not connected")),
            Some(v) if v.is_empty() => Some(tr("Nothing found")),
            _ => None,
        }
    }
}

pub struct State {
    pub cfg: Config,
    pub look: os::util::SystemLook,
    pub pal: Palette,
    /// Taken from the wallpaper.
    pub accent: Color,
    /// Local time in seconds.
    pub now: i64,
    pub user: String,

    pub apps: Vec<os::apps::App>,
    pub wins: Vec<os::wins::Win>,
    /// Window → app id.
    pub owner: HashMap<isize, String>,
    pub names: HashMap<String, String>,
    pub active: isize,
    pub attention: HashSet<isize>,
    pub tasks: Vec<Task>,
    pub order: Vec<String>,
    pub taskbar_pins: Vec<String>,
    /// The same pins as Windows keeps them.
    pub shortcuts: Vec<smooth_core::tasks::Shortcut>,
    pub icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    pub wanted: RefCell<HashSet<String>>,

    pub track: Option<os::media::Track>,
    /// When that was paused, if it was heard since the start.
    pub paused: Option<Instant>,
    pub players: Vec<os::media::Player>,
    pub cover: Option<(Arc<Pixels>, Rc<Bitmap>, Option<Color>)>,
    pub levels: [f32; os::audio::BANDS],
    pub sound: os::audio::Sound,
    pub mixer: bool,
    pub net: os::net::Net,
    pub battery: Option<os::power::Battery>,
    pub screens: Vec<os::power::Screen>,
    pub mode: Option<os::power::Mode>,
    pub plans: Vec<os::power::Plan>,
    pub in_use: os::privacy::InUse,

    pub stats: os::stats::Stats,
    pub cpu: VecDeque<f32>,
    pub traffic: VecDeque<(f32, f32)>,
    pub top: Vec<os::stats::Process>,

    pub notes: Vec<os::notify::Note>,
    pub notes_denied: bool,
    pub toast: Option<Toast>,
    /// The threads of T3 Code, once they are known.
    pub agents: Option<Vec<Agent>>,
    pub code: Option<Code>,
    pub shot: Option<Shot>,
    pub volume_until: Option<Instant>,
    pub tray: Vec<os::tray::Icon>,

    pub weather: Option<Weather>,
    /// The last answer about towns, if one was asked for.
    pub towns: Option<Towns>,
    /// The installed typefaces, once somebody wanted to choose one.
    pub fonts: Vec<Typeface>,
    pub events: Vec<Event>,
    pub own: Vec<OwnEvent>,
    pub todos: Vec<Todo>,
    pub stash: Stash,
    pub screen: ScreenTime,
    pub accounts: Vec<Plan>,
    pub found: crate::jobs::Found,
    pub github: Vec<(Date, u8, u32)>,
    pub update: Update,
    pub wallpaper: Option<Rc<Bitmap>>,
    pub wallpapers: Vec<String>,
    pub recent: Vec<(String, String)>,
    pub timer: Option<Timer>,

    // The interface itself.
    pub tab: Tab,
    pub day: Date,
    pub month: bool,
    pub drafts: BTreeMap<Field, TextBox>,
    pub field: Option<Field>,
    pub results: Vec<Hit>,
    /// What the list of copied things shows, and which part of them.
    pub clips: Vec<u64>,
    pub sort: Sort,
    /// Which of them, in search, in that list and in the switcher.
    pub selected: usize,
    pub screen_day: i64,
    pub wifi_ask: Option<String>,
    pub switch: Vec<isize>,
    pub monitor: isize,
    /// The main one of the screens with a bar.
    pub main: isize,
    pub claude_ready: bool,
    pub autostart: bool,
    pub on_desk: OnDesk,
    /// The folders of Start, and what is open there instead of its first page.
    pub folders: Vec<Folder>,
    pub shelf: Option<Shelf>,
    /// Everything installed, by name, and what is known about it.
    pub programs: Vec<Program>,
    pub haiku: Haiku,

    /// The screens, and where on them the windows are, as last looked at: front to back.
    pub desk: Vec<os::screens::Screen>,
    pub seen: Vec<os::screens::Seen>,
    pub layouts: Vec<smooth_core::screens::Layout>,
    /// The layout whose name is being written.
    pub naming: Option<usize>,
    /// Marked on the map.
    pub picked: Option<isize>,
    pub mini: Option<crate::arrange::Mini>,
    /// There is something to put back.
    pub can_undo: bool,
}

impl State {
    /// The one Windows calls the main screen.
    pub fn main_screen(&self) -> isize {
        self.desk.iter().find(|d| d.primary).map_or(self.main, |d| d.id)
    }
    pub fn new(cfg: Config, look: os::util::SystemLook) -> State {
        let accent = smooth_core::color::rgb(0x7aa2f7);
        let now = os::util::local_now();
        State {
            pal: Palette::new(true, accent, cfg.look.tint),
            cfg,
            look,
            accent,
            now,
            user: String::new(),
            apps: vec![],
            wins: vec![],
            owner: Default::default(),
            names: Default::default(),
            active: 0,
            attention: Default::default(),
            agents: None,
            tasks: vec![],
            order: vec![],
            taskbar_pins: vec![],
            shortcuts: vec![],
            icons: Default::default(),
            wanted: Default::default(),
            track: None,
            paused: None,
            players: vec![],
            cover: None,
            levels: Default::default(),
            sound: Default::default(),
            mixer: false,
            net: Default::default(),
            battery: None,
            screens: vec![],
            mode: None,
            plans: vec![],
            in_use: Default::default(),
            stats: Default::default(),
            cpu: Default::default(),
            traffic: Default::default(),
            top: vec![],
            notes: vec![],
            notes_denied: false,
            toast: None,
            code: None,
            shot: None,
            volume_until: None,
            tray: vec![],
            weather: None,
            towns: None,
            fonts: vec![],
            events: vec![],
            own: vec![],
            todos: vec![],
            stash: Default::default(),
            screen: Default::default(),
            accounts: vec![],
            found: Default::default(),
            github: vec![],
            update: Update::default(),
            wallpaper: None,
            wallpapers: vec![],
            recent: vec![],
            timer: None,
            tab: Tab::Stash,
            day: Date::of(now),
            month: false,
            drafts: Default::default(),
            field: None,
            results: vec![],
            clips: vec![],
            sort: Sort::All,
            selected: 0,
            screen_day: 0,
            wifi_ask: None,
            switch: vec![],
            monitor: 0,
            main: 0,
            claude_ready: false,
            autostart: false,
            on_desk: OnDesk::default(),
            folders: vec![],
            shelf: None,
            programs: vec![],
            haiku: Haiku::default(),
            desk: vec![],
            seen: vec![],
            layouts: vec![],
            naming: None,
            picked: None,
            mini: None,
            can_undo: false,
        }
    }
    /// Whether Start shows folders.
    pub fn foldered(&self) -> bool {
        self.cfg.search.all_apps && self.cfg.search.folders
    }
    pub fn today(&self) -> Date {
        Date::of(self.now)
    }
    pub fn h24(&self) -> bool {
        use smooth_core::config::Clock;
        match self.cfg.general.clock {
            Clock::Auto => self.look.h24,
            Clock::H24 => true,
            Clock::H12 => false,
        }
    }
    pub fn clock(&self, minutes: i64) -> String {
        smooth_core::date::clock(minutes, self.h24())
    }
    pub fn draft(&self, f: Field) -> &str {
        self.drafts.get(&f).map_or("", |t| t.text.as_str())
    }
    /// The typefaces that match what was typed, first those that begin with it. Before anything is typed, all of them,
    /// after the one of Windows, which has no name.
    pub fn choices(&self) -> Vec<Typeface> {
        let q = plain(self.draft(Field::Fonts));
        if q.is_empty() {
            let own = Typeface { name: String::new(), label: smooth_core::i18n::tr("Like Windows").into() };
            return [own].into_iter().chain(self.fonts.iter().cloned()).collect();
        }
        let at = |t: &Typeface| [&t.label, &t.name].iter().filter_map(|n| plain(n).find(&q)).min();
        let mut v: Vec<_> = self.fonts.iter().filter_map(|t| Some((at(t)? > 0, t))).collect();
        v.sort_by_key(|t| t.0);
        v.into_iter().map(|t| t.1.clone()).collect()
    }
    /// The one among them that Enter takes: the one in use, or the best match.
    pub fn marked(&self) -> Option<Typeface> {
        let v = self.choices();
        v.iter().find(|t| t.name == self.cfg.look.font).or(v.first()).cloned()
    }
    /// Which of the listed clips to begin with: the one copied last. Those kept for good stand above
    /// it. In a search the best is always the first.
    pub fn newest(&self) -> usize {
        let kept = |id: &u64| self.stash.get(*id).is_some_and(|i| i.pinned);
        self.clips.iter().position(|id| !kept(id)).filter(|_| self.draft(Field::Clips).trim().is_empty()).unwrap_or(0)
    }
    /// The picture for an app or file, or nothing yet; a missing one is asked for.
    pub fn icon(&self, key: &str) -> Option<Rc<Bitmap>> {
        let icons = self.icons.borrow();
        match icons.get(key) {
            Some(i) => i.clone(),
            None => {
                self.wanted.borrow_mut().insert(key.to_string());
                None
            }
        }
    }
    /// The app behind a notification. Some programs send theirs under a name of their own.
    pub fn sender(&self, n: &os::notify::Note) -> String {
        let (id, name) = (&n.aumid, &n.app);
        let under = |a: &str| id.strip_prefix(a).is_some_and(|r| r.starts_with('.'));
        let app = self.apps.iter().find(|a| a.id == *id).or_else(|| self.apps.iter().filter(|a| under(&a.id)).max_by_key(|a| a.id.len()));
        app.or_else(|| self.apps.iter().find(|a| !name.is_empty() && a.name == *name)).map_or(id, |a| &a.id).clone()
    }
    pub fn app_name(&self, id: &str) -> String {
        if let Some(a) = self.app(id) {
            return a.name.clone();
        }
        self.names.get(id).cloned().unwrap_or_else(|| os::util::file_stem(id))
    }
    pub fn app(&self, id: &str) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.id == id).or_else(|| Some(&self.programs.iter().find(|p| !p.start && p.app.id == id)?.app))
    }
    /// Whether it is only installed, with nothing in Start to open.
    pub fn no_start(&self, id: &str) -> bool {
        self.programs.iter().any(|p| !p.start && p.app.id == id)
    }
    /// Whether Start shows what was found. In the list of everything the text only makes that shorter.
    pub fn searching(&self) -> bool {
        self.shelf != Some(Shelf::All) && !self.draft(Field::Search).trim().is_empty()
    }
    pub fn pins(&self) -> &[String] {
        self.cfg.bar.pins.as_deref().unwrap_or(&self.taskbar_pins)
    }
    /// Whether the bar of a screen leaves out what is on the others.
    fn own_only(&self, monitor: isize) -> bool {
        let b = &self.cfg.bar;
        b.all_screens && (b.apps_on == AppsOn::Own || b.apps_on == AppsOn::MainAndOwn && monitor != self.main)
    }
    /// The app buttons of one screen.
    pub fn tasks_on(&self, monitor: isize) -> Vec<Task> {
        if !self.own_only(monitor) {
            return self.tasks.clone();
        }
        smooth_core::tasks::only(&self.tasks, monitor == self.main, |h| self.wins.iter().any(|w| w.hwnd == h && w.monitor == monitor))
    }
    /// The apps that are on the bar there, and those under its three dots.
    pub fn tasks_in(&self, ctx: crate::ui::Ctx) -> (Vec<Task>, Vec<Task>) {
        smooth_core::tasks::fit(self.tasks_on(ctx.monitor), ctx.apps)
    }
    /// The windows an app button of that screen stands for, front to back. If they are all elsewhere, those.
    pub fn windows_on(&self, id: &str, monitor: isize) -> Vec<&os::wins::Win> {
        let all: Vec<_> = self.wins.iter().filter(|w| self.owner.get(&w.hwnd).is_some_and(|o| o == id)).collect();
        let own: Vec<_> = all.iter().copied().filter(|w| w.monitor == monitor).collect();
        if own.is_empty() || !self.own_only(monitor) {
            all
        } else {
            own
        }
    }
    pub fn pill(&self) -> Pill {
        self.visitor().unwrap_or_else(|| self.resident())
    }
    /// What takes the pill for a few seconds.
    fn visitor(&self) -> Option<Pill> {
        let now = Instant::now();
        let toast = self.toast.as_ref().map(|t| t.until).filter(|t| *t > now);
        let shot = self.shot.map(|s| s.until).filter(|t| *t > now);
        if self.volume_until.is_some_and(|t| t > now) {
            Some(Pill::Volume)
        } else if shot.is_some() && shot > toast {
            // Of these two whichever came last.
            Some(Pill::Shot)
        } else {
            toast.map(|_| Pill::Toast)
        }
    }
    /// What it goes back to after that.
    pub fn resident(&self) -> Pill {
        let now = Instant::now();
        if self.code.as_ref().is_some_and(|c| c.until > now) {
            Pill::Code
        } else if self.timer.is_some() {
            Pill::Timer
        } else if self.track.as_ref().is_some_and(|t| t.playing) || self.held_until().is_some_and(|t| t > now) {
            Pill::Media
        } else if let Some((start, title)) = self.next_event() {
            Pill::Next(start, title.into())
        } else if !self.busy_agents().is_empty() {
            Pill::Agents
        } else if self.track.is_some() && self.rests_until().is_some_and(|t| t > now) {
            Pill::Media
        } else {
            Pill::Idle
        }
    }
    /// Until when a song that was just paused stays, whatever else there is to tell: the button that
    /// paused it is the one that goes on with it.
    pub fn held_until(&self) -> Option<Instant> {
        Some(self.paused.filter(|_| self.track.is_some())? + Duration::from_secs(30))
    }
    /// Until when the pill still offers a song that was paused.
    pub fn rests_until(&self) -> Option<Instant> {
        Some(self.paused? + os::media::REST)
    }
    /// Something else is in the player, or nothing any more.
    pub fn set_track(&mut self, t: Option<os::media::Track>) {
        self.paused = match (&self.track, &t) {
            (Some(was), Some(now)) if was.app == now.app && !now.playing => {
                if was.playing {
                    Some(Instant::now())
                } else {
                    self.paused
                }
            }
            _ => None,
        };
        self.track = t;
    }
    /// T3 Code, if it is installed.
    pub fn t3(&self) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.name.starts_with("T3 Code"))
    }
    /// The agents that wait for the user, or else those at work, if that is of interest.
    pub fn busy_agents(&self) -> Vec<&Agent> {
        let all = || self.agents.iter().flatten();
        let waiting: Vec<_> = all().filter(|a| a.phase.waits()).collect();
        if waiting.is_empty() && self.cfg.alerts.agents == Agents::All {
            all().filter(|a| a.phase == Phase::Working).collect()
        } else {
            waiting
        }
    }
    /// Does a program want the user?
    pub fn alert(&self, t: &Task) -> bool {
        t.windows.iter().any(|w| self.attention.contains(w)) || !t.windows.is_empty() && self.t3().is_some_and(|a| a.id == t.id) && self.agents.iter().flatten().any(|a| a.phase.waits())
    }
    /// The first event starting within the hour, own ones included.
    fn next_event(&self) -> Option<(i64, &str)> {
        let events = self.events.iter().filter(|e| !e.all_day).map(|e| (e.start, e.title.as_str()));
        // Without a time they are kept at midnight.
        let own = self.own.iter().filter(|e| minutes(e.start) != 0).map(|e| (e.start, e.title.as_str()));
        events.chain(own).filter(|e| (self.now - 300..=self.now + 3600).contains(&e.0)).min_by_key(|e| e.0)
    }
    /// Events of one day, own ones included, in order: start, end, title, place, index of an own event.
    pub fn agenda(&self, day: Date) -> Vec<(i64, i64, String, String, Option<usize>)> {
        let (a, b) = (day.at(0), day.add(1).at(0));
        let mut v: Vec<_> = self
            .events
            .iter()
            .filter(|e| e.start < b && e.end.max(e.start + 1) > a)
            .map(|e| (if e.all_day { a } else { e.start }, if e.all_day { b } else { e.end }, e.title.clone(), e.place.clone(), None))
            .collect();
        v.extend(self.own.iter().enumerate().filter(|(_, e)| e.start >= a && e.start < b).map(|(i, e)| (e.start, e.start, e.title.clone(), String::new(), Some(i))));
        v.sort_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));
        v
    }
    pub fn unread(&self) -> usize {
        self.notes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_second_screen_shows_what_is_on_it() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.main = 1;
        for (hwnd, id, monitor) in [(10, "a", 1), (11, "a", 2), (12, "b", 1)] {
            st.wins.push(os::wins::Win { hwnd, title: "x".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: false, monitor });
            st.owner.insert(hwnd, id.into());
        }
        let task = |id: &str, windows: &[isize], pinned| Task { id: id.into(), windows: windows.to_vec(), pinned };
        st.tasks = vec![task("pin", &[], true), task("a", &[10, 11], false), task("b", &[12], false)];
        let shown = |st: &State, m| st.tasks_on(m).iter().map(|t| format!("{}{}", t.id, t.windows.len())).collect::<Vec<_>>().join(" ");
        let windows = |st: &State, id, m| st.windows_on(id, m).iter().map(|w| w.hwnd).collect::<Vec<_>>();
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "pin0 a2 b1".into()));
        st.cfg.bar.apps_on = AppsOn::MainAndOwn;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "a1".into()));
        assert_eq!((windows(&st, "a", 1), windows(&st, "a", 2)), (vec![10, 11], vec![11]));
        assert_eq!(windows(&st, "b", 2), [12], "better the one elsewhere than a second one");
        st.cfg.bar.apps_on = AppsOn::Own;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a1 b1".into(), "a1".into()));
        // With a single bar nothing may go missing.
        st.cfg.bar.all_screens = false;
        assert_eq!(shown(&st, 1), "pin0 a2 b1");
    }
    #[test]
    fn a_paused_song_leaves_the_pill() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let song = |app: &str, playing| {
            let (title, artist, at) = ("Song".into(), String::new(), Instant::now());
            Some(os::media::Track { app: app.into(), title, artist, cover: None, playing, position: 0.0, duration: 9.0, at, can_next: true, can_prev: true, can_seek: true, sources: 1 })
        };
        // It was paused before Smooth started, maybe days ago.
        st.set_track(song("a", false));
        assert_eq!(st.pill(), Pill::Idle);
        st.set_track(song("a", true));
        assert_eq!(st.pill(), Pill::Media);
        st.set_track(song("a", false));
        st.set_track(song("a", false));
        assert_eq!(st.pill(), Pill::Media, "it can be continued");
        // For a moment not even an appointment takes the button away from under the pointer.
        st.now = 1_000_000;
        st.events = vec![smooth_core::ics::Event { title: "Soon".into(), place: String::new(), start: st.now + 300, end: st.now + 900, all_day: false }];
        assert_eq!(st.pill(), Pill::Media);
        st.paused = Instant::now().checked_sub(Duration::from_secs(31));
        assert!(matches!(st.pill(), Pill::Next(..)));
        st.events.clear();
        st.paused = Instant::now().checked_sub(os::media::REST);
        assert_eq!(st.pill(), Pill::Idle);
        // One player was closed, and Windows goes on with what another one has paused.
        st.set_track(song("a", true));
        st.set_track(song("b", false));
        assert_eq!(st.pill(), Pill::Idle);
        st.set_track(None);
        assert_eq!((st.pill(), st.paused), (Pill::Idle, None));
    }
    #[test]
    fn typefaces_are_found_however_they_are_written() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.fonts = [("Alte Haas Grotesk", ""), ("Comic Sans MS", ""), ("Lucida Sans", ""), ("Sans Serif Collection", ""), ("Yu Gothic", "游ゴシック")]
            .map(|(n, l)| Typeface { name: n.into(), label: if l.is_empty() { n } else { l }.into() })
            .into();
        let mut find = |q: &str| {
            st.drafts.insert(Field::Fonts, TextBox::new(q));
            st.choices().iter().map(|t| t.name.split(' ').next().unwrap()).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(find(" "), " Alte Comic Lucida Sans Yu", "the one of Windows has no name");
        // Those that begin with it are first.
        assert_eq!(find("sans"), "Sans Comic Lucida");
        // The name of the file, and the name that other programs show.
        assert_eq!((find("AlteHaasGroteskRegular"), find("alte-haas")), ("Alte".into(), "Alte".into()));
        assert_eq!((find("yu g"), find("ゴシ")), ("Yu".into(), "Yu".into()));
        assert_eq!(find("nothing"), "");
        assert_eq!(st.marked(), None);
        // Enter keeps the one in use as long as it matches.
        let mut enter = |q: &str| {
            st.drafts.insert(Field::Fonts, TextBox::new(q));
            st.marked().unwrap().name
        };
        assert_eq!((enter(""), enter("sans")), (String::new(), "Sans Serif Collection".into()));
        st.cfg.look.font = "Lucida Sans".into();
        let mut enter = |q: &str| {
            st.drafts.insert(Field::Fonts, TextBox::new(q));
            st.marked().unwrap().name
        };
        assert_eq!((enter(""), enter("sans"), enter("com")), ("Lucida Sans".into(), "Lucida Sans".into(), "Comic Sans MS".to_string()));
    }
    #[test]
    fn a_holiday_lasts_all_day() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        st.events = vec![Event { title: "Holiday".into(), place: String::new(), start: d.at(0), end: d.add(2).at(0), all_day: true }];
        for day in [d, d.add(1)] {
            let v = st.agenda(day);
            assert_eq!((v.len(), v[0].0, v[0].1), (1, day.at(0), day.add(1).at(0)));
        }
        assert!(st.agenda(d.add(2)).is_empty());
    }
    #[test]
    fn the_pill_shows_events_of_your_own() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        let own = |title: &str, start| OwnEvent { title: title.into(), start };
        st.now = d.at(14 * 60 + 30);
        st.own = vec![own("Later", d.at(16 * 60)), own("Dentist", d.at(15 * 60))];
        assert_eq!(st.pill(), Pill::Next(d.at(15 * 60), "Dentist".into()));
        st.events = vec![Event { title: "Call".into(), place: String::new(), start: d.at(14 * 60 + 45), end: d.at(15 * 60), all_day: false }];
        assert_eq!(st.pill(), Pill::Next(d.at(14 * 60 + 45), "Call".into()));
        // One without a time is kept at midnight, and does not start then.
        st.now = d.at(23 * 60 + 30);
        st.own = vec![own("Birthday", d.add(1).at(0))];
        assert_eq!(st.next_event(), None);
    }
}
