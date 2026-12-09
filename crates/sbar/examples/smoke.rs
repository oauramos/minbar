//! Live check against a running bar: read-only query, plus an event echo.
fn main() {
    let bar = sbar::Bar::new();
    let t = std::time::Instant::now();
    let v = bar.query("bar").expect("query bar");
    println!(
        "query bar: {} items, {:?}",
        v["items"].as_array().map(|a| a.len()).unwrap_or(0),
        t.elapsed()
    );
    let t = std::time::Instant::now();
    let cpu = bar.query("cpu").expect("query cpu");
    println!("cpu label: {} ({:?})", cpu["label"]["value"], t.elapsed());
    match bar.request(&["--set", "no-such-item", "label=x"]) {
        Err(e) => println!("error path ok: {e}"),
        Ok(r) => println!("unexpected ok: {r:?}"),
    }
    let srv = sbar::EventServer::register(&format!("minbar.smoke.{}", std::process::id()))
        .expect("register");
    let mut ev = sbar::Event::default();
    ev.set("NAME", "cpu");
    ev.set("SENDER", "routine");
    ev.set("INFO", "");
    sbar::EventServer::post(srv.name(), &ev).unwrap();
    let got = srv.recv_timeout(500).expect("echo");
    assert_eq!(got, ev);
    println!("event echo ok: {:?}", got.vars);
}
