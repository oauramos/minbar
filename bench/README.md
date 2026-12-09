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
