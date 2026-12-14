//! The daemon: one process for what every plugin script did.
//!
//! One thread owns all state and handles one message at a time: events from
//! the bar (a receive thread forwards them), timer callbacks and the results of
//! work that may block (Accessibility calls, `aerospace`, `networksetup`,
//! `tailscale`), which runs on short-lived threads and reports back. So a hung
//! app or a slow tool never stalls the bar, and no handler needs a lock.

use std::collections::{BinaryHeap, HashMap};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use mb_conf::{Settings, Theme};
use sbar::{Bar, Batch, Event};

use crate::popup::Popups;

pub(crate) type Job = Box<dyn FnOnce(&mut Daemon) + Send>;

pub(crate) enum Msg {
    Event(Event),
    Call(Job),
}

/// Callbacks due at a time, delivered to the loop as messages.
#[derive(Clone)]
pub(crate) struct Timers {
    inner: Arc<(Mutex<TimerQueue>, Condvar)>,
}

struct TimerQueue {
    heap: BinaryHeap<TimerEntry>,
    seq: u64,
}

struct TimerEntry {
    at: Instant,
    seq: u64,
    job: Job,
}

impl PartialEq for TimerEntry {
    fn eq(&self, o: &Self) -> bool {
        self.at == o.at && self.seq == o.seq
    }
}
impl Eq for TimerEntry {}
impl PartialOrd for TimerEntry {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for TimerEntry {
    // Earliest first out of a max-heap; same instant: first scheduled first.
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.at.cmp(&self.at).then(o.seq.cmp(&self.seq))
    }
}

impl Timers {
    fn start(tx: Sender<Msg>) -> Timers {
        let t = Timers {
            inner: Arc::new((
                Mutex::new(TimerQueue {
                    heap: BinaryHeap::new(),
                    seq: 0,
                }),
                Condvar::new(),
            )),
        };
        let inner = t.inner.clone();
        std::thread::Builder::new()
            .name("timers".into())
            .spawn(move || {
                let (lock, cv) = &*inner;
                let mut q = lock.lock().unwrap();
                loop {
                    let now = Instant::now();
                    match q.heap.peek().map(|e| e.at) {
                        Some(at) if at <= now => {
                            let e = q.heap.pop().unwrap();
                            if tx.send(Msg::Call(e.job)).is_err() {
                                return;
                            }
                        }
                        Some(at) => q = cv.wait_timeout(q, at - now).unwrap().0,
                        None => q = cv.wait(q).unwrap(),
                    }
                }
            })
            .expect("timer thread");
        t
    }

    pub(crate) fn after(&self, d: Duration, job: Job) {
        let (lock, cv) = &*self.inner;
        let mut q = lock.lock().unwrap();
        q.seq += 1;
        let seq = q.seq;
        q.heap.push(TimerEntry {
            at: Instant::now() + d,
            seq,
            job,
        });
        cv.notify_one();
    }
}

/// Network throughput needs the previous counters (the shell kept them in /tmp).
pub(crate) struct NetPrev {
    pub rx: u64,
    pub tx: u64,
    pub at: Instant,
}

pub struct Daemon {
    pub(crate) bar: Arc<Bar>,
    pub(crate) settings: Settings,
    pub(crate) theme: Theme,
    pub(crate) helper: String,
    pub(crate) tx: Sender<Msg>,
    pub(crate) timers: Timers,
    pub(crate) cpu: mb_sys::cpu::CpuSampler,
    pub(crate) net_prev: Option<NetPrev>,
    /// stat_bar's last drawn height per item: an unchanged one is not redrawn.
    pub(crate) stat_h: HashMap<String, i32>,
    pub(crate) popups: Popups,
    /// Popup rows the daemon added, and what a click on each does.
    pub(crate) rows: HashMap<String, crate::popup::RowAction>,
    /// Items armed by a first click, waiting for a second (volume).
    pub(crate) armed: HashMap<String, (u64, Instant)>,
    pub(crate) arm_seq: u64,
    pub(crate) menus_busy: bool,
    pub(crate) menus_again: bool,
    pub(crate) spaces_busy: bool,
    pub(crate) miccam: Option<mb_native::miccam::State>,
    /// The VM item's last look at the VMs, and its menu.
    pub(crate) vm: crate::vms::VmState,
    /// clawd's menu: the clawd it hangs from, what it shows.
    pub(crate) cm: crate::clawd_menu::ClawdMenu,
    pub(crate) clawd: Option<mb_clawd::Clawd>,
    pub(crate) bar_missing: u32,
}

impl Daemon {
    pub(crate) fn new(
        bar: Arc<Bar>,
        settings: Settings,
        theme: Theme,
        helper: String,
    ) -> (Daemon, Receiver<Msg>) {
        let (tx, rx) = channel();
        let timers = Timers::start(tx.clone());
        let d = Daemon {
            bar,
            settings,
            theme,
            helper,
            tx,
            timers,
            cpu: mb_sys::cpu::CpuSampler::new(),
            net_prev: None,
            stat_h: HashMap::new(),
            popups: Popups::default(),
            rows: HashMap::new(),
            armed: HashMap::new(),
            arm_seq: 0,
            menus_busy: false,
            menus_again: false,
            spaces_busy: false,
            miccam: None,
            vm: Default::default(),
            cm: Default::default(),
            clawd: None,
            bar_missing: 0,
        };
        (d, rx)
    }

    /// Send a batch; a bar that went away is noticed by the liveness check.
    pub(crate) fn send(&self, b: &Batch) {
        if !b.is_empty() {
            let _ = self.bar.apply(b);
        }
    }

    /// `sketchybar --set <item> k=v …`
    pub(crate) fn set<I, S>(&self, item: &str, props: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut b = Batch::new();
        b.set(item, props);
        self.send(&b);
    }

    /// Run `job` on the loop after `d`.
    pub(crate) fn later(&self, d: Duration, job: impl FnOnce(&mut Daemon) + Send + 'static) {
        self.timers.after(d, Box::new(job));
    }

    /// Run `work` on its own thread, then `then` with its result on the loop.
    pub(crate) fn spawn<R: Send + 'static>(
        &self,
        work: impl FnOnce() -> R + Send + 'static,
        then: impl FnOnce(&mut Daemon, R) + Send + 'static,
    ) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = work();
            let _ = tx.send(Msg::Call(Box::new(move |d: &mut Daemon| then(d, r))));
        });
    }

    /// Run a message on the loop from any thread (watchers).
    pub(crate) fn sender(&self) -> Sender<Msg> {
        self.tx.clone()
    }

    pub(crate) fn run(&mut self, rx: Receiver<Msg>) {
        // Soon after starting, then every 10 s: a daemon another one replaced
        // goes before its watchers draw over the bar's.
        self.later(Duration::from_secs(2), Daemon::check_bar);
        while let Ok(msg) = rx.recv() {
            match msg {
                Msg::Event(ev) => self.dispatch(&ev),
                Msg::Call(job) => job(self),
            }
        }
    }

    /// The bar was reloaded with another config (a preview, or back to a
    /// shell MinBar) or quit, and no rc of ours replaced this daemon: its
    /// sentinel item is gone. Stop, or clawd's frames would keep landing on
    /// items that are no longer ours. Two misses, so a reload of our own (whose
    /// new daemon stops this one anyway) never races it. A sentinel naming
    /// another daemon means that one built the bar after this one: stop at once.
    fn check_bar(&mut self) {
        if let Ok(v) = self.bar.query(crate::rc::SENTINEL) {
            // Another daemon built the bar since (a reload that could not
            // stop this one): it is the bar's now.
            // SAFETY: getpid has no preconditions.
            let me = unsafe { libc::getpid() }.to_string();
            let owner = v["label"]["value"].as_str().unwrap_or("");
            if !owner.is_empty() && owner != me {
                std::process::exit(0);
            }
            self.bar_missing = 0;
        } else {
            self.bar_missing += 1;
            if self.bar_missing >= 2 {
                std::process::exit(0);
            }
        }
        self.later(Duration::from_secs(10), Daemon::check_bar);
    }

    fn dispatch(&mut self, ev: &Event) {
        let name = ev.name().to_string();
        if let Some(c) = &self.clawd {
            if c.handles(&name) {
                // A click or a hover is the menu's; anything else a redraw.
                if ev.sender().starts_with("mouse.") {
                    self.on_clawd_mouse(ev);
                } else {
                    c.on_event(ev);
                }
                return;
            }
        }
        if self.on_popup_event(ev) {
            return;
        }
        match name.as_str() {
            "cpu" | "ram" | "disk" | "network" => self.on_stat(&name),
            "clock" => self.on_clock(),
            "battery" => self.on_battery(),
            "notifications" => self.on_notifications(ev),
            "vms" => self.on_vms(ev),
            "volume" => self.on_volume(ev),
            "mic_cam.1" | "mic_cam.2" => self.on_mic_cam(&name, ev),
            "menu_watcher" => self.on_front_app(),
            "chevron" => self.on_menu_click(0, ev),
            "minbar_probe" => self.on_probe(ev),
            n if n.starts_with("menu.") => {
                if let Ok(i) = n["menu.".len()..].parse() {
                    self.on_menu_click(i, ev);
                }
            }
            n if n.starts_with("space.") => self.on_space(&name, ev),
            n if crate::controls::Control::from_name(n).is_some() => self.on_control(&name, ev),
            _ => {}
        }
    }
}
