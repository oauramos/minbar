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
//! needs only public frameworks. AppKit too is opened only by menubar-alpha,
//! so the other entry points of the one executable don't pay for loading it.
//!
//! Every `cli` takes the whole argv, argv\[0\] included: usage lines print it.

mod cf;
mod dispatch;
mod sky;

pub mod ax;
pub mod menubar_alpha;
pub mod menus;
pub mod miccam;
