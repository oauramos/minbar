//! `--animate <curve> <frames>`: numeric properties set in the same message
//! move to their new value over `frames` 60 Hz frames (animation.c).

use std::time::Instant;

use crate::item::Id;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    Int(i32),
    Float(f32),
    /// A color: each of the four bytes moves on its own.
    Bytes(u32),
}

impl Val {
    pub fn format(&self) -> String {
        match self {
            Val::Int(v) => v.to_string(),
            Val::Float(v) => v.to_string(),
            Val::Bytes(v) => format!("0x{v:08x}"),
        }
    }

    pub fn parse_like(&self, s: &str) -> Val {
        match self {
            Val::Int(_) => Val::Int(crate::parse::to_int(s)),
            Val::Float(_) => Val::Float(crate::parse::to_float(s)),
            Val::Bytes(_) => Val::Bytes(crate::parse::to_u32(s)),
        }
    }
}

/// Whose property: an item, the `--default` item or the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Item(Id),
    Default,
    Bar,
}

#[derive(Clone, Debug)]
pub struct Animation {
    pub target: Target,
    pub key: String,
    pub from: Val,
    pub to: Val,
    /// Seconds.
    pub duration: f64,
    pub curve: u8,
    /// Set when the message that created it ends (animator_lock).
    pub start: Option<Instant>,
}

fn curve(c: u8, x: f64) -> f64 {
    match c {
        b't' => {
            let a: f64 = 0.52;
            a * (2.0 * (1.0 / (2.0 * a)).atanh() * (x - 0.5)).tanh() + 0.5
        }
        b's' => (std::f64::consts::PI / 2.0 * x).sin(),
        b'q' => x * x,
        b'e' => x * (x - 1.0).exp(),
        b'c' => (1.0f32 - ((x as f32) - 1.0).powf(2.0)).sqrt() as f64,
        _ => x,
    }
}

#[derive(Default)]
pub struct Animator {
    /// Set by `--animate` for the rest of the message.
    pub curve: u8,
    pub duration: u32,
    pub list: Vec<Animation>,
}

impl Animator {
    pub fn active(&self) -> bool {
        self.duration > 0
    }

    pub fn cancel(&mut self, target: Target, key: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|a| !(a.target == target && a.key == key));
        before != self.list.len()
    }

    pub fn cancel_target(&mut self, target: Target) {
        self.list.retain(|a| a.target != target);
    }

    pub fn add(&mut self, target: Target, key: &str, from: Val, to: Val) {
        self.cancel(target, key);
        self.list.push(Animation {
            target,
            key: key.to_string(),
            from,
            to,
            duration: self.duration as f64 / 60.0,
            curve: self.curve,
            start: None,
        });
    }

    /// The message ended: its animations start now.
    pub fn lock(&mut self, now: Instant) {
        for a in &mut self.list {
            if a.start.is_none() {
                a.start = Some(now);
            }
        }
        self.curve = 0;
        self.duration = 0;
    }

    pub fn running(&self) -> bool {
        self.list.iter().any(|a| a.start.is_some())
    }

    /// One frame: the (target, key, value) to apply; finished animations
    /// are dropped after giving their final value.
    pub fn step(&mut self, now: Instant) -> Vec<(Target, String, String)> {
        let mut out = Vec::new();
        self.list.retain(|a| {
            let Some(start) = a.start else { return true };
            let t = if a.duration > 0.0 {
                now.duration_since(start).as_secs_f64() / a.duration
            } else {
                1.0
            };
            let last = t >= 1.0;
            let s = if last {
                1.0
            } else {
                curve(a.curve, t.clamp(0.0, 1.0))
            };
            let v = match (a.from, a.to) {
                (Val::Int(f), Val::Int(e)) => {
                    if last {
                        Val::Int(e)
                    } else {
                        Val::Int(((1.0 - s) * f as f64 + s * e as f64 + 0.5) as i32)
                    }
                }
                (Val::Float(f), Val::Float(e)) => {
                    Val::Float(((1.0 - s) * f as f64 + s * e as f64) as f32)
                }
                (Val::Bytes(f), Val::Bytes(e)) => {
                    let (fb, eb) = (f.to_le_bytes(), e.to_le_bytes());
                    let mut b = [0u8; 4];
                    for i in 0..4 {
                        b[i] = ((1.0 - s) * fb[i] as f64 + s * eb[i] as f64) as u8;
                    }
                    Val::Bytes(u32::from_le_bytes(b))
                }
                (_, e) => e,
            };
            out.push((a.target, a.key.clone(), v.format()));
            !last
        });
        out
    }
}
