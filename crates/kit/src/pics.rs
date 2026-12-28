//! Pictures that load in the background. A view asks for one on every painting; the first time it
//! gets nothing, and the window is painted again once the picture is there.
use crate::win;
use smooth_compose::Bitmap;
use smooth_platform::image::Pixels;
use smooth_platform::util;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

/// Gives the picture of a key, on a worker thread.
pub type Load = fn(&str) -> Option<Pixels>;

/// Waiting to be loaded, the most wanted at the end.
type Queue = Arc<(Mutex<Vec<String>>, Condvar)>;

struct Held {
    pic: Option<Rc<Bitmap>>,
    used: Cell<u64>,
}

pub struct Pics {
    held: RefCell<HashMap<String, Held>>,
    asked: RefCell<HashSet<String>>,
    clock: Cell<u64>,
    bytes: Cell<usize>,
    queue: Queue,
    rx: Receiver<(String, Option<Pixels>)>,
}

/// How much is kept. A screen full of large previews is about a third of it.
const ROOM: usize = 96 << 20;
/// More than this many waiting were scrolled past long ago.
const PATIENCE: usize = 400;

impl Pics {
    pub fn new(load: Load, workers: usize) -> Pics {
        let queue: Queue = Default::default();
        let (tx, rx) = channel();
        for _ in 0..workers {
            let (queue, tx): (Queue, Sender<_>) = (queue.clone(), tx.clone());
            util::thread("pictures", move || loop {
                let key = {
                    let mut q = queue.0.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        match q.pop() {
                            Some(k) => break k,
                            None => q = queue.1.wait(q).unwrap_or_else(|e| e.into_inner()),
                        }
                    }
                };
                let pic = load(&key);
                if tx.send((key, pic)).is_err() {
                    return;
                }
                win::wake_all();
            });
        }
        Pics { held: Default::default(), asked: Default::default(), clock: Cell::new(0), bytes: Cell::new(0), queue, rx }
    }
    pub fn get(&self, key: &str) -> Option<Rc<Bitmap>> {
        self.clock.set(self.clock.get() + 1);
        if let Some(h) = self.held.borrow().get(key) {
            h.used.set(self.clock.get());
            return h.pic.clone();
        }
        let mut q = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
        if self.asked.borrow_mut().insert(key.into()) {
            q.push(key.into());
            if q.len() > PATIENCE {
                let old: Vec<String> = q.drain(..PATIENCE / 4).collect();
                old.iter().for_each(|k| {
                    self.asked.borrow_mut().remove(k);
                });
            }
            self.queue.1.notify_one();
        } else if let Some(i) = q.iter().position(|k| k == key) {
            // Still in sight, so before those that are not.
            let k = q.remove(i);
            q.push(k);
        }
        None
    }
    /// Take in what has arrived. True if there is anything new to show.
    pub fn collect(&self) -> bool {
        let mut any = false;
        while let Ok((key, pic)) = self.rx.try_recv() {
            any = true;
            self.asked.borrow_mut().remove(&key);
            let pic = pic.filter(|p| p.w > 0 && p.h > 0).map(|p| Bitmap::new(p.w, p.h, p.bgra));
            self.bytes.set(self.bytes.get() + pic.as_ref().map_or(0, |p| p.bgra.len()));
            self.clock.set(self.clock.get() + 1);
            if let Some(old) = self.held.borrow_mut().insert(key, Held { pic, used: Cell::new(self.clock.get()) }) {
                self.bytes.set(self.bytes.get() - old.pic.map_or(0, |p| p.bgra.len()));
            }
        }
        if self.bytes.get() > ROOM {
            self.make_room();
        }
        any
    }
    fn make_room(&self) {
        let mut held = self.held.borrow_mut();
        let mut by_age: Vec<(u64, String, usize)> = held.iter().map(|(k, h)| (h.used.get(), k.clone(), h.pic.as_ref().map_or(0, |p| p.bgra.len()))).collect();
        by_age.sort_unstable();
        for (_, k, n) in by_age {
            if self.bytes.get() < ROOM * 3 / 4 {
                break;
            }
            held.remove(&k);
            self.bytes.set(self.bytes.get() - n);
        }
    }
    /// Nothing is being loaded.
    pub fn idle(&self) -> bool {
        self.asked.borrow().is_empty()
    }
    /// Forget a picture, because the file has changed.
    pub fn forget(&self, key: &str) {
        if let Some(old) = self.held.borrow_mut().remove(key) {
            self.bytes.set(self.bytes.get() - old.pic.map_or(0, |p| p.bgra.len()));
        }
    }
}
