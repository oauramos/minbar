//! `minbar-bar [--config <file>]`: the bar. With any other arguments it is a
//! client, as `sketchybar --set …` is: the message goes to the running bar.


fn usage() -> ! {
    eprintln!("usage: minbar-bar [--name <bar>] [--config <file>] | minbar-bar --<domain> …");
    std::process::exit(64)
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut name = std::env::var("BAR_NAME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "sketchybar".into());
    if args.first().map(String::as_str) == Some("--name") {
        if args.len() < 2 {
            usage();
        }
        name = args[1].clone();
        args.drain(..2);
    }
    let mut config = None;
    match args.first().map(String::as_str) {
        None => {}
        Some("--version" | "-v") => {
            println!("minbar-bar-v{}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => usage(),
        Some("--config" | "-c") => {
            let Some(p) = args.get(1) else {
                eprintln!("[!] Error: Too few arguments for argument 'config'.");
                std::process::exit(1)
            };
            match std::fs::canonicalize(p) {
                Ok(p) => config = Some(p),
                Err(_) => {
                    eprintln!("[!] Error: Specified config file path invalid.");
                    std::process::exit(1)
                }
            }
        }
        Some(_) => {
            let bar = sbar::Bar::named(&name);
            match bar.request(&args) {
                Ok(text) => print!("{text}"),
                Err(sbar::Error::Bar(text)) => {
                    eprint!("{text}");
                    std::process::exit(1)
                }
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1)
                }
            }
            return;
        }
    }
    std::env::set_var("BAR_NAME", &name);
    mb_render::run(mb_render::Options {
        bar_name: name,
        config,
    })
}
