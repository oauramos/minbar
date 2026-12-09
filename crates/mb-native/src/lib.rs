//! The native helpers, in Rust: helpers/menus/menus.c (Accessibility),
//! helpers/mic-cam/mic-cam.c (CoreAudio, CoreMediaIO) and
//! helpers/menubar-alpha/menubar-alpha.m (Cocoa, SkyLight).
//!
//! CONTRACT: these signatures are used by mb-bar (in-process, from the daemon)
//! and by the minbar binary (`menus`, `mic-cam`, `menubar-alpha` are argv[0]
//! names of the one executable, so each `cli` must keep its tool's flags,
//! output and exit codes). Keep them; add, don't rename. Private frameworks
//! (SkyLight) and private symbols (responsibility_get_pid_responsible_for_pid)
//! are looked up with dlopen/dlsym and skipped when missing, so the build
//! needs only public frameworks.

pub mod ax {
    /// AXIsProcessTrustedWithOptions, showing macOS's prompt only when asked
    /// (menus.c shows it only with MENUS_PROMPT set).
    pub fn trusted(prompt: bool) -> bool {
        todo!("mb-native: ax {prompt}")
    }
}

pub mod menus {
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Error {
        /// No Accessibility grant (menus.c exits 1).
        NotTrusted,
        /// No frontmost app, no menu bar, no such menu or menu extra.
        NotFound,
    }

    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Error::NotTrusted => write!(f, "not trusted for Accessibility"),
                Error::NotFound => write!(f, "not found"),
            }
        }
    }

    impl std::error::Error for Error {}

    /// `menus -l`: the frontmost app's menu titles, in order (the Apple menu
    /// excluded, as menus.c prints them). May block while an app is hung, so
    /// callers on an event loop run it off-thread.
    pub fn list() -> Result<Vec<String>, Error> {
        todo!("mb-native: menus list")
    }

    /// `menus -s N`: open visible menu N (0 = Apple menu, 1 = app name, …).
    pub fn select(index: u32) -> Result<(), Error> {
        todo!("mb-native: menus select {index}")
    }

    /// `menus -s Owner,Name`: click a menu extra by its alias.
    pub fn select_alias(owner: &str, name: &str) -> Result<(), Error> {
        todo!("mb-native: menus alias {owner},{name}")
    }

    /// `menus -k CODE MODS`: type key CODE with MODS (e.g. "ctrl,alt,cmd").
    pub fn post_key(code: u16, mods: &str) -> Result<(), Error> {
        todo!("mb-native: menus key {code} {mods}")
    }

    /// The `menus` executable: same flags, output and exit codes as menus.c.
    pub fn cli(args: &[String]) -> i32 {
        todo!("mb-native: menus cli {args:?}")
    }
}

pub mod miccam {
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct State {
        pub mic: bool,
        pub cam: bool,
        /// Apps recording sound, by the outermost `X.app` of the responsible
        /// process's path, in mic-cam.c's order.
        pub apps: Vec<String>,
    }

    impl State {
        /// mic-cam.c's output: `mic 0|1`, `cam 0|1`, then `app <name>` lines.
        pub fn to_text(&self) -> String {
            let mut s = format!("mic {}\ncam {}\n", self.mic as u8, self.cam as u8);
            for a in &self.apps {
                s.push_str("app ");
                s.push_str(a);
                s.push('\n');
            }
            s
        }
    }

    /// Read the state once.
    pub fn state() -> State {
        todo!("mb-native: miccam state")
    }

    /// Watch for changes on a background thread (CoreAudio / CoreMediaIO
    /// listeners, event-driven, idle in between): `on_change` runs once at
    /// start and again whenever the state differs from the last one reported.
    /// Returns once the watcher is running; it lives as long as the process.
    pub fn watch<F: FnMut(&State) + Send + 'static>(on_change: F) -> std::io::Result<()> {
        let _ = on_change;
        todo!("mb-native: miccam watch")
    }

    /// The `mic-cam` executable: `mic-cam` prints the state; `mic-cam --watch
    /// CMD [ARG…]` runs CMD at start and on every change, forever.
    pub fn cli(args: &[String]) -> i32 {
        todo!("mb-native: miccam cli {args:?}")
    }
}

pub mod menubar_alpha {
    /// The `menubar-alpha` executable (a launchd agent): keeps the native menu
    /// bar invisible as menubar-alpha.m does. Runs forever.
    pub fn cli(args: &[String]) -> i32 {
        todo!("mb-native: menubar-alpha cli {args:?}")
    }
}
