//! The bar process: the model and the windows on the main thread, a Mach
//! server thread taking `sketchybar`-protocol messages, a sender thread for
//! item events and scripts, and the one-second clock.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

use crate::ffi::*;
use crate::item::Id;
use crate::model::{Model, Out};
use crate::ui::{set_pointer_handler, Owner, Pointer, PointerEvent, Ui};

/// What the sender thread does, off the main thread (a helper that does not
/// read its port must not stall the bar).
enum Outgoing {
    Event {
        helper: String,
        port: u32,
        vars: Vec<(String, String)>,
    },
    Script {
        command: String,
        vars: Vec<(String, String)>,
    },
}

pub struct App {
    pub model: Model,
    ui: Ui,
    hover: Option<Id>,
    scroll_at: Option<Instant>,
    scroll_acc: i64,
    send: mpsc::Sender<Outgoing>,
    config: Option<PathBuf>,
    bar_name: String,
    animating: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` on the app (main thread only). None when it is busy (a re-entrant
/// call from inside AppKit) or not started.
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| {
        let mut b = a.try_borrow_mut().ok()?;
        b.as_mut().map(f)
    })
}

/// Run `f` on the app from any thread, asynchronously on the main queue.
pub fn on_main(f: impl FnOnce(&mut App) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        if with_app(|_| ()).is_some() {
            with_app(f);
        } else {
            // Busy: try again on the next turn of the run loop.
            on_main(f);
        }
    });
}

pub struct Options {
    pub bar_name: String,
    pub config: Option<PathBuf>,
}

impl App {
    /// A client message: apply it, act on what it asked, redraw. Returns the
    /// response for the client.
    pub fn handle(&mut self, args: &[String]) -> String {
        if args.first().map(String::as_str) == Some("--mb-pointer") {
            return self.test_pointer(&args[1..]);
        }
        let rsp = self.model.handle(args);
        self.after();
        rsp
    }

    /// Drain what the model asked for, then lay out and draw.
    pub fn after(&mut self) {
        for _ in 0..8 {
            let out = std::mem::take(&mut self.model.out);
            if out.is_empty() {
                break;
            }
            for o in out {
                match o {
                    Out::Event {
                        item: _,
                        helper,
                        port,
                        vars,
                    } => {
                        let _ = self.send.send(Outgoing::Event { helper, port, vars });
                    }
                    Out::Script { command, vars } => {
                        let _ = self.send.send(Outgoing::Script { command, vars });
                    }
                    Out::Reload(path) => self.reload(path),
                    Out::LoadFont(p) => register_font(&p),
                    Out::Exit => std::process::exit(0),
                    Out::ForcedSystem(name) => crate::system::forced(&mut self.model, &name),
                }
            }
        }
        self.refresh();
    }

    pub fn refresh(&mut self) {
        if !self.model.needs_refresh && !self.model.bar_dirty {
            return;
        }
        self.model.needs_refresh = false;
        self.model.layout();
        self.ui.sync(&mut self.model);
        if self.model.anim.running() && !self.animating {
            self.animating = true;
            std::thread::spawn(|| loop {
                std::thread::sleep(Duration::from_micros(16_667));
                let (tx, rx) = mpsc::channel();
                on_main(move |app| {
                    let more = app.model.animate(Instant::now());
                    app.after();
                    if !more {
                        app.animating = false;
                    }
                    let _ = tx.send(more);
                });
                if !rx.recv().unwrap_or(false) {
                    break;
                }
            });
        }
    }

    /// The displays changed (added, removed, resized, menu bar shown).
    pub fn displays_changed(&mut self) {
        self.model.displays = self.ui.displays(&self.model.displays);
        if self.model.bar.show_in_fullscreen {
            for d in &mut self.model.displays {
                d.shown = true;
            }
        }
        self.model.active_adid = self.ui.active_adid(&self.model.displays);
        self.model.bar_dirty = true;
        self.model.needs_refresh = true;
        for it in &mut self.model.items {
            it.needs_update = true;
        }
    }

    pub fn tick(&mut self) {
        self.model.update(false);
        self.after();
    }

    fn reload(&mut self, path: Option<String>) {
        if let Some(p) = path {
            match std::fs::canonicalize(&p) {
                Ok(p) => self.config = Some(p),
                Err(_) => return,
            }
        }
        self.model.reset();
        self.ui.clear();
        self.hover = None;
        self.displays_changed();
        self.refresh();
        exec_config(self.config.as_deref(), &self.bar_name);
    }

    pub fn ui_active_adid(&self) -> u32 {
        self.ui.active_adid(&self.model.displays)
    }

    /// `--mb-pointer <moved|entered|exited|left|right|other|scroll> <x> <y>
    /// [delta]`: a pointer event at a global point, as the views would send
    /// it (tests drive hover and clicks without moving the real cursor).
    fn test_pointer(&mut self, a: &[String]) -> String {
        let (Some(kind), Some(x), Some(y)) = (a.first(), a.get(1), a.get(2)) else {
            return "[!] --mb-pointer <kind> <x> <y> [delta]\n".into();
        };
        let point = CGPoint {
            x: crate::parse::to_float(x) as f64,
            y: crate::parse::to_float(y) as f64,
        };
        let kind = match kind.as_str() {
            "moved" => Pointer::Moved,
            "entered" => Pointer::Entered,
            "exited" => Pointer::Exited,
            "left" => Pointer::Up("left"),
            "right" => Pointer::Up("right"),
            "other" => Pointer::Up("other"),
            "scroll" => Pointer::Scroll,
            k => return format!("[!] --mb-pointer: unknown kind '{k}'\n"),
        };
        let owner = match (self.ui.popup_at(point), self.ui.bar_at(point)) {
            (Some(h), _) => Owner::Popup(h),
            (None, Some(a)) => Owner::Bar(a),
            (None, None) => Owner::Bar(1),
        };
        let scroll_delta = a.get(3).map(|d| crate::parse::strtol(d)).unwrap_or(0);
        self.pointer(PointerEvent {
            owner,
            kind,
            point,
            button_code: 0,
            modifiers: 0,
            scroll_delta,
        });
        String::new()
    }

    fn adid_of(&self, owner: Owner) -> u32 {
        match owner {
            Owner::Bar(a) => a,
            Owner::Popup(h) => self
                .model
                .by_id(h)
                .map(|i| i.popup.adid)
                .filter(|&a| a > 0)
                .unwrap_or(1),
        }
    }

    fn any_popup_over(&self) -> bool {
        self.model
            .items
            .iter()
            .any(|i| i.drawing && i.popup.drawing && i.popup.mouse_over)
    }

    fn any_bar_over(&self) -> bool {
        self.model.displays.iter().any(|d| d.mouse_over)
    }

    fn hover_to(&mut self, new: Option<Id>, p: CGPoint) {
        if new == self.hover {
            return;
        }
        if let Some(old) = self.hover {
            let global = self.model.event_flag("mouse.exited.global");
            let into_own_popup = self
                .model
                .by_id(old)
                .is_some_and(|i| i.update_mask & global != 0 && self.ui.popup_at(p) == Some(old));
            if !into_own_popup {
                self.model.mouse_exited(Some(old));
            }
        }
        if let Some(n) = new {
            self.model.mouse_entered(n);
        }
        self.hover = new;
    }

    pub fn pointer(&mut self, ev: PointerEvent) {
        let p = ev.point;
        let adid = self.adid_of(ev.owner);
        match ev.kind {
            Pointer::Up(button) => {
                if let Some(id) = self.model.item_at(p, adid) {
                    self.model
                        .on_click(id, button, ev.button_code, ev.modifiers);
                }
            }
            Pointer::Scroll => {
                let now = Instant::now();
                const T: Duration = Duration::from_millis(150);
                if let Some(at) = self.scroll_at {
                    if now < at + T {
                        self.scroll_acc += ev.scroll_delta;
                        return;
                    }
                    if now > at + 2 * T {
                        self.scroll_acc = 0;
                    }
                }
                self.scroll_at = Some(now);
                let delta = ev.scroll_delta + self.scroll_acc;
                self.scroll_acc = 0;
                if let Some(id) = self.model.item_at(p, adid) {
                    self.model.on_scroll(id, delta, ev.modifiers);
                } else {
                    match ev.owner {
                        Owner::Bar(a) => {
                            let over = self
                                .model
                                .displays
                                .iter()
                                .any(|d| d.adid == a && d.mouse_over);
                            if over && !self.any_popup_over() {
                                self.model.on_scroll_global(delta, a, ev.modifiers);
                            }
                        }
                        Owner::Popup(h) => {
                            let over = self.model.by_id(h).is_some_and(|i| i.popup.mouse_over);
                            if over && !self.any_bar_over() {
                                self.model.on_scroll_global(delta, adid, ev.modifiers);
                            }
                        }
                    }
                }
            }
            Pointer::Moved => {
                let target = self.model.item_at(p, adid);
                self.hover_to(target, p);
            }
            Pointer::Entered => {
                match ev.owner {
                    Owner::Bar(a) => {
                        let any_popup = self.any_popup_over();
                        if let Some(d) = self.model.displays.iter_mut().find(|d| d.adid == a) {
                            if !d.mouse_over && !any_popup {
                                d.mouse_over = true;
                                self.model.mouse_entered_global();
                            }
                        }
                    }
                    Owner::Popup(h) => {
                        let any_bar = self.any_bar_over();
                        if let Some(i) = self.model.by_id_mut(h) {
                            if !i.popup.mouse_over && !any_bar {
                                i.popup.mouse_over = true;
                                self.model.mouse_entered_global();
                            }
                        }
                    }
                }
                let target = self.model.item_at(p, adid);
                self.hover_to(target, p);
            }
            Pointer::Exited => {
                self.hover_to(None, p);
                match ev.owner {
                    Owner::Bar(a) => {
                        let target = self.ui.popup_at(p);
                        let origin = self
                            .ui
                            .bar_frame(a)
                            .is_some_and(|f| rect_contains(rect_inset(f, 1.0, 1.0), p));
                        if !origin {
                            if let Some(d) = self.model.displays.iter_mut().find(|d| d.adid == a) {
                                d.mouse_over = false;
                            }
                            match target {
                                None => self.model.mouse_exited_global(),
                                Some(h) => {
                                    if let Some(i) = self.model.by_id_mut(h) {
                                        i.popup.mouse_over = true;
                                    }
                                }
                            }
                        }
                    }
                    Owner::Popup(h) => {
                        let target = self.ui.bar_at(p);
                        let origin = self
                            .ui
                            .popup_frame(h)
                            .is_some_and(|f| rect_contains(rect_inset(f, 1.0, 1.0), p));
                        if !origin {
                            if let Some(i) = self.model.by_id_mut(h) {
                                i.popup.mouse_over = false;
                            }
                            match target {
                                None => self.model.mouse_exited_global(),
                                Some(a) => {
                                    if let Some(d) =
                                        self.model.displays.iter_mut().find(|d| d.adid == a)
                                    {
                                        d.mouse_over = true;
                                    }
                                    let mask = self.model.event_flag("mouse.exited")
                                        | self.model.event_flag("mouse.exited.global");
                                    let complex = self
                                        .model
                                        .by_id(h)
                                        .is_some_and(|i| i.update_mask & mask != 0);
                                    if complex && self.model.item_at(p, a) != Some(h) {
                                        self.model.mouse_exited(Some(h));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.after();
    }
}

fn pointer_handler(ev: PointerEvent) {
    if with_app(|app| app.pointer(ev)).is_none() {
        on_main(move |app| app.pointer(ev));
    }
}

/// Fonts for the process only (`--load-font`, and the ones MinBar ships).
pub fn register_font(path: &str) {
    if let Some(url) = file_url(path) {
        // SAFETY: a file URL; errors are ignored (as SketchyBar does).
        unsafe {
            CTFontManagerRegisterFontsForURL(
                url.ptr(),
                kCTFontManagerScopeProcess,
                std::ptr::null_mut(),
            )
        };
    }
}

/// `exec_config_file`: run the config with `sh -c`, from its directory, with
/// CONFIG_DIR and BAR_NAME set.
fn exec_config(config: Option<&Path>, bar_name: &str) {
    let path = match config {
        Some(p) => p.to_path_buf(),
        None => {
            let home = std::env::var("HOME").unwrap_or_default();
            let xdg = std::env::var("XDG_CONFIG_HOME")
                .ok()
                .filter(|s| !s.is_empty());
            let mut c = Vec::new();
            if let Some(x) = xdg {
                c.push(PathBuf::from(format!("{x}/{bar_name}/sketchybarrc")));
            }
            c.push(PathBuf::from(format!(
                "{home}/.config/{bar_name}/sketchybarrc"
            )));
            c.push(PathBuf::from(format!("{home}/.sketchybarrc")));
            match c.into_iter().find(|p| p.is_file()) {
                Some(p) => p,
                None => {
                    eprintln!("could not locate config file..");
                    return;
                }
            }
        }
    };
    if !path.is_file() {
        eprintln!("file '{}' does not exist..", path.display());
        return;
    }
    let dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("/"));
    let r = std::process::Command::new("/usr/bin/env")
        .arg("sh")
        .arg("-c")
        .arg(&path)
        .current_dir(&dir)
        .env("CONFIG_DIR", &dir)
        .env("BAR_NAME", bar_name)
        .spawn();
    if r.is_err() {
        eprintln!("failed to execute file '{}'", path.display());
    }
}

fn sender(rx: mpsc::Receiver<Outgoing>, bar_name: String) {
    let mut ports: HashMap<String, u32> = HashMap::new();
    while let Ok(s) = rx.recv() {
        match s {
            Outgoing::Event { helper, port, vars } => {
                let mut p = *ports.get(&helper).unwrap_or(&port);
                if p == 0 {
                    p = sbar::lookup_port(&helper).unwrap_or(0);
                }
                if p == 0 {
                    continue;
                }
                if sbar::send_vars(p, &vars).is_err() {
                    // The helper restarted and registered a new port.
                    let Some(np) = sbar::lookup_port(&helper) else {
                        ports.remove(&helper);
                        continue;
                    };
                    p = np;
                    let _ = sbar::send_vars(p, &vars);
                }
                ports.insert(helper, p);
            }
            Outgoing::Script { command, vars } => {
                let mut c = std::process::Command::new("/usr/bin/env");
                c.arg("sh")
                    .arg("-c")
                    .arg(&command)
                    .env("BAR_NAME", &bar_name);
                for (k, v) in vars {
                    c.env(k, v);
                }
                let _ = c.spawn();
            }
        }
    }
}

/// Start the bar: never returns.
pub fn run(opts: Options) -> ! {
    // SAFETY: process-wide signal dispositions, set before any thread: dead
    // children are reaped by the kernel, a closed pipe is an error not a kill.
    unsafe {
        libc::signal(libc::SIGCHLD, libc::SIG_IGN);
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
    let mtm = MainThreadMarker::new().expect("main thread");
    let ns = NSApplication::sharedApplication(mtm);
    ns.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let server = match sbar::BarServer::register(&opts.bar_name) {
        Ok(s) => s,
        Err(e) => {
            eprintln!(
                "{}: could not initialize daemon ({e})! abort..",
                opts.bar_name
            );
            std::process::exit(1);
        }
    };

    crate::fonts::register_bundled();

    // A bar is user-facing work even when every window covers it: no App
    // Nap (it would batch the clock and delay redraws).
    let _activity = objc2_foundation::NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        objc2_foundation::NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        &objc2_foundation::NSString::from_str("MinBar draws the menu bar"),
    );

    let (tx, rx) = mpsc::channel();
    let name = opts.bar_name.clone();
    std::thread::Builder::new()
        .name("sender".into())
        .spawn(move || sender(rx, name))
        .expect("sender thread");

    let mut app = App {
        model: Model::new(),
        ui: Ui::new(mtm),
        hover: None,
        scroll_at: None,
        scroll_acc: 0,
        send: tx,
        config: opts.config.clone(),
        bar_name: opts.bar_name.clone(),
        animating: false,
    };
    app.displays_changed();
    APP.with(|a| *a.borrow_mut() = Some(app));
    set_pointer_handler(pointer_handler);
    crate::system::start();

    std::thread::Builder::new()
        .name("mach".into())
        .spawn(move || loop {
            let Some(req) = server.recv(None) else {
                continue;
            };
            on_main(move |app| {
                let rsp = app.handle(&req.args);
                req.reply(&rsp);
            });
        })
        .expect("mach thread");

    std::thread::Builder::new()
        .name("clock".into())
        .spawn(|| {
            let start = Instant::now();
            let mut n = 1u64;
            loop {
                let next = start + Duration::from_secs(n);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                n += 1;
                on_main(|app| app.tick());
            }
        })
        .expect("clock thread");

    exec_config(opts.config.as_deref(), &opts.bar_name);
    ns.run();
    std::process::exit(0)
}
