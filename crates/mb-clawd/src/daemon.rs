//! The daemon's clawd: one thread that renders on events and drives the
//! animation. The shell needed background workers (clawd.plugin.sh re-run as
//! `__clawd_anim__` / `__clawd_herd_anim__`) because SketchyBar's update_freq
//! is whole seconds, and every frame cost a `sketchybar` process per sprite.
//! Here a frame is one Mach message carrying every sprite's `--set`.
//!
//! Herd: every animated slot advances on a shared tick (CLAWD_HERD_MS); a slot
//! cycles through its frames modulo their count. Hero: the mascot plays its
//! pose's frames at the pose's interval. A render that changes the frames keeps
//! a running animation's position, as the shell's workers did (they re-read
//! their state file before every frame); one that stops it lets it restart from
//! the first frame next time.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sbar::Batch;

use crate::render::{HeroAnim, Output, Renderer};
use crate::store::now;

pub(crate) enum Msg {
    Render,
}

struct Hero {
    every: Duration,
    frames: Vec<String>,
    idx: usize,
    last: String,
    next: Instant,
}

struct Herd {
    manifest: Vec<(String, Vec<String>)>,
    tick: usize,
    next: Instant,
}

pub(crate) struct Worker {
    pub r: Renderer,
    pub bar: Arc<sbar::Bar>,
    hero: Option<Hero>,
    herd: Option<Herd>,
}

fn ms(v: i64) -> Duration {
    Duration::from_millis(v.max(1) as u64)
}

impl Worker {
    pub fn new(r: Renderer, bar: Arc<sbar::Bar>) -> Worker {
        Worker {
            r,
            bar,
            hero: None,
            herd: None,
        }
    }

    pub fn run(mut self, rx: Receiver<Msg>) {
        self.render();
        loop {
            let got = match self.next_deadline() {
                Some(d) => rx.recv_timeout(d.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match got {
                Ok(Msg::Render) => {
                    // A burst of hook events is one redraw.
                    while rx.try_recv().is_ok() {}
                    self.render();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let mut b = Batch::new();
            self.frames_due(Instant::now(), &mut b);
            let _ = self.bar.apply(&b);
        }
    }

    /// One render pass, plus the first frame of an animation it starts, in
    /// one message.
    pub fn render(&mut self) {
        let b = self.render_batch();
        let _ = self.bar.apply(&b);
    }

    /// When the next animation frame is due, if anything animates.
    pub fn next_deadline(&self) -> Option<Instant> {
        [
            self.hero.as_ref().map(|h| h.next),
            self.herd.as_ref().map(|h| h.next),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn render_batch(&mut self) -> Batch {
        let out = self.r.render(now());
        let mut b = match out {
            Output::Herd { batch, manifest } => {
                self.set_herd(manifest);
                batch
            }
            Output::Hero { batch, anim } => {
                self.set_hero(anim);
                batch
            }
        };
        self.frames_due(Instant::now(), &mut b);
        b
    }

    fn set_herd(&mut self, manifest: Vec<(String, Vec<String>)>) {
        if manifest.is_empty() {
            self.herd = None;
            return;
        }
        match &mut self.herd {
            Some(h) => h.manifest = manifest,
            None => {
                self.herd = Some(Herd {
                    manifest,
                    tick: 0,
                    next: Instant::now(),
                })
            }
        }
    }

    fn set_hero(&mut self, anim: HeroAnim) {
        match anim {
            HeroAnim::Stop => self.hero = None,
            HeroAnim::Run { ms: every, frames } => match &mut self.hero {
                Some(h) => {
                    h.every = ms(every);
                    h.frames = frames;
                }
                None => {
                    self.hero = Some(Hero {
                        every: ms(every),
                        frames,
                        idx: 0,
                        last: String::new(),
                        next: Instant::now(),
                    })
                }
            },
        }
    }

    /// Append the frames due at `now` to `b`.
    pub fn frames_due(&mut self, now: Instant, b: &mut Batch) {
        if let Some(mut h) = self.hero.take() {
            if now >= h.next {
                let n = h.frames.len().max(1);
                let pick = h
                    .frames
                    .get(h.idx % n)
                    .cloned()
                    .unwrap_or_else(|| self.r.cfg.idle_pose());
                if pick != h.last {
                    self.r.img_set(b, "clawd", &pick);
                }
                h.last = pick;
                h.idx += 1;
                h.next = advance(h.next, h.every, now);
            }
            self.hero = Some(h);
        }
        if let Some(mut h) = self.herd.take() {
            if now >= h.next {
                for (item, frames) in &h.manifest {
                    if frames.is_empty() {
                        continue;
                    }
                    let fr = &frames[h.tick % frames.len()];
                    // A frame already on screen is not sent again (the blink
                    // repeats its open frame four times in five).
                    if std::path::Path::new(fr).is_file() && self.r.shown.get(item) != Some(fr) {
                        b.set(item, [format!("background.image={fr}")]);
                        self.r.shown.insert(item.clone(), fr.clone());
                    }
                }
                h.tick += 1;
                h.next = advance(h.next, ms(self.r.cfg.n("herd_ms")), now);
            }
            self.herd = Some(h);
        }
    }
}

/// The next deadline after `at`, without a burst of catch-up frames when the
/// thread fell behind (a sleeping Mac).
fn advance(at: Instant, every: Duration, now: Instant) -> Instant {
    let next = at + every;
    if next <= now {
        now + every
    } else {
        next
    }
}
