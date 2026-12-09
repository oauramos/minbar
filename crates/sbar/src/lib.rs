//! SketchyBar's IPC, without the `sketchybar` client process.
//!
//! The bar registers the bootstrap name `git.felix.<bar name>` (the basename of
//! its executable: `sketchybar` inside MinBar.app). A command is what the
//! client would get as argv, joined with NULs plus a final NUL, sent as one
//! out-of-line descriptor; the bar answers on the reply port, if one is given.
//! An item with `mach_helper=<bootstrap name>` sends its events (the env vars a
//! script would get, `key\0value\0…\0`) to that port instead of running a
//! script: [`EventServer`] is that port.
//!
//! `SBAR_RECORD=<file>`: nothing is sent; every command is appended to the file
//! as one JSON array per line (tests, `minbar` dry runs).

mod mach;

use std::ffi::CString;
use std::fmt;
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use mach::*;

#[derive(Debug)]
pub enum Error {
    /// No bar registered under that name (not running).
    NotRunning(String),
    /// The bar answered with an error (`[!] …`).
    Bar(String),
    /// A Mach call failed.
    Mach(&'static str, i32),
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotRunning(n) => write!(f, "no bar named '{n}' is running"),
            Error::Bar(m) => write!(f, "{}", m.trim_end()),
            Error::Mach(what, kr) => write!(f, "{what} failed ({kr:#x})"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// The bar's name: `BAR_NAME` (SketchyBar exports it to its config and
/// scripts), else `sketchybar`.
pub fn default_bar_name() -> String {
    std::env::var("BAR_NAME")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "sketchybar".into())
}

/// A connection to a running bar. Cheap; the port is looked up lazily and
/// again after the bar restarts.
pub struct Bar {
    name: String,
    port: AtomicU32,
    record: Option<Mutex<Record>>,
}

enum Record {
    Path(std::path::PathBuf),
    File(std::fs::File),
}

impl Default for Bar {
    fn default() -> Self {
        Self::new()
    }
}

impl Bar {
    pub fn new() -> Self {
        Self::named(&default_bar_name())
    }

    pub fn named(name: &str) -> Self {
        // Opened at the first command, so a client that sends nothing leaves
        // no file behind.
        let record = std::env::var_os("SBAR_RECORD")
            .filter(|p| !p.is_empty())
            .map(|p| Mutex::new(Record::Path(std::path::PathBuf::from(p))));
        Bar {
            name: name.to_string(),
            port: AtomicU32::new(0),
            record,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_recording(&self) -> bool {
        self.record.is_some()
    }

    /// Is a bar registered under this name?
    pub fn running(&self) -> bool {
        self.record.is_some() || lookup(&format!("git.felix.{}", self.name)).is_some()
    }

    fn port(&self, fresh: bool) -> Result<mach_port_t> {
        let cached = self.port.load(Ordering::Relaxed);
        if cached != 0 && !fresh {
            return Ok(cached);
        }
        let port = lookup(&format!("git.felix.{}", self.name))
            .ok_or_else(|| Error::NotRunning(self.name.clone()))?;
        self.port.store(port, Ordering::Relaxed);
        Ok(port)
    }

    fn record_line<S: AsRef<str>>(&self, args: &[S]) {
        if let Some(rec) = &self.record {
            let v: Vec<&str> = args.iter().map(|a| a.as_ref()).collect();
            let mut rec = rec.lock().unwrap();
            if let Record::Path(p) = &*rec {
                let f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)
                    .unwrap_or_else(|e| panic!("SBAR_RECORD {}: {e}", p.display()));
                *rec = Record::File(f);
            }
            if let Record::File(f) = &mut *rec {
                let _ = writeln!(f, "{}", serde_json::to_string(&v).unwrap());
            }
        }
    }

    /// Send one command (any number of `--domain …` groups) without waiting
    /// for the answer: errors the bar reports are lost, as with `sketchybar …
    /// >/dev/null 2>&1`.
    pub fn send<S: AsRef<str>>(&self, args: &[S]) -> Result<()> {
        if args.is_empty() {
            return Ok(());
        }
        if self.record.is_some() {
            self.record_line(args);
            return Ok(());
        }
        let payload = serialize(args);
        let mut port = self.port(false)?;
        let mut kr = send_raw(port, &payload, MACH_PORT_NULL);
        if kr != MACH_MSG_SUCCESS {
            port = self.port(true)?;
            kr = send_raw(port, &payload, MACH_PORT_NULL);
        }
        if kr != MACH_MSG_SUCCESS {
            return Err(Error::Mach("mach_msg send", kr));
        }
        Ok(())
    }

    /// Send a whole [`Batch`] (nothing if it is empty).
    pub fn apply(&self, batch: &Batch) -> Result<()> {
        self.send(&batch.args)
    }

    /// Send and wait for the answer, as the `sketchybar` client does: the
    /// bar's text on success, [`Error::Bar`] when it starts with `[!]`.
    pub fn request<S: AsRef<str>>(&self, args: &[S]) -> Result<String> {
        self.request_timeout(args, 2000)
    }

    pub fn request_timeout<S: AsRef<str>>(&self, args: &[S], timeout_ms: u32) -> Result<String> {
        if self.record.is_some() {
            self.record_line(args);
            return Ok(String::new());
        }
        let payload = serialize(args);
        let reply = ReplyPort::new()?;
        let mut port = self.port(false)?;
        let mut kr = send_raw(port, &payload, reply.0);
        if kr != MACH_MSG_SUCCESS {
            port = self.port(true)?;
            kr = send_raw(port, &payload, reply.0);
        }
        if kr != MACH_MSG_SUCCESS {
            return Err(Error::Mach("mach_msg send", kr));
        }
        let text = receive(reply.0, Some(timeout_ms))
            .map(|bytes| String::from_utf8_lossy(trim_nul(&bytes)).into_owned())
            .unwrap_or_default();
        if text.len() > 2 && text.as_bytes()[1] == b'!' {
            return Err(Error::Bar(text));
        }
        Ok(text)
    }

    /// `--query <target>` parsed as JSON (`bar`, `defaults`, `events`, an item…).
    pub fn query(&self, target: &str) -> Result<serde_json::Value> {
        let text = self.request(&["--query", target])?;
        serde_json::from_str(&text).map_err(|e| Error::Bar(format!("[!] query {target}: {e}")))
    }

    /// `--trigger <event> [KEY=value …]`.
    pub fn trigger(&self, event: &str, vars: &[(&str, &str)]) -> Result<()> {
        let mut args = vec!["--trigger".to_string(), event.to_string()];
        args.extend(vars.iter().map(|(k, v)| format!("{k}={v}")));
        self.send(&args)
    }
}

/// The send right registered under a bootstrap name (an item's
/// `mach_helper`), if anyone holds it.
pub fn lookup_port(name: &str) -> Option<u32> {
    lookup(name)
}

/// Send an event to a helper's port as the bar does: `key\0value\0…\0`.
pub fn send_vars(port: u32, vars: &[(String, String)]) -> Result<()> {
    let mut payload = Vec::new();
    for (k, v) in vars {
        payload.extend_from_slice(k.as_bytes());
        payload.push(0);
        payload.extend_from_slice(v.as_bytes());
        payload.push(0);
    }
    payload.push(0);
    let kr = send_raw(port, &payload, MACH_PORT_NULL);
    if kr != MACH_MSG_SUCCESS {
        return Err(Error::Mach("mach_msg send", kr));
    }
    Ok(())
}

fn trim_nul(b: &[u8]) -> &[u8] {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    &b[..end]
}

fn serialize<S: AsRef<str>>(args: &[S]) -> Vec<u8> {
    let mut out = Vec::with_capacity(args.iter().map(|a| a.as_ref().len() + 1).sum::<usize>() + 1);
    for a in args {
        out.extend_from_slice(a.as_ref().as_bytes());
        out.push(0);
    }
    out.push(0);
    out
}

fn lookup(name: &str) -> Option<mach_port_t> {
    let bs = bootstrap_port()?;
    let cname = CString::new(name).ok()?;
    let mut port = MACH_PORT_NULL;
    // SAFETY: valid C string and out-pointer.
    let kr = unsafe { bootstrap_look_up(bs, cname.as_ptr(), &mut port) };
    (kr == KERN_SUCCESS && port != MACH_PORT_NULL).then_some(port)
}

fn send_raw(port: mach_port_t, payload: &[u8], reply: mach_port_t) -> mach_msg_return_t {
    let mut msg = Message {
        header: mach_msg_header_t {
            msgh_bits: if reply != MACH_PORT_NULL {
                msgh_bits_set(
                    MACH_MSG_TYPE_COPY_SEND,
                    MACH_MSG_TYPE_MAKE_SEND,
                    0,
                    MACH_MSGH_BITS_COMPLEX,
                )
            } else {
                msgh_bits_set(
                    MACH_MSG_TYPE_COPY_SEND & MACH_MSGH_BITS_REMOTE_MASK,
                    0,
                    0,
                    MACH_MSGH_BITS_COMPLEX,
                )
            },
            msgh_size: std::mem::size_of::<Message>() as u32,
            msgh_remote_port: port,
            msgh_local_port: reply,
            msgh_voucher_port: MACH_PORT_NULL,
            msgh_id: reply as i32,
        },
        descriptor_count: 1,
        descriptor: mach_msg_ool_descriptor_t {
            address: payload.as_ptr() as *mut _,
            deallocate: 0,
            copy: MACH_MSG_VIRTUAL_COPY,
            pad1: 0,
            type_: MACH_MSG_OOL_DESCRIPTOR,
            size: payload.len() as u32,
        },
    };
    // SAFETY: msg is a complete, correctly sized message; payload outlives the
    // call (the kernel copies it, VIRTUAL_COPY without deallocate). A send
    // timeout keeps a wedged bar from blocking the caller forever.
    unsafe {
        mach_msg(
            &mut msg.header,
            MACH_SEND_MSG | MACH_SEND_TIMEOUT,
            std::mem::size_of::<Message>() as u32,
            0,
            MACH_PORT_NULL,
            1000,
            MACH_PORT_NULL,
        )
    }
}

/// Receive one message on `port` and copy its out-of-line bytes.
fn receive(port: mach_port_t, timeout_ms: Option<u32>) -> Option<Vec<u8>> {
    let mut buf = Buffer::zeroed();
    let (opt, timeout) = match timeout_ms {
        Some(ms) => (MACH_RCV_MSG | MACH_RCV_TIMEOUT, ms),
        None => (MACH_RCV_MSG, MACH_MSG_TIMEOUT_NONE),
    };
    // SAFETY: buf is large enough for the message and its trailer.
    let kr = unsafe {
        mach_msg(
            &mut buf.message.header,
            opt,
            0,
            std::mem::size_of::<Buffer>() as u32,
            port,
            timeout,
            MACH_PORT_NULL,
        )
    };
    if kr != MACH_MSG_SUCCESS {
        return None;
    }
    let desc = buf.message.descriptor;
    let addr = desc.address;
    let size = desc.size as usize;
    let out = if buf.message.header.msgh_bits & MACH_MSGH_BITS_COMPLEX != 0
        && !addr.is_null()
        && size > 0
    {
        // SAFETY: the kernel mapped `size` bytes at `addr` for this message.
        unsafe { std::slice::from_raw_parts(addr as *const u8, size).to_vec() }
    } else {
        Vec::new()
    };
    // SAFETY: releases the out-of-line memory and any port rights received.
    unsafe { mach_msg_destroy(&mut buf.message.header) };
    Some(out)
}

struct ReplyPort(mach_port_t);

impl ReplyPort {
    fn new() -> Result<Self> {
        let task = task_self();
        let mut port = MACH_PORT_NULL;
        // SAFETY: out-pointer to a local; rights on our own task.
        unsafe {
            let kr = mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &mut port);
            if kr != KERN_SUCCESS {
                return Err(Error::Mach("mach_port_allocate", kr));
            }
            let kr = mach_port_insert_right(task, port, port, MACH_MSG_TYPE_MAKE_SEND);
            if kr != KERN_SUCCESS {
                mach_port_mod_refs(task, port, MACH_PORT_RIGHT_RECEIVE, -1);
                return Err(Error::Mach("mach_port_insert_right", kr));
            }
        }
        Ok(ReplyPort(port))
    }
}

impl Drop for ReplyPort {
    fn drop(&mut self) {
        let task = task_self();
        // SAFETY: we own both rights on this port.
        unsafe {
            mach_port_mod_refs(task, self.0, MACH_PORT_RIGHT_RECEIVE, -1);
            mach_port_deallocate(task, self.0);
        }
    }
}

/// One event, as an item's script would see it in its environment: `NAME`,
/// `SENDER`, `INFO`, `BUTTON`, `MODIFIER`, `SCROLL_DELTA`, trigger variables…
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub vars: Vec<(String, String)>,
}

impl Event {
    /// Parse `key\0value\0key\0value\0…\0`.
    pub fn parse(bytes: &[u8]) -> Event {
        let mut parts = bytes.split(|&b| b == 0);
        let mut vars = Vec::new();
        while let Some(k) = parts.next() {
            if k.is_empty() {
                break;
            }
            let v = parts.next().unwrap_or_default();
            vars.push((
                String::from_utf8_lossy(k).into_owned(),
                String::from_utf8_lossy(v).into_owned(),
            ));
        }
        Event { vars }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.vars
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// `NAME`: the item the event is for.
    pub fn name(&self) -> &str {
        self.get("NAME").unwrap_or("")
    }

    /// `SENDER`: the event (`routine`, `forced`, `mouse.clicked`, a custom one…).
    pub fn sender(&self) -> &str {
        self.get("SENDER").unwrap_or("")
    }

    pub fn info(&self) -> &str {
        self.get("INFO").unwrap_or("")
    }

    /// `BUTTON` of a click: `left`, `right`, `other`.
    pub fn button(&self) -> &str {
        self.get("BUTTON").unwrap_or("")
    }

    pub fn set(&mut self, key: &str, value: &str) {
        self.vars.push((key.to_string(), value.to_string()));
    }
}

/// The receiving end of `mach_helper=<name>`: a port registered with the
/// bootstrap server under `name`. Items set to it after it exists send it
/// their events; an item looks the name up when `mach_helper` is set, so
/// a restarted server must set it on its items again.
pub struct EventServer {
    port: mach_port_t,
    name: String,
}

impl EventServer {
    pub fn register(name: &str) -> Result<Self> {
        let task = task_self();
        let bs = bootstrap_port().ok_or(Error::Mach("task_get_special_port", -1))?;
        let cname = CString::new(name).map_err(|_| Error::Mach("bootstrap name", -1))?;
        let mut port = MACH_PORT_NULL;
        // SAFETY: plain Mach calls on our own task with out-pointers to locals.
        unsafe {
            let kr = mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &mut port);
            if kr != KERN_SUCCESS {
                return Err(Error::Mach("mach_port_allocate", kr));
            }
            let mut limits = [MACH_PORT_QLIMIT_LARGE];
            mach_port_set_attributes(
                task,
                port,
                MACH_PORT_LIMITS_INFO,
                limits.as_mut_ptr(),
                MACH_PORT_LIMITS_INFO_COUNT,
            );
            let kr = mach_port_insert_right(task, port, port, MACH_MSG_TYPE_MAKE_SEND);
            if kr != KERN_SUCCESS {
                return Err(Error::Mach("mach_port_insert_right", kr));
            }
            let kr = bootstrap_register(bs, cname.as_ptr(), port);
            if kr != KERN_SUCCESS {
                mach_port_mod_refs(task, port, MACH_PORT_RIGHT_RECEIVE, -1);
                return Err(Error::Mach("bootstrap_register", kr));
            }
        }
        Ok(EventServer {
            port,
            name: name.to_string(),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Block until the next event.
    pub fn recv(&self) -> Option<Event> {
        receive(self.port, None).map(|b| Event::parse(&b))
    }

    /// The next event, or None after `ms` milliseconds.
    pub fn recv_timeout(&self, ms: u32) -> Option<Event> {
        receive(self.port, Some(ms)).map(|b| Event::parse(&b))
    }

    /// Deliver an event to this server as the bar would (tests, benchmarks).
    pub fn post(name: &str, ev: &Event) -> Result<()> {
        let port = lookup(name).ok_or_else(|| Error::NotRunning(name.to_string()))?;
        let mut payload = Vec::new();
        for (k, v) in &ev.vars {
            payload.extend_from_slice(k.as_bytes());
            payload.push(0);
            payload.extend_from_slice(v.as_bytes());
            payload.push(0);
        }
        payload.push(0);
        let kr = send_raw(port, &payload, MACH_PORT_NULL);
        if kr != MACH_MSG_SUCCESS {
            return Err(Error::Mach("mach_msg send", kr));
        }
        Ok(())
    }
}

// SAFETY: a port name is a plain integer valid across the task's threads.
unsafe impl Send for EventServer {}
unsafe impl Sync for EventServer {}

/// The bar's side of the protocol, for tests and benchmarks: registers
/// `git.felix.<name>` and receives what clients send, answering requests the
/// way the bar does. Not for use next to a real bar of the same name.
pub struct BarServer {
    port: mach_port_t,
    name: String,
}

/// One message a client sent to a [`BarServer`].
pub struct Request {
    /// The client's argv, as it would have run `sketchybar …`.
    pub args: Vec<String>,
    reply: mach_port_t,
}

impl Request {
    /// Does the client wait for an answer?
    pub fn wants_reply(&self) -> bool {
        self.reply != MACH_PORT_NULL
    }

    /// Answer (a client waiting gets `text`; one not waiting gets nothing).
    pub fn reply(mut self, text: &str) {
        if self.reply != MACH_PORT_NULL {
            let mut payload = text.as_bytes().to_vec();
            payload.push(0);
            send_raw(self.reply, &payload, MACH_PORT_NULL);
            // SAFETY: the send right came with the message and is ours.
            unsafe { mach_port_deallocate(task_self(), self.reply) };
            self.reply = MACH_PORT_NULL;
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if self.reply != MACH_PORT_NULL {
            // SAFETY: as in reply.
            unsafe { mach_port_deallocate(task_self(), self.reply) };
        }
    }
}

impl BarServer {
    pub fn register(bar_name: &str) -> Result<Self> {
        let s = EventServer::register(&format!("git.felix.{bar_name}"))?;
        let port = s.port;
        let name = s.name.clone();
        std::mem::forget(s);
        Ok(BarServer { port, name })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The next message, or None after `timeout_ms`.
    pub fn recv(&self, timeout_ms: Option<u32>) -> Option<Request> {
        let mut buf = Buffer::zeroed();
        let (opt, timeout) = match timeout_ms {
            Some(ms) => (MACH_RCV_MSG | MACH_RCV_TIMEOUT, ms),
            None => (MACH_RCV_MSG, MACH_MSG_TIMEOUT_NONE),
        };
        // SAFETY: buf is large enough for the message and its trailer.
        let kr = unsafe {
            mach_msg(
                &mut buf.message.header,
                opt,
                0,
                std::mem::size_of::<Buffer>() as u32,
                self.port,
                timeout,
                MACH_PORT_NULL,
            )
        };
        if kr != MACH_MSG_SUCCESS {
            return None;
        }
        let desc = buf.message.descriptor;
        let (addr, size) = (desc.address, desc.size as usize);
        let bytes = if !addr.is_null() && size > 0 {
            // SAFETY: the kernel mapped `size` bytes at `addr` for this message.
            unsafe { std::slice::from_raw_parts(addr as *const u8, size).to_vec() }
        } else {
            Vec::new()
        };
        // Keep the reply right out of the destroy, which frees the rest.
        let reply = buf.message.header.msgh_remote_port;
        buf.message.header.msgh_remote_port = MACH_PORT_NULL;
        // SAFETY: releases the out-of-line memory.
        unsafe { mach_msg_destroy(&mut buf.message.header) };
        let mut args = Vec::new();
        for part in bytes.split(|&b| b == 0) {
            if part.is_empty() {
                break;
            }
            args.push(String::from_utf8_lossy(part).into_owned());
        }
        Some(Request { args, reply })
    }
}

// SAFETY: a port name is a plain integer valid across the task's threads.
unsafe impl Send for BarServer {}
unsafe impl Sync for BarServer {}

/// A list of commands sent as one message, in order. Mirrors the shell:
/// `b.add_item("clock", "right").set("clock", ["update_freq=10", …])`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    pub args: Vec<String>,
}

impl Batch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.args.is_empty()
    }

    pub fn clear(&mut self) {
        self.args.clear();
    }

    pub fn arg(&mut self, a: impl Into<String>) -> &mut Self {
        self.args.push(a.into());
        self
    }

    pub fn args<I, S>(&mut self, it: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(it.into_iter().map(Into::into));
        self
    }

    /// `--bar k=v …`
    pub fn bar<I, S>(&mut self, props: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.arg("--bar").args(props)
    }

    /// `--default k=v …`
    pub fn default_props<I, S>(&mut self, props: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.arg("--default").args(props)
    }

    /// `--add item <name> <position>`
    pub fn add_item(&mut self, name: &str, position: &str) -> &mut Self {
        self.args(["--add", "item", name, position])
    }

    /// `--add event <name>`
    pub fn add_event(&mut self, name: &str) -> &mut Self {
        self.args(["--add", "event", name])
    }

    /// `--add bracket <name> <member…>`
    pub fn add_bracket<I, S>(&mut self, name: &str, members: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args(["--add", "bracket", name]).args(members)
    }

    /// `--set <name> k=v …`
    pub fn set<I, S>(&mut self, name: &str, props: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args(["--set", name]).args(props)
    }

    /// `--subscribe <name> <event…>`
    pub fn subscribe<I, S>(&mut self, name: &str, events: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args(["--subscribe", name]).args(events)
    }

    /// `--move <name> before|after <other>`
    pub fn move_item(&mut self, name: &str, where_: &str, other: &str) -> &mut Self {
        self.args(["--move", name, where_, other])
    }

    /// `--remove <name or /regex/>`
    pub fn remove(&mut self, name: &str) -> &mut Self {
        self.args(["--remove", name])
    }

    /// `--animate <curve> <frames>`: applies to the `--set`s after it in this message.
    pub fn animate(&mut self, curve: &str, frames: u32) -> &mut Self {
        self.args(["--animate", curve, &frames.to_string()])
    }

    /// `--trigger <event> [K=V …]`
    pub fn trigger(&mut self, event: &str, vars: &[(&str, &str)]) -> &mut Self {
        self.args(["--trigger", event]);
        for (k, v) in vars {
            self.arg(format!("{k}={v}"));
        }
        self
    }

    /// `--update`
    pub fn update(&mut self) -> &mut Self {
        self.arg("--update")
    }

    pub fn extend(&mut self, other: &Batch) -> &mut Self {
        self.args.extend(other.args.iter().cloned());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_roundtrip() {
        let ev = Event::parse(b"NAME\0cpu\0SENDER\0routine\0INFO\0\0\0");
        assert_eq!(ev.name(), "cpu");
        assert_eq!(ev.sender(), "routine");
        assert_eq!(ev.get("INFO"), Some(""));
        assert_eq!(ev.vars.len(), 3);
    }

    #[test]
    fn serialize_matches_client() {
        assert_eq!(serialize(&["--set", "a", "b=c"]), b"--set\0a\0b=c\0\0");
    }

    #[test]
    fn batch_builds_shell_order() {
        let mut b = Batch::new();
        b.add_item("clock", "right")
            .set("clock", ["update_freq=10", "icon=x"])
            .subscribe("clock", ["system_woke"]);
        assert_eq!(
            b.args,
            [
                "--add",
                "item",
                "clock",
                "right",
                "--set",
                "clock",
                "update_freq=10",
                "icon=x",
                "--subscribe",
                "clock",
                "system_woke"
            ]
        );
    }
}
