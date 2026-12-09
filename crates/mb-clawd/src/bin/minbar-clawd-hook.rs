//! clawd's Claude Code hook as an executable of its own
//! (libexec/minbar/clawd-hook): Claude Code runs it at every hook event and
//! waits, so it links only what the hook needs. `minbar clawd-hook` is the
//! same code behind the full CLI.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(mb_clawd::hook_main(&args));
}
