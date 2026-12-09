# bench/

What MinBar costs the machine, shell bar against Rust bar, measured the same way for both with
`minbar-bench` (`crates/mb-bench`). `results.jsonl` holds every run; `minbar-bench report
bench/results.jsonl` sums them up.

## How it measures

macOS accounts every process to a coalition, and a child joins its parent's. MinBar.app's coalition
therefore holds SketchyBar, every plugin script it ever ran (bash, awk, vm_stat… long gone by the time
anyone looks), and the Rust daemon or the shell's clawd animation loops. Its counters are readable
without root: CPU time, tasks started, energy, wakeups. Each figure is a difference of those counters
over a window. The helper launchd agents (menubar-alpha, and the shell's mic-cam and workspaces
agents) have coalitions of their own and are added in; `by_coalition` in each steady row splits them.

| Command | What |
|---|---|
| `minbar-bench show` | MinBar's processes, their coalitions and memory, clawd's sessions |
| `minbar-bench steady --seconds 300` | the bar left alone: CPU (% of one core), tasks/min, power, wakeups/s, memory |
| `minbar-bench storm --event E --count 30 [--var K=V]` | one event sent 30 times; the steady cost of an equal window after it is subtracted: CPU and tasks per event |
| `minbar-bench hook --runs 100 -- CMD…` | a Claude Code hook as Claude Code runs it (JSON on stdin, waited for): wall and CPU per run |
| `minbar-bench reload --runs 3` | `sketchybar --reload` until the bar is whole again: wall, CPU and tasks of a load |

The storms send events that change nothing on screen: the focused workspace again, the current volume,
`front_app_switched` for the app already in front, `claude_state` with the sessions as they are.

## Conditions

One Mac mini M4 (16 GB), macOS 27.2, the classic layout with every box on, AeroSpace (8 workspaces),
Tailscale, clawd on. The shell bar is MinBar 0.2.2 as installed (Nix); the Rust bar is this branch's
`target/release/minbarrc`, run by the same MinBar.app through `sketchybar --reload` (what `minbar
preview` does), so the app, its permissions and SketchyBar are the same for both. During the Rust
runs the shell install's mic-cam and workspaces agents were still loaded (a Rust install has neither);
they idle, and `by_coalition` shows them apart.

clawd's cost depends on the Claude Code sessions it draws, above all how many are working (a working
clawd hammers non-stop): each steady row records the sessions by state before and after.

## Results

Two 5-minute steady runs per bar, alternated (shell, Rust, shell, Rust), 26 sessions in clawd with 5
working throughout:

| Run | CPU (% of a core) | Tasks/min | Power | Wakeups/s | Memory |
|---|---|---|---|---|---|
| shell 1 | 32.1 | 6,963 | 393 mW | 125 | 54.0 MB |
| Rust 1 | 9.0 | 18 | 34 mW | 11 | 58.2 MB* |
| shell 2 | 27.1 | 6,299 | 280 mW | 121 | 52.9 MB |
| Rust 2 | 7.1 | 18 | 26 mW | 11 | 58.3 MB* |

\* with the shell install's mic-cam and workspaces agents still loaded (7.3 MB, idle); without them,
51 MB. Rust 2 ran with the hardware port lists cached (`controls.rs`): the daemon's own CPU, from its
rusage, went from 0.38% to 0.19% of a core. The rest of the coalition is SketchyBar drawing (clawd's
animation above all), which both bars pay.

Per event (storms of 30; the Rust events are under the coalition's noise, a few ms, so they were also
measured from the daemon's and SketchyBar's own rusage over 200 events):

| Event | Shell | Rust (daemon + SketchyBar) |
|---|---|---|
| `aerospace_workspace_change` (one per pill, 8 pills) | 174 ms, 113 processes | 0.17 ms + 0, none |
| `front_app_switched` (the menus, through Accessibility) | 137 ms, 58 processes | 0.50 ms + 0, none |
| `volume_change` | 15 ms, 13 processes | under 0.1 ms, none |
| `claude_state` (clawd, every Claude Code hook) | 869 ms, 697 processes | 1.4 ms + 10.7 ms redraw, none |

The clawd hook, 100 runs (`hook`): shell 42 ms CPU, 156 ms p50 wall; `libexec/minbar/clawd-hook` 2.9 ms,
6.9 ms; the same code behind the full `minbar` (`minbar clawd-hook`) 6.2 ms, because `minbar` loads every
framework the bar uses, hence the separate executable.

`sketchybar --reload` until the bar is whole (3 runs each): shell 1.9 s, 5.4 s CPU, 2,943 processes;
Rust 0.9 s, 0.7 s CPU, 34 processes.
