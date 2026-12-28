//! A window: glass, painted content, parts that scroll, and what the mouse and the keys do to it.
//!
//! The program is only borrowed while a message is handled. Whatever runs a loop of its own (a
//! menu, dragging, a dialog of Windows) is put off until the borrow has ended, as a job.
use crate::look::{self, Look};
use crate::menu::{self, Item};
use crate::pics::{Load, Pics};
use crate::ui::{Io, Out, Role, Spot, Ui};
use smooth_compose::effect::Effect;
use smooth_compose::glass::{fade, single, span, ui_color};
use smooth_compose::parts::{Caret, Frame};
use smooth_compose::{Gfx, Layer, TextStyle};
use smooth_core::color::{Color, Palette};
use smooth_core::edit::{Move, TextBox};
use smooth_core::{rect, Rect};
use smooth_motion::{Animated, Spring};
use smooth_platform::clipboard::{self, Clip};
use smooth_platform::util::{hwnd, id};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Graphics::Effects::IGraphicsEffectSource;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// An ordinary window with a frame that can be resized.
    Main,
    /// Lies on the desktop, under every other window.
    Widget,
    /// A menu.
    Popup,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub vk: VIRTUAL_KEY,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}
impl Key {
    fn now(vk: u16) -> Key {
        Key { vk: VIRTUAL_KEY(vk), ctrl: held(VK_CONTROL), shift: held(VK_SHIFT), alt: held(VK_MENU) }
    }
    /// This key and no Ctrl, Shift or Alt.
    pub fn plain(&self, vk: VIRTUAL_KEY) -> bool {
        self.vk == vk && !self.ctrl && !self.shift && !self.alt
    }
    /// Ctrl and this letter.
    pub fn ctrl(&self, letter: char) -> bool {
        self.vk.0 == letter as u16 && self.ctrl && !self.shift && !self.alt
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseKind {
    Down,
    /// The pointer moves while the button is held.
    Drag,
    Up,
    Double,
    Right,
    Middle,
}
#[derive(Clone, Debug)]
pub struct Mouse<A> {
    pub kind: MouseKind,
    pub x: f32,
    pub y: f32,
    /// What is under the pointer.
    pub at: Option<A>,
    /// The scrolling part under the pointer, and where inside it.
    pub body: Option<(u32, f32, f64)>,
    pub ctrl: bool,
    pub shift: bool,
}

/// What a program does with its window. Only drawing and reacting to a click are a must.
pub trait App: 'static {
    type A: Clone + PartialEq + 'static;
    fn draw(&self, ui: &mut Ui<Self::A>);
    /// A strip of a part that scrolls. `ui.top` says how far down it begins.
    fn body(&self, _id: u32, _ui: &mut Ui<Self::A>, _top: f64) {}
    /// Something above everything else that has to be dealt with first.
    fn has_over(&self) -> bool {
        false
    }
    fn over(&self, _ui: &mut Ui<Self::A>) {}
    fn act(&mut self, cx: &mut Cx<Self::A>, a: Self::A);
    fn opened(&mut self, _cx: &mut Cx<Self::A>) {}
    /// True if the key was of use.
    fn key(&mut self, _cx: &mut Cx<Self::A>, _k: Key) -> bool {
        false
    }
    /// Something was typed while no field had the keyboard.
    fn typed(&mut self, _cx: &mut Cx<Self::A>, _s: &str) {}
    fn edited(&mut self, _cx: &mut Cx<Self::A>, _field: u32) {}
    /// Enter was pressed in a field.
    fn entered(&mut self, _cx: &mut Cx<Self::A>, _field: u32) {}
    /// A field lost the keyboard; `escaped`: by Esc.
    fn left(&mut self, _cx: &mut Cx<Self::A>, _field: u32, _escaped: bool) {}
    /// True if nothing else should come of it.
    fn mouse(&mut self, _cx: &mut Cx<Self::A>, _m: &Mouse<Self::A>) -> bool {
        false
    }
    fn wheel(&mut self, _cx: &mut Cx<Self::A>, _notches: f32, _ctrl: bool) -> bool {
        false
    }
    fn timer(&mut self, _cx: &mut Cx<Self::A>, _id: usize) {}
    /// A worker has something to say.
    fn woken(&mut self, _cx: &mut Cx<Self::A>) {}
    /// Another copy of the program was started, with these words.
    fn called(&mut self, _cx: &mut Cx<Self::A>, _what: &str) {}
    /// The window came to the front or left it.
    fn activated(&mut self, _cx: &mut Cx<Self::A>, _on: bool) {}
    /// The user has moved or resized it. Position and size in pixels.
    fn placed(&mut self, _cx: &mut Cx<Self::A>, _at: (i32, i32, i32, i32)) {}
    /// The user is moving it: the place it would get, which may be corrected.
    fn moving(&mut self, _cx: &mut Cx<Self::A>, _at: &mut (i32, i32, i32, i32)) {}
    /// The clock was set, or the computer has slept.
    fn clock(&mut self, _cx: &mut Cx<Self::A>) {}
    /// Colours, screens or the desktop picture may be others now.
    fn changed(&mut self, _cx: &mut Cx<Self::A>) {}
    /// Files are dragged over the window (`None`: no longer). The answer: what would become of them.
    fn drag_over(&mut self, _cx: &mut Cx<Self::A>, _d: Option<&crate::drag::Over>) -> crate::drag::Effect {
        crate::drag::Effect::None
    }
    fn dropped(&mut self, _cx: &mut Cx<Self::A>, _d: crate::drag::Over, _e: crate::drag::Effect) {}
    /// Only for menus: the arrow keys are on this item.
    fn steered(&mut self, _cx: &mut Cx<Self::A>, _at: Option<usize>) {}
    /// False to stay.
    fn closing(&mut self, _cx: &mut Cx<Self::A>) -> bool {
        true
    }
    /// The colours to draw with.
    fn palette(&self, look: &Look, kind: Kind) -> Palette {
        if kind == Kind::Widget {
            look.pal
        } else {
            look.page
        }
    }
}

/// Does something outside the borrow, with the window, and may answer with an act.
type Do<A> = Box<dyn FnOnce(isize) -> Option<A>>;
enum Job<A> {
    Menu(Vec<Item<A>>, Option<(f32, f32)>),
    Do(Do<A>),
}

/// What a program can ask of its window while it reacts to something.
pub struct Cx<'a, A> {
    pub io: &'a mut Io,
    pub look: Rc<Look>,
    pub kit: Rc<Kit>,
    pub window: isize,
    pub scale: f32,
    jobs: &'a mut Vec<Job<A>>,
    asks: &'a mut Asks,
    views: &'a HashMap<u32, (Rect, f64, f64)>,
}
#[derive(Default)]
struct Asks {
    draw: bool,
    scroll: Vec<(u32, f64, bool)>,
    turn: Vec<u32>,
    leave: Option<u32>,
    zoom: Option<(f32, f32, f32)>,
}

impl<A> Cx<'_, A> {
    pub fn draw(&mut self) {
        self.asks.draw = true;
    }
    pub fn text(&self, field: u32) -> String {
        self.io.fields.get(&field).map(|t| t.text.clone()).unwrap_or_default()
    }
    pub fn set_text(&mut self, field: u32, s: &str) {
        self.io.fields.insert(field, TextBox::new(s));
        self.asks.draw = true;
    }
    pub fn focus(&mut self, field: Option<u32>) {
        if self.io.focus != field {
            self.asks.leave = self.io.focus;
            self.io.focus = field;
        }
        if field.is_some() {
            let w = self.window;
            self.job(move |_| {
                take_keys(w);
                None
            });
        }
        self.asks.draw = true;
    }
    /// The visible part of a body: where it is, how far it is scrolled, how high it is inside.
    pub fn view(&self, body: u32) -> Option<(Rect, f64, f64)> {
        self.views.get(&body).copied()
    }
    pub fn scroll(&mut self, body: u32, to: f64, glide: bool) {
        self.asks.scroll.push((body, to, glide));
        self.asks.draw = true;
    }
    /// Scroll no further than it takes to see this part.
    pub fn reveal(&mut self, body: u32, y: f64, h: f64) {
        if let Some((r, at, _)) = self.view(body) {
            if y < at {
                self.scroll(body, y, true);
            } else if y + h > at + r.h as f64 {
                self.scroll(body, y + h - r.h as f64, true);
            }
        }
    }
    /// The content of a body is another one now: it fades in from the top.
    pub fn turn(&mut self, body: u32) {
        self.asks.turn.push(body);
        self.asks.draw = true;
    }
    pub fn menu(&mut self, items: Vec<Item<A>>) {
        self.jobs.push(Job::Menu(items, None));
    }
    /// A menu below or beside a place in the window.
    pub fn menu_at(&mut self, x: f32, y: f32, items: Vec<Item<A>>) {
        self.jobs.push(Job::Menu(items, Some((x, y))));
    }
    /// A menu under what was just clicked.
    pub fn menu_below(&mut self, items: Vec<Item<A>>) {
        let at = self.io.under.map(|r| (r.x, r.bottom() + 4.0));
        self.jobs.push(Job::Menu(items, at));
    }
    /// Something with a loop of its own, or that opens windows.
    pub fn job(&mut self, f: impl FnOnce(isize) -> Option<A> + 'static) {
        self.jobs.push(Job::Do(Box::new(f)));
    }
    /// Come back in `ms` milliseconds, once. The same number again starts over.
    pub fn after(&mut self, timer: usize, ms: u32) {
        unsafe { SetTimer(Some(hwnd(self.window)), FIRST + timer, ms, None) };
    }
    pub fn never(&mut self, timer: usize) {
        unsafe {
            let _ = KillTimer(Some(hwnd(self.window)), FIRST + timer);
        }
    }
    pub fn waker(&self) -> Waker {
        Waker(self.window)
    }
    pub fn title(&self, s: &str) {
        unsafe {
            let _ = SetWindowTextW(hwnd(self.window), &HSTRING::from(s));
        }
    }
    pub fn minimize(&self) {
        self.command(SC_MINIMIZE);
    }
    pub fn maximize(&self) {
        self.command(if self.io.maximized { SC_RESTORE } else { SC_MAXIMIZE });
    }
    pub fn close(&self) {
        post(self.window, WM_CLOSE, 0);
    }
    /// Another size, in units of the interface, and another scale for all that is in it.
    pub fn zoom(&mut self, zoom: f32, w: f32, h: f32) {
        self.asks.zoom = Some((zoom, w, h));
    }
    /// Move and resize the window, in pixels.
    pub fn place(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.job(move |win| {
            unsafe {
                let _ = SetWindowPos(hwnd(win), None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            None
        });
    }
    /// Where the window is, in pixels.
    pub fn placed(&self) -> (i32, i32, i32, i32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd(self.window), &mut r);
        }
        (r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
    fn command(&self, c: u32) {
        post(self.window, WM_SYSCOMMAND, c as usize);
    }
}

/// Wakes a window from another thread.
#[derive(Clone, Copy, Debug)]
pub struct Waker(isize);
impl Waker {
    pub fn wake(&self) {
        post(self.0, WAKE, 0);
    }
}

const WAKE: u32 = WM_APP + 1;
/// The screens, the colours or the settings are not what they were.
const CHANGED: u32 = WM_APP + 2;
const FIRST: usize = 100;
const TIP: usize = 1;
const THUMB: usize = 2;

/// All windows of this program. Workers wake them.
static WINDOWS: Mutex<Vec<isize>> = Mutex::new(vec![]);
static WOKEN: AtomicBool = AtomicBool::new(false);
pub fn windows() -> Vec<isize> {
    WINDOWS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
pub(crate) fn wake_all() {
    if !WOKEN.swap(true, SeqCst) {
        windows().iter().for_each(|w| post(*w, WAKE, 1));
    }
}
/// Let every window know that something they share is another one now.
pub fn tell_all() {
    windows().iter().for_each(|w| post(*w, CHANGED, 0));
}
pub fn post(w: isize, m: u32, p: usize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(w)), m, WPARAM(p), LPARAM(0));
    }
}
fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}
/// The keyboard goes to this window.
pub fn take_keys(w: isize) {
    // A test in the background must not get in the way of whoever is at the computer.
    if std::env::var_os("SMOOTH_TEST").is_some() {
        return;
    }
    unsafe {
        if GetForegroundWindow() != hwnd(w) {
            smooth_platform::util::foreground(hwnd(w));
        }
        let _ = SetFocus(Some(hwnd(w)));
    }
}

/// What all windows of the program share.
pub struct Kit {
    pub gfx: Rc<Gfx>,
    pub pics: Pics,
    look: RefCell<Rc<Look>>,
    accent: Cell<Option<Color>>,
    class: HSTRING,
    /// Counts what was loaded, so that every window notices.
    news: Cell<u64>,
    /// Go on without a window.
    pub stay: Cell<bool>,
    accents: (std::sync::mpsc::Sender<Option<Color>>, std::sync::mpsc::Receiver<Option<Color>>),
}
thread_local! {
    static KIT: RefCell<Option<Rc<Kit>>> = const { RefCell::new(None) };
}
/// Only after `start`.
pub fn kit() -> Rc<Kit> {
    KIT.with_borrow(|k| k.clone()).expect("kit::start comes first")
}

impl Kit {
    pub fn look(&self) -> Rc<Look> {
        self.look.borrow().clone()
    }
    fn renew(&self) {
        self.look.replace(Rc::new(Look::read(Some(&self.gfx), self.accent.get())));
    }
    /// Ask for the colour of the desktop picture without waiting for it.
    fn seek_accent(&self) {
        let tx = self.accents.0.clone();
        smooth_platform::util::thread("accent", move || {
            let _ = tx.send(look::find_accent());
            tell_all();
        });
    }
    /// Without a screen, for tests and pictures.
    fn new(class: &str, load: Load, workers: usize) -> Result<Rc<Kit>> {
        let gfx = Gfx::new()?;
        let look = Look::read(Some(&gfx), None);
        Ok(Rc::new(Kit {
            gfx,
            pics: Pics::new(load, workers),
            look: RefCell::new(Rc::new(look)),
            accent: Cell::new(None),
            class: class.into(),
            news: Cell::new(1),
            stay: Cell::new(false),
            accents: std::sync::mpsc::channel(),
        }))
    }
}

/// Get everything ready. The answer has to be kept until the end.
pub fn start(class: &str, load: Load, workers: usize) -> Result<windows::System::DispatcherQueueController> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
        windows::Win32::System::Ole::OleInitialize(None)?;
        let hi = GetModuleHandleW(None)?;
        let name = HSTRING::from(class);
        // The icon in the resources of the program has the number 1.
        let icon = LoadIconW(Some(hi.into()), PCWSTR(1 as _)).unwrap_or_default();
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: hi.into(),
            hIcon: icon,
            lpszClassName: PCWSTR(name.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread());
        }
        let (before, name) = (std::panic::take_hook(), class.to_string());
        std::panic::set_hook(Box::new(move |p| {
            let text = format!("{name} {}\n{p}\n{}\n", env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
            let _ = std::fs::write(smooth_platform::util::data_dir().join(format!("crash-{name}.txt")), text);
            before(p);
        }));
        KIT.set(Some(Kit::new(class, load, workers)?));
        kit().seek_accent();
        // The settings of Smooth, its to-dos and events are files; whoever changes one, all hear of it.
        let dir = smooth_platform::util::data_dir();
        let _ = std::fs::create_dir_all(&dir);
        smooth_platform::util::watch_dir(dir, tell_all);
        Ok(queue)
    }
}
pub fn run() {
    unsafe {
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
/// The end of the program. Everything worth keeping has been written by now.
///
/// Leaving through `main` would let go of the graphics and of what add-ons for the explorer have
/// opened while Windows is already taking the process apart, its thread pool first. That crashes,
/// after the last window is gone, so nobody sees it but the event log.
pub fn finish() -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    unsafe {
        let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), 0);
    }
    std::process::exit(0)
}
/// Speak to a copy of the program that is already running. False if there is none.
pub fn call(class: &str, what: &str) -> bool {
    unsafe {
        let Ok(w) = FindWindowW(&HSTRING::from(class), None) else { return false };
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let b: Vec<u16> = what.encode_utf16().collect();
        let d = COPYDATASTRUCT { dwData: 0x536d, cbData: (b.len() * 2) as u32, lpData: b.as_ptr() as _ };
        let mut answer = 0;
        SendMessageTimeoutW(w, WM_COPYDATA, WPARAM(0), LPARAM(&d as *const _ as isize), SMTO_ABORTIFHUNG, 3000, Some(&mut answer));
        answer == 1
    }
}

pub struct Spec {
    pub kind: Kind,
    pub title: String,
    /// Without the frame, in units of the interface.
    pub size: (f32, f32),
    pub min: (f32, f32),
    /// Top left corner in pixels; `None`: where Windows likes it.
    pub at: Option<(i32, i32)>,
    pub maximized: bool,
    /// Not shown at first.
    pub hidden: bool,
    /// Everything in it larger or smaller than usual.
    pub zoom: f32,
}
impl Default for Spec {
    fn default() -> Self {
        Spec { kind: Kind::Main, title: String::new(), size: (900.0, 600.0), min: (480.0, 320.0), at: None, maximized: false, hidden: false, zoom: 1.0 }
    }
}

/// One strip of a body.
struct Strip<A> {
    layer: Layer,
    out: Out<A>,
}
/// A part that scrolls. It is painted in strips, and only those near the view exist.
struct Body<A> {
    clip: ContainerVisual,
    scroller: ContainerVisual,
    strips: BTreeMap<i64, Strip<A>>,
    hover: Frame,
    thumb: Frame,
    area: Rect,
    total: f64,
    /// Where it is or is on its way to.
    scroll: f64,
    /// What the compositor counts from, in pixels. Its numbers are too coarse for a million rows.
    base: f64,
    /// Pixels below `base`; moves the way the compositor does.
    pos: Animated,
}
const TILE: f32 = 480.0;

impl<A: Clone + PartialEq> Body<A> {
    fn new(gfx: &Rc<Gfx>, host: &ContainerVisual, area: Rect, total: f64, k: f32, c: &Palette) -> Result<Body<A>> {
        let comp = &gfx.compositor;
        let clip = comp.CreateContainerVisual()?;
        clip.SetClip(&comp.CreateInsetClip()?)?;
        let scroller = comp.CreateContainerVisual()?;
        clip.Children()?.InsertAtTop(&scroller)?;
        let hover = Frame::new(gfx, (area.w * k, 8e6), 0.0, c.glow)?;
        scroller.Children()?.InsertAtTop(&hover.visual)?;
        let thumb = Frame::new(gfx, (area.w * k, area.h * k), 0.0, c.faint)?;
        clip.Children()?.InsertAtTop(&thumb.visual)?;
        host.Children()?.InsertAtTop(&clip)?;
        let b = Body { clip, scroller, strips: BTreeMap::new(), hover, thumb, area, total, scroll: 0.0, base: 0.0, pos: Animated::new(0.0) };
        b.place(k)?;
        Ok(b)
    }
    fn place(&self, k: f32) -> Result<()> {
        let a = px(self.area, k);
        self.clip.SetOffset(Vector3 { X: a.x, Y: a.y, Z: 0.0 })?;
        self.clip.SetSize(Vector2 { X: a.w, Y: a.h })?;
        self.hover.visual.SetSize(Vector2 { X: a.w, Y: 8e6 })?;
        self.thumb.visual.SetSize(Vector2 { X: a.w, Y: a.h })
    }
    fn limit(&self) -> f64 {
        (self.total - self.area.h as f64).max(0.0)
    }
    fn go(&mut self, k: f32, to: f64, spring: Option<Spring>) -> Result<()> {
        let to = to.clamp(0.0, self.limit());
        self.scroll = to;
        let target = (to * k as f64).round();
        if (target - self.base).abs() > 400_000.0 {
            // Count from here. Nobody can follow a jump this wide anyway.
            self.base = target;
            for (i, s) in &self.strips {
                s.layer.visual.SetOffset(Vector3 { X: 0.0, Y: (*i as f64 * tile(k) as f64 - self.base) as f32, Z: 0.0 })?;
            }
            self.pos = Animated::new(0.0);
            return smooth_compose::parts::glide(&self.scroller, 0.0, 0.0, None);
        }
        let now = Instant::now();
        let to = (target - self.base) as f32;
        let at = self.pos.value(now);
        // Of a long way only the end is shown.
        let far = self.area.h * k * 1.4;
        if (to - at).abs() > far {
            self.pos = Animated::new(to - far * (to - at).signum());
        }
        let from = self.pos.value(now);
        let v = self.pos.go(now, to, spring);
        match spring {
            Some(s) if !self.pos.settled(now) => {
                let c = self.scroller.Compositor()?;
                let x = c.CreateSpringScalarAnimation()?;
                x.SetDampingRatio(s.zeta)?;
                x.SetPeriod(span(s.period()))?;
                x.SetInitialValue(&single(-from)?)?;
                x.SetInitialVelocity(-v)?;
                x.SetFinalValue(&single(-to)?)?;
                self.scroller.StartAnimation(h!("Offset.Y"), &x)
            }
            _ => smooth_compose::parts::glide(&self.scroller, 0.0, -to, None),
        }
    }
    /// The bar at the right edge.
    fn mark(&self, k: f32, wide: bool, spring: Option<Spring>, time: Duration) -> Result<()> {
        match self.thumb_rect() {
            Some(t) => {
                let w = if wide { 7.0 } else { 3.5 };
                self.thumb.go(px(rect(self.area.w - w - 3.0, t.y, w, t.h), k), w * k / 2.0, spring, time)
            }
            None => self.thumb.hide(Duration::ZERO),
        }
    }
    /// Where the bar can be taken hold of, inside the area.
    fn thumb_rect(&self) -> Option<Rect> {
        let limit = self.limit();
        if limit <= 0.5 {
            return None;
        }
        let room = self.area.h - 8.0;
        let h = (room as f64 * self.area.h as f64 / self.total).max(28.0) as f32;
        Some(rect(self.area.w - 13.0, 4.0 + (room - h) * (self.scroll / limit) as f32, 13.0, h))
    }
    fn strip_at(&self, k: f32, y: f64) -> Option<(i64, &Strip<A>, f32)> {
        let t = tile(k) as f64 / k as f64;
        let i = (y / t).floor() as i64;
        self.strips.get(&i).map(|s| (i, s, (y - i as f64 * t) as f32))
    }
}
/// Height of a strip in whole pixels.
fn tile(k: f32) -> f32 {
    (TILE * k).round()
}
fn px(r: Rect, k: f32) -> Rect {
    let (x, y) = ((r.x * k).round(), (r.y * k).round());
    rect(x, y, (r.right() * k).round() - x, (r.bottom() * k).round() - y)
}

/// The window itself, or what lies above it.
struct Surface<A> {
    root: ContainerVisual,
    paint: Layer,
    hover: Frame,
    bodies: HashMap<u32, Body<A>>,
    out: Out<A>,
}
impl<A: Clone + PartialEq> Surface<A> {
    fn new(gfx: &Rc<Gfx>, host: &ContainerVisual, c: &Palette) -> Result<Surface<A>> {
        let root = gfx.compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        let paint = gfx.layer()?;
        root.Children()?.InsertAtTop(&paint.visual)?;
        let hover = Frame::new(gfx, (8e3, 8e3), 0.0, c.glow)?;
        root.Children()?.InsertAtTop(&hover.visual)?;
        host.Children()?.InsertAtTop(&root)?;
        Ok(Surface { root, paint, hover, bodies: HashMap::new(), out: Out::default() })
    }
}

/// Where a click goes.
#[derive(Clone, PartialEq)]
struct Hit<A> {
    /// In the window.
    r: Rect,
    act: Option<A>,
    role: Role,
    glow: Option<f32>,
    tip: Option<String>,
    body: Option<u32>,
    over: bool,
}

enum Grab {
    None,
    /// The button went down here.
    Press,
    /// Selecting text.
    Text(u32),
    /// The bar of a body, and where on it.
    Thumb(u32, f32),
    /// The program looks after it.
    App,
}

struct Win<T: App> {
    w: isize,
    kind: Kind,
    app: T,
    kit: Rc<Kit>,
    look: Rc<Look>,
    pal: Palette,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    back: SpriteVisual,
    tint: SpriteVisual,
    host: ContainerVisual,
    base: Surface<T::A>,
    over: Option<Surface<T::A>>,
    caret: Option<Caret>,
    tip: Option<Layer>,
    io: Io,
    /// Pixels for one unit of the interface.
    k: f32,
    zoom: f32,
    min: (f32, f32),
    hover: Option<Hit<T::A>>,
    pressed: Option<Hit<T::A>>,
    grab: Grab,
    /// The bar of this body is wide because the pointer is there.
    wide: Option<u32>,
    tracking: bool,
    news: u64,
    jobs: Vec<Job<T::A>>,
    asks: Asks,
    views: HashMap<u32, (Rect, f64, f64)>,
    high: Option<u16>,
    /// Where the window was taken hold of.
    held: (i32, i32),
}

/// Tell a menu which item the arrow keys are on.
pub(crate) fn send_key(w: isize, at: Option<usize>) {
    unsafe { SendMessageW(hwnd(w), STEER, Some(WPARAM(at.map_or(0, |i| i + 1))), None) };
}
const STEER: u32 = WM_APP + 4;

/// What the window procedure knows of a window.
trait Handler {
    fn handle(&self, w: HWND, m: u32, p: WPARAM, l: LPARAM) -> Option<LRESULT>;
    fn over(&self, d: Option<&crate::drag::Over>) -> crate::drag::Effect;
    fn landed(&self, d: crate::drag::Over, e: crate::drag::Effect);
}
thread_local! {
    static HANDLERS: RefCell<HashMap<isize, Rc<dyn Handler>>> = RefCell::new(HashMap::new());
}
fn handler(w: isize) -> Option<Rc<dyn Handler>> {
    HANDLERS.try_with(|h| h.try_borrow().ok()?.get(&w).cloned()).ok().flatten()
}
pub(crate) fn drag_over(w: isize, d: Option<&crate::drag::Over>) -> crate::drag::Effect {
    handler(w).map_or(crate::drag::Effect::None, |h| h.over(d))
}
pub(crate) fn dropped(w: isize, d: crate::drag::Over, e: crate::drag::Effect) {
    if let Some(h) = handler(w) {
        h.landed(d, e);
    }
}

unsafe extern "system" fn proc(w: HWND, m: u32, p: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(h) = handler(id(w)) {
        if let Some(r) = h.handle(w, m, p, l) {
            return r;
        }
    }
    if m == WM_NCDESTROY {
        let gone = HANDLERS.with_borrow_mut(|h| h.remove(&id(w)));
        let left = {
            let mut all = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
            all.retain(|x| *x != id(w));
            all.len()
        };
        if gone.is_some() && left == 0 && !kit().stay.get() {
            unsafe { PostQuitMessage(0) };
        }
        drop(gone);
    }
    unsafe { DefWindowProcW(w, m, p, l) }
}

/// Open a window. It is painted before it is shown.
pub fn open<T: App>(app: T, s: Spec) -> Result<isize> {
    unsafe {
        let kit = kit();
        let hi = GetModuleHandleW(None)?;
        let (style, ex) = match s.kind {
            Kind::Main => (WS_OVERLAPPEDWINDOW, WINDOW_EX_STYLE(0)),
            Kind::Widget => (WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE),
            Kind::Popup => (WS_POPUP, WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST),
        };
        let (x, y) = s.at.unwrap_or((CW_USEDEFAULT, CW_USEDEFAULT));
        let w = CreateWindowExW(ex | WS_EX_NOREDIRECTIONBITMAP, &kit.class, &HSTRING::from(&s.title), style, x, y, 100, 100, None, None, Some(hi.into()), None)?;
        let k = GetDpiForWindow(w) as f32 / 96.0 * kit.look().cfg.general.size.factor() * s.zoom;
        let on = BOOL(1);
        let _ = DwmSetWindowAttribute(w, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as _, 4);
        if s.kind == Kind::Widget {
            let _ = DwmSetWindowAttribute(w, DWMWA_EXCLUDED_FROM_PEEK, &on as *const _ as _, 4);
        }
        let round = if s.kind == Kind::Widget { DWMWCP_DONOTROUND } else { DWMWCP_ROUND };
        let _ = DwmSetWindowAttribute(w, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
        let size = ((s.size.0 * k).round() as i32, (s.size.1 * k).round() as i32);
        let win = match Win::new(id(w), s.kind, app, kit, k, s.min, s.zoom) {
            Ok(v) => v,
            Err(e) => {
                let _ = DestroyWindow(w);
                return Err(e);
            }
        };
        let win: Rc<dyn Handler> = Rc::new(Shell(RefCell::new(win)));
        HANDLERS.with_borrow_mut(|h| h.insert(id(w), win));
        WINDOWS.lock().unwrap_or_else(|e| e.into_inner()).push(id(w));
        // Now that somebody answers, the frame is worked out again.
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        let border = if s.kind == Kind::Main { frame(w) * 2 } else { 0 };
        let _ = SetWindowPos(w, None, 0, 0, size.0 + border, size.1 + border / 2, flags);
        crate::drag::accept(id(w));
        SendMessageW(w, OPENED, None, None);
        if !s.hidden {
            let how = match s.kind {
                Kind::Main if s.maximized => SW_SHOWMAXIMIZED,
                Kind::Main => SW_SHOW,
                _ => SW_SHOWNOACTIVATE,
            };
            let _ = ShowWindow(w, how);
            if s.kind == Kind::Main {
                take_keys(id(w));
            }
            if s.kind == Kind::Widget {
                sink(w);
            }
        }
        Ok(id(w))
    }
}
const OPENED: u32 = WM_APP + 3;

/// To the bottom, right above the desktop.
fn sink(w: HWND) {
    unsafe {
        let _ = SetWindowPos(w, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}
thread_local! {
    /// "Show desktop" is on, and the widgets have been brought up above it.
    static AFLOAT: Cell<bool> = const { Cell::new(false) };
}
/// Widgets stay in sight when Windows shows the desktop. It does that by putting the desktop above all windows.
pub fn keep_widgets_up() {
    unsafe extern "system" fn front(_: HWINEVENTHOOK, _: u32, w: HWND, _: i32, _: i32, _: u32, _: u32) {
        let mut b = [0u16; 32];
        let n = unsafe { GetClassNameW(w, &mut b) }.max(0) as usize;
        let desk = matches!(String::from_utf16_lossy(&b[..n]).as_str(), "Progman" | "WorkerW");
        let widgets: Vec<HWND> = windows().into_iter().map(hwnd).filter(|h| is_widget(*h)).collect();
        if desk == AFLOAT.get() || widgets.contains(&w) {
            return;
        }
        // Clicking the desktop makes it the front window too, but leaves the others above it.
        let raised = desk && widgets.first().is_some_and(|x| above(w, *x));
        if desk && !raised {
            return;
        }
        AFLOAT.set(desk);
        for x in widgets {
            unsafe {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOSENDCHANGING;
                let _ = SetWindowPos(x, Some(if desk { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, flags);
                if !desk {
                    let _ = SetWindowPos(x, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
                }
            }
        }
    }
    unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(front), 0, 0, WINEVENT_OUTOFCONTEXT) };
}
fn is_widget(w: HWND) -> bool {
    unsafe { GetWindowLongW(w, GWL_STYLE) as u32 & WS_POPUP.0 != 0 && GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 }
}
/// Is `a` above `b`?
fn above(a: HWND, b: HWND) -> bool {
    let mut w = b;
    for _ in 0..5000 {
        match unsafe { GetWindow(w, GW_HWNDPREV) } {
            Ok(x) if x == a => return true,
            Ok(x) => w = x,
            Err(_) => return false,
        }
    }
    false
}

/// How thick the invisible frame around a window is.
fn frame(w: HWND) -> i32 {
    unsafe {
        let d = GetDpiForWindow(w);
        GetSystemMetricsForDpi(SM_CXSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d)
    }
}

/// Lets the program run without holding the window during jobs.
struct Shell<T: App>(RefCell<Win<T>>);

impl<T: App> Shell<T> {
    /// Do something with the window, then what came of it.
    fn with<R>(&self, f: impl FnOnce(&mut Win<T>) -> R) -> Option<R> {
        let mut w = self.0.try_borrow_mut().ok()?;
        let r = f(&mut w);
        w.settle();
        let jobs = std::mem::take(&mut w.jobs);
        let (win, k) = (w.w, w.k);
        drop(w);
        self.run(jobs, win, k);
        Some(r)
    }
    /// Apart from `with`, because that one is made anew for every closure it gets.
    fn run(&self, jobs: Vec<Job<T::A>>, win: isize, k: f32) {
        for j in jobs {
            let act = match j {
                Job::Menu(items, at) => {
                    let at = at.map(|(x, y)| unsafe {
                        let mut p = POINT { x: (x * k).round() as i32, y: (y * k).round() as i32 };
                        let _ = ClientToScreen(hwnd(win), &mut p);
                        (p.x, p.y)
                    });
                    menu::run(win, items, at)
                }
                Job::Do(f) => f(win),
            };
            if let Some(a) = act {
                self.with(|w| w.act(a));
            }
        }
    }
}

impl<T: App> Handler for Shell<T> {
    fn over(&self, d: Option<&crate::drag::Over>) -> crate::drag::Effect {
        self.with(|w| {
            let local = d.map(|d| w.localise(d));
            w.cx(|a, cx| a.drag_over(cx, local.as_ref()))
        })
        .unwrap_or(crate::drag::Effect::None)
    }
    fn landed(&self, d: crate::drag::Over, e: crate::drag::Effect) {
        self.with(|w| {
            let d = w.localise(&d);
            w.cx(|a, cx| a.dropped(cx, d, e))
        });
    }
    fn handle(&self, h: HWND, m: u32, p: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let zero = Some(LRESULT(0));
        let (lx, ly) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32);
        match m {
            WM_NCCALCSIZE if p.0 != 0 => {
                let kind = self.0.try_borrow().map(|w| w.kind).unwrap_or(Kind::Main);
                if kind != Kind::Main {
                    return zero;
                }
                // Keep the frame on three sides: Windows resizes with it. The top belongs to us.
                unsafe {
                    let c = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
                    let top = c.rgrc[0].top;
                    let r = DefWindowProcW(h, m, p, l);
                    if r.0 != 0 {
                        return Some(r);
                    }
                    c.rgrc[0].top = top + if IsZoomed(h).as_bool() { frame(h) } else { 0 };
                }
                zero
            }
            WM_NCHITTEST => {
                let r = unsafe { DefWindowProcW(h, m, p, l) };
                if r.0 != HTCLIENT as isize {
                    return Some(r);
                }
                let w = self.0.try_borrow().ok()?;
                let mut pt = POINT { x: lx, y: ly };
                unsafe {
                    let _ = ScreenToClient(h, &mut pt);
                }
                Some(LRESULT(w.zone(pt) as isize))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_PAINT => {
                unsafe {
                    let _ = ValidateRect(Some(h), None);
                }
                self.with(|w| w.paint());
                zero
            }
            STEER => {
                self.with(|w| w.cx(|a, cx| a.steered(cx, p.0.checked_sub(1))));
                zero
            }
            OPENED => {
                self.with(|w| {
                    w.resized();
                    w.cx(|a, cx| a.opened(cx));
                });
                self.with(|w| w.paint());
                zero
            }
            WM_SIZE => {
                if p.0 != SIZE_MINIMIZED as usize {
                    self.with(|w| {
                        w.resized();
                        w.paint();
                    });
                }
                zero
            }
            WM_ENTERSIZEMOVE => {
                let (x, y) = smooth_platform::util::cursor();
                self.with(|w| {
                    let at = w.cx(|_, cx| cx.placed());
                    w.held = (x - at.0, y - at.1);
                });
                None
            }
            WM_EXITSIZEMOVE => {
                self.with(|w| {
                    w.placed();
                });
                None
            }
            WM_WINDOWPOSCHANGING => {
                let w = self.0.try_borrow().ok()?;
                if w.kind == Kind::Widget && !AFLOAT.get() {
                    unsafe {
                        let q = &mut *(l.0 as *mut WINDOWPOS);
                        q.hwndInsertAfter = HWND_BOTTOM;
                    }
                }
                None
            }
            WM_MOVING => {
                let r = unsafe { &mut *(l.0 as *mut RECT) };
                let (x, y) = smooth_platform::util::cursor();
                let mut at = (r.left, r.top, r.right - r.left, r.bottom - r.top);
                self.with(|w| {
                    if w.kind == Kind::Widget {
                        // Counted from the pointer, or every correction would be added to the last.
                        (at.0, at.1) = (x - w.held.0, y - w.held.1);
                    }
                    w.cx(|a, cx| a.moving(cx, &mut at))
                });
                *r = RECT { left: at.0, top: at.1, right: at.0 + at.2, bottom: at.1 + at.3 };
                Some(LRESULT(1))
            }
            WM_NCRBUTTONUP if self.0.try_borrow().is_ok_and(|w| w.kind == Kind::Widget) => {
                let mut pt = POINT { x: lx, y: ly };
                unsafe {
                    let _ = ScreenToClient(h, &mut pt);
                }
                self.with(|w| {
                    let e = w.mouse(MouseKind::Right, pt.x, pt.y);
                    w.cx(|a, cx| a.mouse(cx, &e))
                });
                zero
            }
            WM_TIMECHANGE => {
                self.with(|w| w.cx(|a, cx| a.clock(cx)));
                zero
            }
            // The computer is awake again.
            WM_POWERBROADCAST if p.0 == 0x12 => {
                self.with(|w| w.cx(|a, cx| a.clock(cx)));
                Some(LRESULT(1))
            }
            WM_GETMINMAXINFO => {
                let w = self.0.try_borrow().ok()?;
                unsafe {
                    let i = &mut *(l.0 as *mut MINMAXINFO);
                    i.ptMinTrackSize = POINT { x: (w.min.0 * w.k) as i32, y: (w.min.1 * w.k) as i32 };
                }
                zero
            }
            WM_DPICHANGED => {
                self.with(|w| w.rescale((p.0 & 0xffff) as f32 / 96.0));
                unsafe {
                    let r = &*(l.0 as *const RECT);
                    let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                self.with(|w| w.paint());
                zero
            }
            WM_ACTIVATE => {
                self.with(|w| w.active((p.0 & 0xffff) as u32 != WA_INACTIVE));
                None
            }
            WM_MOUSEACTIVATE => {
                let w = self.0.try_borrow().ok()?;
                (w.kind != Kind::Main).then_some(LRESULT(MA_NOACTIVATE as isize))
            }
            WM_MOUSEMOVE => {
                self.with(|w| w.moved(lx, ly));
                zero
            }
            WM_NCMOUSEMOVE => {
                let mut pt = POINT { x: lx, y: ly };
                unsafe {
                    let _ = ScreenToClient(h, &mut pt);
                }
                self.with(|w| if p.0 as u32 == HTMAXBUTTON { w.moved(pt.x, pt.y) } else { w.gone() });
                None
            }
            WM_MOUSELEAVE => {
                self.with(|w| w.gone());
                zero
            }
            WM_NCMOUSELEAVE => {
                self.with(|w| w.gone());
                None
            }
            WM_NCLBUTTONDOWN if p.0 as u32 == HTMAXBUTTON => zero,
            WM_NCLBUTTONUP if p.0 as u32 == HTMAXBUTTON => {
                let big = unsafe { IsZoomed(h).as_bool() };
                post(id(h), WM_SYSCOMMAND, if big { SC_RESTORE } else { SC_MAXIMIZE } as usize);
                zero
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                self.with(|w| w.down(lx, ly, m == WM_LBUTTONDBLCLK));
                zero
            }
            WM_LBUTTONUP => {
                self.with(|w| w.up(lx, ly));
                zero
            }
            WM_RBUTTONUP => {
                self.with(|w| {
                    let e = w.mouse(MouseKind::Right, lx, ly);
                    w.cx(|a, cx| a.mouse(cx, &e))
                });
                zero
            }
            WM_MBUTTONUP => {
                self.with(|w| {
                    let e = w.mouse(MouseKind::Middle, lx, ly);
                    w.cx(|a, cx| a.mouse(cx, &e))
                });
                zero
            }
            WM_XBUTTONUP => {
                let k = Key::now(if p.0 >> 16 == 1 { VK_XBUTTON1.0 } else { VK_XBUTTON2.0 });
                self.with(|w| w.cx(|a, cx| a.key(cx, k)));
                Some(LRESULT(1))
            }
            WM_CAPTURECHANGED => {
                self.with(|w| {
                    if !matches!(w.grab, Grab::None) && l.0 != w.w {
                        w.let_go();
                    }
                });
                zero
            }
            WM_MOUSEWHEEL => {
                let mut pt = POINT { x: lx, y: ly };
                unsafe {
                    let _ = ScreenToClient(h, &mut pt);
                }
                self.with(|w| w.wheel(pt.x, pt.y, (p.0 >> 16) as i16 as f32 / 120.0, p.0 & 8 != 0));
                zero
            }
            WM_SETCURSOR if (l.0 & 0xffff) as u32 == HTCLIENT => {
                let w = self.0.try_borrow().ok()?;
                let c = w.cursor()?;
                unsafe { SetCursor(LoadCursorW(None, c).ok()) };
                Some(LRESULT(1))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => self.with(|w| w.key(Key::now(p.0 as u16))).filter(|used| *used).map(|_| LRESULT(0)),
            WM_CHAR => {
                self.with(|w| w.char(p.0 as u16));
                zero
            }
            WM_SYSCHAR if p.0 as u16 != b' ' as u16 => zero,
            WM_IME_STARTCOMPOSITION => {
                self.with(|w| w.place_ime());
                None
            }
            WM_TIMER => {
                unsafe {
                    let _ = KillTimer(Some(h), p.0);
                }
                self.with(|w| match p.0 {
                    TIP => w.show_tip(),
                    THUMB => w.thin(),
                    n => w.cx(|a, cx| a.timer(cx, n - FIRST)),
                });
                zero
            }
            WAKE => {
                WOKEN.store(false, SeqCst);
                self.with(|w| {
                    if w.kit.pics.collect() {
                        w.kit.news.set(w.kit.news.get() + 1);
                    }
                    if w.news != w.kit.news.get() {
                        w.news = w.kit.news.get();
                        w.asks.draw = true;
                    }
                    if p.0 == 0 {
                        w.cx(|a, cx| a.woken(cx));
                    }
                });
                zero
            }
            CHANGED | WM_DISPLAYCHANGE => {
                self.with(|w| w.renew(m == WM_DISPLAYCHANGE));
                zero
            }
            WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
                self.with(|w| {
                    if m == WM_SETTINGCHANGE && p.0 as u32 == SPI_SETDESKWALLPAPER.0 {
                        w.kit.seek_accent();
                    }
                    w.renew(true);
                });
                None
            }
            WM_FONTCHANGE => {
                self.with(|w| {
                    w.kit.gfx.shared.fonts_changed();
                    w.renew(true);
                });
                zero
            }
            WM_COPYDATA => {
                let d = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
                if d.dwData != 0x536d || d.cbData > 1 << 20 || d.cbData > 0 && d.lpData.is_null() {
                    return None;
                }
                let s = if d.cbData == 0 { String::new() } else { String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(d.lpData as *const u16, d.cbData as usize / 2) }) };
                self.with(|w| w.cx(|a, cx| a.called(cx, &s)));
                Some(LRESULT(1))
            }
            WM_CLOSE => {
                if self.with(|w| w.cx(|a, cx| a.closing(cx))) != Some(false) {
                    crate::drag::refuse(id(h));
                    unsafe {
                        let _ = DestroyWindow(h);
                    }
                }
                zero
            }
            _ => None,
        }
    }
}

impl<T: App> Win<T> {
    fn new(w: isize, kind: Kind, app: T, kit: Rc<Kit>, k: f32, min: (f32, f32), zoom: f32) -> Result<Win<T>> {
        let c = &kit.gfx.compositor;
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd(w), false)? };
        let full = Vector2 { X: 1.0, Y: 1.0 };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(full)?;
        target.SetRoot(&root)?;
        let (back, tint) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        for v in [&back, &tint] {
            v.SetRelativeSizeAdjustment(full)?;
            root.Children()?.InsertAtTop(v)?;
        }
        let host = c.CreateContainerVisual()?;
        host.SetRelativeSizeAdjustment(full)?;
        root.Children()?.InsertAtTop(&host)?;
        let look = kit.look();
        let pal = app.palette(&look, kind);
        let base = Surface::new(&kit.gfx, &host, &pal)?;
        let mut v = Win {
            w,
            kind,
            app,
            look,
            pal,
            _target: target,
            root,
            back,
            tint,
            host,
            base,
            over: None,
            caret: None,
            tip: None,
            io: Io { active: kind != Kind::Main, ..Default::default() },
            k,
            zoom,
            min,
            hover: None,
            pressed: None,
            grab: Grab::None,
            wide: None,
            tracking: false,
            news: kit.news.get(),
            jobs: vec![],
            asks: Asks::default(),
            views: HashMap::new(),
            high: None,
            held: (0, 0),
            kit,
        };
        v.dress()?;
        Ok(v)
    }
    /// Glass and tint in the colours of the moment.
    fn dress(&mut self) -> Result<()> {
        let c = &self.kit.gfx.compositor;
        let p = &self.pal;
        let live = self.look.live.then(|| glass(c, p.dark)).and_then(|b| b.ok());
        match live {
            Some(b) => self.back.SetBrush(&b)?,
            None => self.back.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?,
        }
        let t = c.CreateLinearGradientBrush()?;
        t.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        t.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        t.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(p.tint.0))?)?;
        t.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(p.tint.1))?)?;
        self.tint.SetBrush(&t)?;
        let dark = BOOL(p.dark as i32);
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd(self.w), DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        }
        Ok(())
    }
    fn renew(&mut self, sure: bool) {
        while let Ok(a) = self.kit.accents.1.try_recv() {
            self.kit.accent.set(a);
            self.kit.renew();
        }
        if sure || self.kit.look().stale() {
            self.kit.renew();
        }
        let look = self.kit.look();
        if !Rc::ptr_eq(&look, &self.look) {
            self.look = look;
            self.pal = self.app.palette(&self.look, self.kind);
            let _ = self.dress();
            self.rebuild();
        }
        self.kit.gfx.recover();
        self.cx(|a, cx| a.changed(cx));
        self.asks.draw = true;
    }
    /// The parts that are made for one size and one set of colours.
    fn rebuild(&mut self) {
        let old = std::mem::take(&mut self.views);
        let _ = self.host.Children().and_then(|c| c.RemoveAll());
        (self.over, self.caret, self.tip, self.hover) = (None, None, None, None);
        if let Ok(b) = Surface::new(&self.kit.gfx, &self.host, &self.pal) {
            self.base = b;
        }
        // Go on where the lists were.
        self.asks.scroll.extend(old.into_iter().map(|(i, (_, at, _))| (i, at, false)));
        self.asks.draw = true;
    }
    fn rescale(&mut self, dpi: f32) {
        let k = dpi * self.look.cfg.general.size.factor() * self.zoom;
        if self.k != k {
            self.k = k;
            self.rebuild();
        }
    }
    fn resized(&mut self) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd(self.w), &mut r);
            self.io.maximized = IsZoomed(hwnd(self.w)).as_bool();
        }
        self.io.size = (r.right as f32 / self.k, r.bottom as f32 / self.k);
        if self.kind == Kind::Widget {
            let _ = self.round(r.right as f32, r.bottom as f32);
        }
        self.asks.draw = true;
    }
    fn round(&self, w: f32, h: f32) -> Result<()> {
        let c = self.kit.gfx.compositor.CreateRectangleClip()?;
        c.SetRight(w)?;
        c.SetBottom(h)?;
        let q = Vector2 { X: RADIUS * self.k, Y: RADIUS * self.k };
        c.SetTopLeftRadius(q)?;
        c.SetTopRightRadius(q)?;
        c.SetBottomLeftRadius(q)?;
        c.SetBottomRightRadius(q)?;
        self.root.SetClip(&c)
    }
    fn placed(&mut self) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd(self.w), &mut r);
        }
        self.cx(|a, cx| a.placed(cx, (r.left, r.top, r.right - r.left, r.bottom - r.top)));
    }
    fn active(&mut self, on: bool) {
        if self.kind == Kind::Main {
            self.io.active = on;
        }
        if !on && self.kind == Kind::Widget {
            if let Some(f) = self.io.focus.take() {
                self.cx(|a, cx| a.left(cx, f, false));
            }
        }
        self.cx(|a, cx| a.activated(cx, on));
        self.asks.draw = true;
    }

    fn cx<R>(&mut self, f: impl FnOnce(&mut T, &mut Cx<T::A>) -> R) -> R {
        let mut cx = Cx { io: &mut self.io, look: self.look.clone(), kit: self.kit.clone(), window: self.w, scale: self.k, jobs: &mut self.jobs, asks: &mut self.asks, views: &self.views };
        let r = f(&mut self.app, &mut cx);
        while let Some(old) = cx.asks.leave.take() {
            self.app.left(&mut cx, old, false);
        }
        r
    }
    fn act(&mut self, a: T::A) {
        self.cx(|app, cx| app.act(cx, a));
        self.asks.draw = true;
    }
    /// Ask Windows for a chance to paint. It comes when nothing else is to be done.
    fn settle(&mut self) {
        if let Some((zoom, w, h)) = self.asks.zoom.take() {
            self.zoom = zoom;
            self.rescale(unsafe { GetDpiForWindow(hwnd(self.w)) } as f32 / 96.0);
            let (w, h) = ((w * self.k).round() as i32, (h * self.k).round() as i32);
            self.jobs.push(Job::Do(Box::new(move |win| {
                unsafe {
                    let _ = SetWindowPos(hwnd(win), None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
                None
            })));
        }
        if self.asks.draw {
            unsafe {
                let _ = RedrawWindow(Some(hwnd(self.w)), None, None, RDW_INTERNALPAINT);
            }
        }
    }

    // ---- painting

    fn paint(&mut self) {
        self.asks.draw = false;
        if let Err(e) = self.try_paint() {
            // The graphics device is gone: with a new one everything is painted again.
            if self.kit.gfx.recover() {
                self.rebuild();
            } else if cfg!(debug_assertions) {
                eprintln!("painting: {e}");
            }
        }
    }
    fn try_paint(&mut self) -> Result<()> {
        let (w, h) = self.io.size;
        if w < 1.0 || h < 1.0 {
            return Ok(());
        }
        let k = self.k;
        {
            let (app, io, pal) = (&self.app, &self.io, self.pal);
            let out = &mut self.base.out;
            self.base.paint.paint(w, h, k, |p| {
                let mut ui = Ui::new(p, pal, io, w, h);
                app.draw(&mut ui);
                *out = ui.out;
            })?;
        }
        let modal = self.app.has_over();
        if modal {
            let fresh = self.over.is_none();
            if fresh {
                self.over = Some(Surface::new(&self.kit.gfx, &self.host, &self.pal)?);
            }
            let s = self.over.as_mut().unwrap();
            let (app, io, pal) = (&self.app, &self.io, self.pal);
            let out = &mut s.out;
            s.paint.paint(w, h, k, |p| {
                let mut ui = Ui::new(p, pal, io, w, h);
                app.over(&mut ui);
                *out = ui.out;
            })?;
            if fresh {
                fade(&s.root, Some(0.0), 1.0, self.look.motion.popover(), Duration::ZERO)?;
            }
        } else if let Some(s) = self.over.take() {
            let _ = self.host.Children()?.Remove(&s.root);
            self.hover = None;
        }
        let asked = std::mem::take(&mut self.asks.scroll);
        let turned = std::mem::take(&mut self.asks.turn);
        for over in [false, true] {
            self.bodies(over, &asked, &turned)?;
        }
        self.place_caret()?;
        self.look_under();
        Ok(())
    }
    fn bodies(&mut self, over: bool, asked: &[(u32, f64, bool)], turned: &[u32]) -> Result<()> {
        let k = self.k;
        let s = if over { self.over.as_mut() } else { Some(&mut self.base) };
        let Some(s) = s else { return Ok(()) };
        let want = s.out.bodies.clone();
        let views = &mut self.views;
        let root = &s.root;
        s.bodies.retain(|id, b| {
            let keep = want.iter().any(|w| w.0 == *id);
            if !keep {
                let _ = root.Children().and_then(|c| c.Remove(&b.clip));
                views.remove(id);
            }
            keep
        });
        for (id, area, total) in want {
            let fresh = !s.bodies.contains_key(&id);
            if fresh {
                s.bodies.insert(id, Body::new(&self.kit.gfx, &s.root, area, total, k, &self.pal)?);
            }
            let b = s.bodies.get_mut(&id).unwrap();
            if b.area != area {
                if b.area.w != area.w {
                    b.strips.values().for_each(|s| {
                        let _ = b.scroller.Children().and_then(|c| c.Remove(&s.layer.visual));
                    });
                    b.strips.clear();
                }
                b.area = area;
                b.place(k)?;
            }
            b.total = total;
            let turn = turned.contains(&id);
            let to = asked.iter().rev().find(|a| a.0 == id);
            let (at, glide) = to.map_or((b.scroll, false), |a| (a.1, a.2));
            if to.is_some() || at > b.limit() {
                b.go(k, at, self.look.motion.follow().filter(|_| glide && !fresh && !turn).map(|s| Spring::new(s.omega, 1.0)))?;
            }
            Self::strips(&self.app, &self.io, &self.kit.gfx, self.pal, id, b, k, true)?;
            if turn {
                fade(&b.clip, Some(0.0), 1.0, self.look.motion.content_in(), Duration::ZERO)?;
            }
            let here = self.io.pointer.is_some_and(|(x, y)| area.contains(x, y));
            if here {
                b.mark(k, self.wide == Some(id), None, Duration::ZERO)?;
            } else if to.is_none() {
                b.thumb.hide(Duration::ZERO)?;
            }
            views.insert(id, (area, b.scroll, total));
        }
        Ok(())
    }
    /// Paint the strips that show or soon will. `again`: also those that exist.
    #[allow(clippy::too_many_arguments)]
    fn strips(app: &T, io: &Io, gfx: &Rc<Gfx>, pal: Palette, id: u32, b: &mut Body<T::A>, k: f32, again: bool) -> Result<()> {
        let t = tile(k) as f64;
        let now = Instant::now();
        let (at, to) = (b.base + b.pos.value(now) as f64, b.base + b.pos.target() as f64);
        let high = b.area.h as f64 * k as f64;
        let last = ((b.total * k as f64 / t).ceil() as i64 - 1).max(0);
        // A little more below than above: that is where people go.
        let (from, until) = (((at.min(to) - 40.0) / t).floor() as i64, ((at.max(to) + high + t * 0.35) / t).floor() as i64);
        let (from, until) = (from.clamp(0, last), until.clamp(0, last));
        let kids = b.scroller.Children()?;
        b.strips.retain(|i, s| {
            let keep = (from - !again as i64..=until + !again as i64).contains(i);
            if !keep {
                let _ = kids.Remove(&s.layer.visual);
            }
            keep
        });
        for i in from..=until {
            let have = b.strips.contains_key(&i);
            if have && !again {
                continue;
            }
            if !have {
                b.strips.insert(i, Strip { layer: gfx.layer()?, out: Out::default() });
            }
            let s = b.strips.get_mut(&i).unwrap();
            let h = tile(k) / k - 0.01 / k;
            let top = i as f64 * t / k as f64;
            let (w, out) = (b.area.w, &mut s.out);
            s.layer.paint(w, h, k, |p| {
                let mut ui = Ui::new(p, pal, io, w, h);
                app.body(id, &mut ui, top);
                *out = ui.out;
            })?;
            if !have {
                s.layer.visual.SetOffset(Vector3 { X: 0.0, Y: (i as f64 * t - b.base) as f32, Z: 0.0 })?;
                kids.InsertAtBottom(&s.layer.visual)?;
            }
        }
        Ok(())
    }
    fn scroll_to(&mut self, id: u32, to: f64, glide: bool) {
        let spring = self.look.motion.follow().filter(|_| glide).map(|s| Spring::new(s.omega, 1.0));
        let k = self.k;
        let surface = if self.over.as_ref().is_some_and(|s| s.bodies.contains_key(&id)) { self.over.as_mut() } else { Some(&mut self.base) };
        let Some(b) = surface.and_then(|s| s.bodies.get_mut(&id)) else { return };
        if to.clamp(0.0, b.limit()) == b.scroll {
            return;
        }
        let r = b.go(k, to, spring).and_then(|_| Self::strips(&self.app, &self.io, &self.kit.gfx, self.pal, id, b, k, false)).and_then(|_| b.mark(k, self.wide == Some(id), spring, Duration::ZERO));
        if r.is_err() {
            self.asks.draw = true;
        }
        self.views.insert(id, (b.area, b.scroll, b.total));
        self.hide_tip();
        unsafe { SetTimer(Some(hwnd(self.w)), THUMB, 900, None) };
        self.look_under();
        let _ = self.place_caret();
    }
    /// The caret of the field in use, wherever it is. In pixels of the window, and the area it must stay in.
    fn caret_at(&self) -> Option<Rect> {
        self.io.focus?;
        for s in [self.over.as_ref(), Some(&self.base)].into_iter().flatten() {
            if let Some(r) = s.out.caret {
                return Some(px(r, self.k));
            }
            for b in s.bodies.values() {
                for (i, st) in &b.strips {
                    let Some(r) = st.out.caret else { continue };
                    let y = b.area.y as f64 + *i as f64 * tile(self.k) as f64 / self.k as f64 - b.scroll + r.y as f64;
                    if y >= b.area.y as f64 && y + r.h as f64 <= b.area.bottom() as f64 {
                        return Some(px(rect(b.area.x + r.x, y as f32, r.w, r.h), self.k));
                    }
                }
            }
        }
        None
    }
    fn place_caret(&mut self) -> Result<()> {
        match self.caret_at() {
            Some(r) => {
                if self.caret.is_none() {
                    let c = Caret::new(&self.kit.gfx, self.pal.accent)?;
                    self.host.Children()?.InsertAtTop(&c.visual)?;
                    self.caret = Some(c);
                }
                self.caret.as_ref().unwrap().place(r)?;
            }
            None => {
                if let Some(c) = self.caret.take() {
                    self.host.Children()?.Remove(&c.visual)?;
                }
            }
        }
        Ok(())
    }
    fn place_ime(&self) {
        let Some(r) = self.caret_at() else { return };
        unsafe {
            let c = ImmGetContext(hwnd(self.w));
            if !c.is_invalid() {
                let _ = ImmSetCompositionWindow(c, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: POINT { x: r.x as i32, y: r.y as i32 }, rcArea: Default::default() });
                let _ = ImmReleaseContext(hwnd(self.w), c);
            }
        }
    }

    // ---- the pointer

    fn hit(&self, x: f32, y: f32) -> Option<Hit<T::A>> {
        let (s, over) = match &self.over {
            Some(s) => (s, true),
            None => (&self.base, false),
        };
        let make = |p: &Spot<T::A>, r: Rect, body| Hit { r, act: p.act.clone(), role: p.role, glow: p.glow, tip: p.tip.clone(), body, over };
        for (id, area, _) in s.out.bodies.iter().rev() {
            let Some(b) = s.bodies.get(id).filter(|_| area.contains(x, y)) else { continue };
            let (bx, by) = (x - area.x, (y - area.y) as f64 + b.scroll);
            let (i, st, sy) = b.strip_at(self.k, by)?;
            let top = i as f64 * tile(self.k) as f64 / self.k as f64;
            return st.out.spots.iter().rev().find(|p| p.r.contains(bx, sy)).map(|p| make(p, rect(area.x + p.r.x, (area.y as f64 + top - b.scroll) as f32 + p.r.y, p.r.w, p.r.h), Some(*id)));
        }
        s.out.spots.iter().rev().find(|p| p.r.contains(x, y)).map(|p| make(p, p.r, None))
    }
    /// The body under the pointer, and where in it.
    fn body_at(&self, x: f32, y: f32) -> Option<(u32, f32, f64)> {
        let s = self.over.as_ref().unwrap_or(&self.base);
        s.out.bodies.iter().rev().find(|b| b.1.contains(x, y)).and_then(|b| Some((b.0, x - b.1.x, (y - b.1.y) as f64 + s.bodies.get(&b.0)?.scroll)))
    }
    fn dip(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.k, y as f32 / self.k)
    }
    fn mouse(&self, kind: MouseKind, x: i32, y: i32) -> Mouse<T::A> {
        let (x, y) = self.dip(x, y);
        Mouse { kind, x, y, at: self.hit(x, y).and_then(|h| h.act), body: self.body_at(x, y), ctrl: held(VK_CONTROL), shift: held(VK_SHIFT) }
    }
    fn localise(&self, d: &crate::drag::Over) -> crate::drag::Over {
        let mut p = POINT { x: d.screen.0, y: d.screen.1 };
        unsafe {
            let _ = ScreenToClient(hwnd(self.w), &mut p);
        }
        let (x, y) = self.dip(p.x, p.y);
        crate::drag::Over { x, y, body: self.body_at(x, y), ..d.clone() }
    }
    /// What Windows should take a place for.
    fn zone(&self, p: POINT) -> u32 {
        let (x, y) = self.dip(p.x, p.y);
        let (w, _) = self.io.size;
        if self.kind == Kind::Main && !self.io.maximized && y < 6.0 {
            return if x < 12.0 {
                HTTOPLEFT
            } else if x > w - 12.0 {
                HTTOPRIGHT
            } else {
                HTTOP
            };
        }
        match self.hit(x, y) {
            Some(h) if h.role == Role::Max && self.over.is_none() => HTMAXBUTTON,
            Some(_) => HTCLIENT,
            None if self.over.is_none() && self.base.out.handles.iter().any(|r| r.contains(x, y)) && self.body_at(x, y).is_none() => HTCAPTION,
            None => HTCLIENT,
        }
    }
    fn cursor(&self) -> Option<PCWSTR> {
        let (x, y) = self.io.pointer?;
        if let Grab::Text(_) = self.grab {
            return Some(IDC_IBEAM);
        }
        let s = self.over.as_ref().unwrap_or(&self.base);
        if s.out.sizers.iter().any(|r| r.contains(x, y)) {
            return Some(IDC_SIZEWE);
        }
        self.hit(x, y).filter(|h| matches!(h.role, Role::Field(_))).map(|_| IDC_IBEAM)
    }
    fn moved(&mut self, x: i32, y: i32) {
        if !self.tracking {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd(self.w), dwHoverTime: 0 };
            self.tracking = unsafe { TrackMouseEvent(&mut t).is_ok() };
        }
        let at = self.dip(x, y);
        if self.io.pointer == Some(at) {
            return;
        }
        self.io.pointer = Some(at);
        match self.grab {
            Grab::Text(f) => self.caret_from(f, at.0, at.1, true),
            Grab::Thumb(id, off) => {
                let s = self.over.as_ref().unwrap_or(&self.base);
                if let Some((b, t)) = s.bodies.get(&id).and_then(|b| Some((b, b.thumb_rect()?))) {
                    let room = (b.area.h - 8.0 - t.h).max(1.0);
                    let to = ((at.1 - b.area.y - 4.0 - off) / room) as f64 * b.limit();
                    self.scroll_to(id, to, false);
                }
            }
            Grab::App => {
                let e = self.mouse(MouseKind::Drag, x, y);
                self.cx(|a, cx| a.mouse(cx, &e));
            }
            Grab::Press | Grab::None => {}
        }
        self.look_under();
    }
    fn gone(&mut self) {
        self.tracking = false;
        if matches!(self.grab, Grab::None) {
            self.io.pointer = None;
            self.look_under();
        }
    }
    /// Light up what is under the pointer.
    fn look_under(&mut self) {
        let now = self.io.pointer.filter(|_| matches!(self.grab, Grab::None | Grab::Press)).and_then(|(x, y)| self.hit(x, y));
        let k = self.k;
        let m = self.look.motion;
        let body = self.io.pointer.and_then(|(x, y)| self.body_at(x, y));
        // The bar of a list shows while the pointer is over the list, and grows when it gets near.
        let near = match (&self.grab, body) {
            (Grab::Thumb(id, _), _) => Some(*id),
            (_, Some((id, x, _))) => self.views.get(&id).filter(|v| x > v.0.w - 13.0).map(|_| id),
            _ => None,
        };
        self.wide = near;
        for s in [Some(&self.base), self.over.as_ref()].into_iter().flatten() {
            for (id, b) in &s.bodies {
                let _ = if body.is_some_and(|x| x.0 == *id) || near == Some(*id) { b.mark(k, near == Some(*id), m.feedback(), m.content_in()) } else { b.thumb.hide(m.content_in()) };
            }
        }
        let same = match (&now, &self.hover) {
            (Some(a), Some(b)) => a == b,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let spot = now.as_ref().filter(|h| h.glow.is_some());
        for (over, s) in [(false, Some(&self.base)), (true, self.over.as_ref())] {
            let Some(s) = s else { continue };
            let mine = spot.filter(|h| h.over == over);
            let _ = match mine.filter(|h| h.body.is_none()) {
                Some(h) => s.hover.go(px(h.r, k), h.glow.unwrap_or(0.0) * k, m.feedback(), m.content_in()),
                None => s.hover.hide(m.content_out()),
            };
            for (id, b) in &s.bodies {
                let _ = match mine.filter(|h| h.body == Some(*id)) {
                    Some(h) => {
                        let y = ((h.r.y - b.area.y) as f64 + b.scroll) * k as f64 - b.base;
                        let r = px(rect(h.r.x - b.area.x, 0.0, h.r.w, h.r.h), k);
                        // In a list the light should be where the pointer is, not on its way there.
                        b.hover.go(rect(r.x, y.round() as f32, r.w, r.h), h.glow.unwrap_or(0.0) * k, None, m.content_in())
                    }
                    None => b.hover.hide(m.content_out()),
                };
            }
        }
        let tip = now.as_ref().and_then(|h| h.tip.as_ref()).is_some();
        let again = self.hover.as_ref().and_then(|h| h.tip.as_ref()) == now.as_ref().and_then(|h| h.tip.as_ref());
        self.hover = now;
        if !again {
            self.hide_tip();
        }
        if tip && !again {
            unsafe { SetTimer(Some(hwnd(self.w)), TIP, 550, None) };
        }
    }
    /// Nothing has moved for a while.
    fn thin(&mut self) {
        let body = self.io.pointer.and_then(|(x, y)| self.body_at(x, y)).map(|b| b.0);
        for s in [Some(&self.base), self.over.as_ref()].into_iter().flatten() {
            for (id, b) in &s.bodies {
                if body != Some(*id) {
                    let _ = b.thumb.hide(self.look.motion.content_in());
                }
            }
        }
    }
    fn show_tip(&mut self) {
        let Some((r, t)) = self.hover.as_ref().and_then(|h| Some((h.r, h.tip.clone()?))) else { return };
        if !matches!(self.grab, Grab::None) {
            return;
        }
        let mut show = || -> Result<()> {
            let l = self.kit.gfx.layer()?;
            let (w, h) = (self.kit.gfx.shared.measure(&t, 12.0, 400, None).0.min(360.0).ceil() + 18.0, 25.0);
            let p = self.pal;
            l.paint(w, h, self.k, |q| {
                let a = rect(0.0, 0.0, w, h);
                q.fill(a, 8.0, p.solid);
                q.fill(a, 8.0, p.raised.alpha(p.raised.a * 0.4));
                q.stroke(a, 8.0, 1.0, p.line);
                q.text(&t, a.inset(9.0, 0.0), TextStyle { size: 12.0, weight: 400, align: smooth_compose::Align::Center, color: p.text, wrap: false });
            })?;
            let (ww, wh) = self.io.size;
            let y = if r.bottom() + 6.0 + h < wh { r.bottom() + 6.0 } else { r.y - h - 6.0 };
            let x = (r.cx() - w / 2.0).clamp(4.0, (ww - w - 4.0).max(4.0));
            l.visual.SetOffset(Vector3 { X: (x * self.k).round(), Y: (y * self.k).round(), Z: 0.0 })?;
            fade(&l.visual, Some(0.0), 1.0, self.look.motion.content_in(), Duration::ZERO)?;
            self.host.Children()?.InsertAtTop(&l.visual)?;
            self.tip = Some(l);
            Ok(())
        };
        let _ = show();
    }
    fn hide_tip(&mut self) {
        unsafe {
            let _ = KillTimer(Some(hwnd(self.w)), TIP);
        }
        if let Some(t) = self.tip.take() {
            let _ = self.host.Children().and_then(|c| c.Remove(&t.visual));
        }
    }
    fn down(&mut self, x: i32, y: i32, double: bool) {
        self.hide_tip();
        let (dx, dy) = self.dip(x, y);
        self.io.pointer = Some((dx, dy));
        if self.kind == Kind::Main && !self.io.active {
            take_keys(self.w);
        }
        unsafe { SetCapture(hwnd(self.w)) };
        // The bar of a list comes before what is in the list.
        if let Some((id, bx, by)) = self.body_at(dx, dy) {
            let s = self.over.as_ref().unwrap_or(&self.base);
            if let Some((b, t)) = s.bodies.get(&id).and_then(|b| Some((b, b.thumb_rect()?))).filter(|(_, t)| bx >= t.x) {
                let my = (by - b.scroll) as f32;
                if t.contains(bx, my) {
                    self.grab = Grab::Thumb(id, my - t.y);
                } else {
                    let page = b.area.h as f64 * 0.9;
                    let to = b.scroll + if my < t.y { -page } else { page };
                    self.scroll_to(id, to, true);
                }
                return;
            }
        }
        let hit = self.hit(dx, dy);
        if let Some(Role::Field(f)) = hit.as_ref().map(|h| h.role) {
            if self.io.focus != Some(f) {
                self.cx(|_, cx| cx.focus(Some(f)));
            }
            if double {
                if let Some(t) = self.io.fields.get_mut(&f) {
                    t.select_all();
                }
                self.asks.draw = true;
            } else {
                self.caret_from(f, dx, dy, held(VK_SHIFT));
                self.grab = Grab::Text(f);
            }
            return;
        }
        if self.io.focus.is_some() {
            self.cx(|_, cx| cx.focus(None));
        }
        let e = self.mouse(if double { MouseKind::Double } else { MouseKind::Down }, x, y);
        if self.cx(|a, cx| a.mouse(cx, &e)) {
            self.grab = Grab::App;
            return;
        }
        if let Some(h) = hit {
            let s = if h.over { self.over.as_ref() } else { Some(&self.base) };
            if let Some(f) = s.and_then(|s| h.body.map_or(Some(&s.hover), |b| s.bodies.get(&b).map(|b| &b.hover))) {
                let _ = f.squeeze(1.5 * self.k, self.look.motion.feedback());
            }
            self.pressed = Some(h);
            self.grab = Grab::Press;
        }
    }
    fn up(&mut self, x: i32, y: i32) {
        let was = std::mem::replace(&mut self.grab, Grab::None);
        let pressed = self.pressed.take();
        if self.kind != Kind::Popup {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        match was {
            Grab::App => {
                let e = self.mouse(MouseKind::Up, x, y);
                self.cx(|a, cx| a.mouse(cx, &e));
            }
            Grab::Press => {
                let (dx, dy) = self.dip(x, y);
                let now = self.hit(dx, dy);
                for s in [Some(&self.base), self.over.as_ref()].into_iter().flatten() {
                    let _ = s.hover.squeeze(0.0, self.look.motion.bounce());
                    s.bodies.values().for_each(|b| {
                        let _ = b.hover.squeeze(0.0, self.look.motion.bounce());
                    });
                }
                if let (Some(a), Some(b)) = (pressed, now) {
                    if a.act == b.act && a.r == b.r {
                        if let Some(act) = a.act {
                            self.io.under = Some(a.r);
                            self.act(act);
                            self.io.under = None;
                        }
                    }
                }
            }
            _ => {}
        }
        self.look_under();
    }
    /// Something else has taken the mouse.
    fn let_go(&mut self) {
        let was = std::mem::replace(&mut self.grab, Grab::None);
        self.pressed = None;
        if let (Grab::App, Some((x, y))) = (was, self.io.pointer) {
            let e = self.mouse(MouseKind::Up, (x * self.k) as i32, (y * self.k) as i32);
            self.cx(|a, cx| a.mouse(cx, &e));
        }
    }
    fn wheel(&mut self, x: i32, y: i32, notches: f32, ctrl: bool) {
        if self.cx(|a, cx| a.wheel(cx, notches, ctrl)) {
            return;
        }
        let (x, y) = self.dip(x, y);
        let Some((id, ..)) = self.body_at(x, y) else { return };
        let Some((_, at, _)) = self.views.get(&id) else { return };
        let mut lines = 3u32;
        unsafe {
            let _ = SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut _ as _), Default::default());
        }
        let step = if lines > 100 { self.io.size.1 * 0.8 } else { lines as f32 * 34.0 };
        self.scroll_to(id, at - (notches * step) as f64, true);
    }

    // ---- the keyboard

    /// Put the caret where the pointer is.
    fn caret_from(&mut self, f: u32, x: f32, y: f32, select: bool) {
        let _ = y;
        let mut found = None;
        for s in [self.over.as_ref(), Some(&self.base)].into_iter().flatten() {
            let here = s.out.edits.iter().map(|e| (e.0, e.1.x, e.2));
            let there = s.bodies.values().flat_map(|b| b.strips.values().flat_map(|t| t.out.edits.iter().map(|e| (e.0, b.area.x + e.1.x, e.2))));
            found = here.chain(there).find(|e| e.0 == f);
            if found.is_some() {
                break;
            }
        }
        let (Some((_, left, size)), Some(t)) = (found, self.io.fields.get_mut(&f)) else { return };
        let at = self.kit.gfx.shared.char_at(&t.text, size, 400, x - left);
        t.place(at, select);
        self.asks.draw = true;
    }
    fn key(&mut self, k: Key) -> bool {
        self.hide_tip();
        if let Some(f) = self.io.focus {
            if self.edit_key(f, k) {
                return true;
            }
        }
        self.cx(|a, cx| a.key(cx, k))
    }
    fn edit_key(&mut self, f: u32, k: Key) -> bool {
        let t = self.io.fields.entry(f).or_default();
        let before = t.text.clone();
        let word = k.ctrl;
        match k.vk {
            VK_LEFT if !k.alt => t.go(if word { Move::WordLeft } else { Move::Left }, k.shift),
            VK_RIGHT if !k.alt => t.go(if word { Move::WordRight } else { Move::Right }, k.shift),
            VK_HOME => t.go(Move::Start, k.shift),
            VK_END => t.go(Move::End, k.shift),
            VK_BACK => t.delete(if word { Move::WordLeft } else { Move::Left }),
            VK_DELETE => t.delete(if word { Move::WordRight } else { Move::Right }),
            VK_RETURN if !k.ctrl && !k.alt => {
                self.cx(|a, cx| a.entered(cx, f));
                return true;
            }
            VK_ESCAPE => {
                self.io.focus = None;
                self.cx(|a, cx| a.left(cx, f, true));
                self.asks.draw = true;
                return true;
            }
            _ if k.ctrl('A') => t.select_all(),
            _ if k.ctrl('C') || k.ctrl('X') => {
                let s = t.selected();
                // Nothing marked here: it may be about something else in the window.
                if s.is_empty() {
                    return false;
                }
                clipboard::write(self.w, &Clip::Text(s));
                if k.ctrl('X') {
                    t.delete(Move::Left);
                }
            }
            _ if k.ctrl('V') => {
                let Some(Clip::Text(s)) = clipboard::read(self.w) else { return false };
                t.insert(&s);
            }
            _ => return false,
        }
        let changed = self.io.fields.get(&f).is_some_and(|t| t.text != before);
        if changed {
            self.cx(|a, cx| a.edited(cx, f));
        }
        self.asks.draw = true;
        true
    }
    fn char(&mut self, c: u16) {
        // Signs beyond the first 65536 come in two halves.
        let s = match (self.high.take(), c) {
            (_, 0xd800..=0xdbff) => {
                self.high = Some(c);
                return;
            }
            (Some(h), 0xdc00..=0xdfff) => String::from_utf16_lossy(&[h, c]),
            _ => String::from_utf16_lossy(&[c]),
        };
        if s.chars().any(|c| c.is_control()) || held(VK_CONTROL) && !held(VK_MENU) {
            return;
        }
        match self.io.focus {
            Some(f) => {
                self.io.fields.entry(f).or_default().insert(&s);
                self.cx(|a, cx| a.edited(cx, f));
                self.asks.draw = true;
            }
            None => self.cx(|a, cx| a.typed(cx, &s)),
        }
    }
}

/// How round widgets are.
pub const RADIUS: f32 = 22.0;

/// What is behind the window, blurred, with some of the colour that the blur takes put back.
fn glass(c: &Compositor, dark: bool) -> Result<CompositionBrush> {
    let behind = c.CreateHostBackdropBrush()?;
    let src = CompositionEffectSourceParameter::Create(h!("behind"))?;
    let fx = Effect::saturation(src.cast::<IGraphicsEffectSource>()?, if dark { 1.55 } else { 1.35 });
    let b = c.CreateEffectFactory(&fx)?.CreateBrush()?;
    b.SetSourceParameter(h!("behind"), &behind)?;
    b.cast()
}

/// Paint a window into a picture, without a screen. `back`: what stands in for the glass.
pub fn picture<T: App>(app: &T, io: &Io, kind: Kind, w: f32, h: f32, k: f32) -> Result<smooth_platform::image::Pixels> {
    let kit = kit();
    let look = kit.look();
    let pal = app.palette(&look, kind);
    let (pw, ph) = ((w * k).round() as u32, (h * k).round() as u32);
    let paint = || {
        kit.gfx.offscreen(pw, ph, k, |p| {
            let all = rect(0.0, 0.0, w, h);
            let q = if kind == Kind::Widget { RADIUS } else { 8.0 };
            p.fill(all, q, pal.solid);
            p.fill_gradient(all, q, &[(0.0, pal.tint.0), (1.0, pal.tint.1)], false);
            let mut ui = Ui::new(p, pal, io, w, h);
            app.draw(&mut ui);
            for (id, r, _) in std::mem::take(&mut ui.out.bodies) {
                ui.p.clip(r);
                ui.p.inner(r, |p| app.body(id, &mut Ui::new(p, pal, io, r.w, r.h), 0.0));
                ui.p.unclip();
            }
            if app.has_over() {
                app.over(&mut ui);
                for (id, r, _) in std::mem::take(&mut ui.out.bodies) {
                    ui.p.clip(r);
                    ui.p.inner(r, |p| app.body(id, &mut Ui::new(p, pal, io, r.w, r.h), 0.0));
                    ui.p.unclip();
                }
            }
        })
    };
    // The first time asks for the pictures, the second shows them.
    paint()?;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        if !kit.pics.collect() && kit.pics.idle() {
            break;
        }
    }
    Ok(smooth_platform::image::Pixels { w: pw, h: ph, bgra: paint()? })
}
