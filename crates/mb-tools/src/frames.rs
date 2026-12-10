//! clawd/tools/gen-clawd.py of 0.3.0: clawd's sprite as PNGs, one per pose,
//! drawn by mb-clawd (what the widget renders at run time for a colour it
//! does not ship).
//!
//!   cargo xtask clawd-frames [--out DIR] [--color RRGGBB] [--dead-color RRGGBB]
//!                            [--cell-w N] [--cell-h N] [--pose NAME]
//!
//! The 18x5 pixel-art body comes from the Claude Usage Stick firmware
//! (github.com/oauramos/claude-usage-stick); the poses add a one-row prop band
//! above it (18x6 cells). Options as argparse took them: `--opt value`,
//! `--opt=value`, any unambiguous prefix.
use mb_clawd::frames;

const PROG: &str = "xtask clawd-frames";
const OPTS: [&str; 6] = [
    "--out",
    "--color",
    "--dead-color",
    "--cell-w",
    "--cell-h",
    "--pose",
];

fn usage() -> String {
    format!(
        "usage: {PROG} [-h] [--out OUT] [--color COLOR] [--dead-color DEAD_COLOR]\n\
         {pad}[--cell-w CELL_W] [--cell-h CELL_H]\n\
         {pad}[--pose {{{poses}}}]\n",
        pad = " ".repeat(PROG.len() + 8),
        poses = frames::POSE_NAMES.join(",")
    )
}

fn help() -> String {
    format!(
        "{}\nRender the clawd mascot sprite to PNGs, one per pose.\n\n\
         options:\n\
         \x20 -h, --help            show this help message and exit\n\
         \x20 --out OUT             directory (default: .)\n\
         \x20 --color COLOR         clawd color (RRGGBB)\n\
         \x20 --dead-color DEAD_COLOR\n\
         \x20 --cell-w CELL_W\n\
         \x20 --cell-h CELL_H\n\
         \x20 --pose {{{}}}\n\
         \x20                       render only this pose (default: all)\n",
        usage(),
        frames::POSE_NAMES.join(",")
    )
}

fn fail(msg: &str) -> i32 {
    eprint!("{}", usage());
    eprintln!("{PROG}: error: {msg}");
    2
}

struct Args {
    out: String,
    color: String,
    dead_color: String,
    cell_w: usize,
    cell_h: usize,
    pose: Option<String>,
}

fn cell(name: &str, v: &str) -> Result<usize, String> {
    let t = v.trim();
    let t = t.strip_prefix('+').unwrap_or(t);
    match t.parse::<usize>() {
        Ok(n) => Ok(n),
        Err(_) if t.parse::<i64>().is_ok() => Err(format!(
            "argument {name}: a cell is 0 pixels or more: '{v}'"
        )),
        Err(_) => Err(format!("argument {name}: invalid int value: '{v}'")),
    }
}

fn parse(args: &[String]) -> Result<Option<Args>, String> {
    let mut a = Args {
        out: ".".into(),
        color: "FFFFFF".into(),
        dead_color: "7B7D7B".into(),
        cell_w: 4,
        cell_h: 8,
        pose: None,
    };
    let mut it = args.iter();
    let mut extra = Vec::new();
    while let Some(arg) = it.next() {
        if arg == "-h" || (arg.len() > 2 && "--help".starts_with(arg.as_str())) {
            return Ok(None);
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        if !flag.starts_with("--") || flag.len() < 3 {
            extra.push(arg.clone());
            continue;
        }
        let matches: Vec<&str> = OPTS
            .iter()
            .copied()
            .filter(|o| o.starts_with(flag))
            .collect();
        let name = match matches.as_slice() {
            [one] => *one,
            [] => {
                extra.push(arg.clone());
                continue;
            }
            many if many.contains(&flag) => flag,
            many => {
                return Err(format!(
                    "ambiguous option: {flag} could match {}",
                    many.join(", ")
                ))
            }
        };
        let value = match inline {
            Some(v) => v,
            None => match it.next() {
                Some(v) if !v.starts_with("--") => v.clone(),
                _ => return Err(format!("argument {name}: expected one argument")),
            },
        };
        match name {
            "--out" => a.out = value,
            "--color" => a.color = value,
            "--dead-color" => a.dead_color = value,
            "--cell-w" => a.cell_w = cell(name, &value)?,
            "--cell-h" => a.cell_h = cell(name, &value)?,
            _ => {
                if !frames::POSE_NAMES.contains(&value.as_str()) {
                    let choices: Vec<String> = frames::POSE_NAMES
                        .iter()
                        .map(|p| format!("'{p}'"))
                        .collect();
                    return Err(format!(
                        "argument --pose: invalid choice: '{value}' (choose from {})",
                        choices.join(", ")
                    ));
                }
                a.pose = Some(value);
            }
        }
    }
    if !extra.is_empty() {
        return Err(format!("unrecognized arguments: {}", extra.join(" ")));
    }
    Ok(Some(a))
}

pub fn main(args: &[String]) -> i32 {
    let a = match parse(args) {
        Ok(Some(a)) => a,
        Ok(None) => {
            print!("{}", help());
            return 0;
        }
        Err(msg) => return fail(&msg),
    };
    if let Err(e) = std::fs::create_dir_all(&a.out) {
        eprintln!("{PROG}: {}: {e}", a.out);
        return 1;
    }
    let (Some(color), Some(dead)) = (frames::hex_rgb(&a.color), frames::hex_rgb(&a.dead_color))
    else {
        let bad = if frames::hex_rgb(&a.color).is_none() {
            &a.color
        } else {
            &a.dead_color
        };
        return fail(&format!("not an RRGGBB colour: '{bad}'"));
    };
    let names: Vec<&str> = match &a.pose {
        Some(p) => vec![p.as_str()],
        None => frames::POSE_NAMES.to_vec(),
    };
    for name in &names {
        let Some(png) = frames::png_of(name, color, dead, a.cell_w, a.cell_h) else {
            continue;
        };
        let path = std::path::Path::new(&a.out).join(format!("clawd-{name}.png"));
        if let Err(e) = std::fs::write(&path, png) {
            eprintln!("{PROG}: {}: {e}", path.display());
            return 1;
        }
    }
    let (gw, gh) = frames::GRID;
    println!(
        "wrote {} pose(s) to {} ({}x{}, color #{}): {}",
        names.len(),
        a.out,
        gw * a.cell_w,
        gh * a.cell_h,
        a.color,
        names.join(", ")
    );
    0
}
