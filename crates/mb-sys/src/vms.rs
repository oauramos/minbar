//! Virtual machines on this Mac, found the way the rest of mb-sys reads the
//! system: no tool runs to look.
//!
//! Every VM is a process. Virtualization.framework runs each VM in an XPC
//! service of its own, `com.apple.Virtualization.VirtualMachine` (Colima and
//! Lima with vz, Docker Desktop, OrbStack, Podman's applehv, UTM's Apple mode,
//! Tart), and that process keeps the VM's disk open: the disk's path names the
//! manager and the VM. The rest run a VMM of their own (krunkit,
//! `qemu-system-*`, UTM's QEMULauncher, Parallels' `prl_vm_app`, VMware's
//! `vmware-vmx`, VirtualBox's `VBoxHeadless`), named by their disk or their
//! arguments. OrbStack's VMM is its own (not Virtualization.framework), and so
//! is Docker Desktop's Docker VMM: any of their apps' processes that holds
//! their VM's disk open is the VM, whatever it is called. Launchers
//! (`limactl`, `vfkit`) are not VMs: their VM is the XPC service they start.
//!
//! Stopping, starting and the rest go through each manager's own CLI (or its
//! app), off the polling path: they block for up to minutes.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{apps, procs};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Colima,
    Lima,
    Docker,
    OrbStack,
    Podman,
    Rancher,
    Utm,
    Tart,
    Parallels,
    Vmware,
    VirtualBox,
    Qemu,
    Other,
}

/// Docker Desktop's, OrbStack's… bundle ids.
const DOCKER_APP: &str = "com.docker.docker";
const ORBSTACK_APP: &str = "dev.kdrag0n.MacVirt";

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Colima => "Colima",
            Kind::Lima => "Lima",
            Kind::Docker => "Docker Desktop",
            Kind::OrbStack => "OrbStack",
            Kind::Podman => "Podman",
            Kind::Rancher => "Rancher Desktop",
            Kind::Utm => "UTM",
            Kind::Tart => "Tart",
            Kind::Parallels => "Parallels",
            Kind::Vmware => "VMware Fusion",
            Kind::VirtualBox => "VirtualBox",
            Kind::Qemu => "QEMU",
            Kind::Other => "VM",
        }
    }

    /// Stop, kill, restart, start and a shell: the managers MinBar drives.
    /// The others are counted and shown, and opened in their app.
    pub fn managed(self) -> bool {
        matches!(
            self,
            Kind::Colima | Kind::Lima | Kind::Docker | Kind::OrbStack | Kind::Podman
        )
    }

    /// Its Simple Icons glyph, when Simple Icons has the brand.
    pub fn slug(self) -> Option<&'static str> {
        match self {
            Kind::Docker => Some("docker"),
            Kind::Podman => Some("podman"),
            Kind::Rancher => Some("rancher"),
            Kind::Vmware => Some("vmware"),
            Kind::VirtualBox => Some("virtualbox"),
            Kind::Qemu => Some("qemu"),
            _ => None,
        }
    }

    /// The app that shows its VMs.
    pub fn bundle_id(self) -> Option<&'static str> {
        match self {
            Kind::Docker => Some(DOCKER_APP),
            Kind::OrbStack => Some(ORBSTACK_APP),
            Kind::Podman => Some("io.podman_desktop.PodmanDesktop"),
            Kind::Rancher => Some("io.rancherdesktop.app"),
            Kind::Utm => Some("com.utmapp.UTM"),
            Kind::Parallels => Some("com.parallels.desktop.console"),
            Kind::Vmware => Some("com.vmware.fusion"),
            Kind::VirtualBox => Some("org.virtualbox.app.VirtualBox"),
            _ => None,
        }
    }

    fn id_prefix(self) -> &'static str {
        match self {
            Kind::Colima => "colima",
            Kind::Lima => "lima",
            Kind::Docker => "docker",
            Kind::OrbStack => "orbstack",
            Kind::Podman => "podman",
            Kind::Rancher => "rancher",
            Kind::Utm => "utm",
            Kind::Tart => "tart",
            Kind::Parallels => "parallels",
            Kind::Vmware => "vmware",
            Kind::VirtualBox => "virtualbox",
            Kind::Qemu => "qemu",
            Kind::Other => "vm",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vm {
    pub kind: Kind,
    /// Its name in its manager: a Colima profile, a Lima instance, a Podman
    /// machine, a UTM VM…; empty for a manager of one VM (Docker Desktop,
    /// OrbStack, Rancher Desktop).
    pub name: String,
    /// What its manager's CLI needs in its environment: `LIMA_HOME` for a
    /// Lima instance outside `~/.lima`, `CONTAINERS_MACHINE_PROVIDER` for a
    /// Podman machine (Podman finds a machine under its provider only).
    pub env: Vec<(String, String)>,
    /// The process running it; 0 while it is stopped.
    pub pid: i32,
    /// When it started, Unix seconds; 0 while it is stopped.
    pub started: u64,
    /// What it costs in memory (its process's footprint), bytes.
    pub memory: u64,
}

impl Vm {
    fn stopped(kind: Kind, name: &str) -> Vm {
        Vm {
            kind,
            name: name.to_string(),
            env: Vec::new(),
            pid: 0,
            started: 0,
            memory: 0,
        }
    }

    pub fn running(&self) -> bool {
        self.pid > 0
    }

    /// `colima:default`, `podman:podman-machine-default`, `docker`: what the
    /// CLI and the bar's menus call it.
    pub fn id(&self) -> String {
        if self.name.is_empty() {
            self.kind.id_prefix().to_string()
        } else {
            format!("{}:{}", self.kind.id_prefix(), self.name)
        }
    }

    /// `Colima default`, `Docker Desktop`, `UTM · Ubuntu`.
    pub fn label(&self) -> String {
        match self.kind {
            _ if self.name.is_empty() => self.kind.label().to_string(),
            Kind::Podman if self.name == "podman-machine-default" => "Podman".to_string(),
            Kind::Colima | Kind::Lima | Kind::Podman => {
                format!("{} {}", self.kind.label(), self.name)
            }
            _ => format!("{} · {}", self.kind.label(), self.name),
        }
    }

    /// Seconds since it started (0 while stopped).
    pub fn uptime(&self, now: u64) -> u64 {
        if self.running() {
            now.saturating_sub(self.started)
        } else {
            0
        }
    }

    /// Running for more than `hours` (0: never stale).
    pub fn stale(&self, now: u64, hours: u64) -> bool {
        hours > 0 && self.running() && self.uptime(now) > hours * 3600
    }
}

/// Where the managers keep their VMs: `$HOME`, and `$LIMA_HOME` (`~/.lima`).
#[derive(Clone, Debug)]
pub struct Homes {
    pub home: PathBuf,
    pub lima: PathBuf,
}

impl Homes {
    pub fn from_env() -> Homes {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let lima = std::env::var_os("LIMA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".lima"));
        Homes { home, lima }
    }

    /// Where Colima keeps its profiles: `$COLIMA_HOME`, `~/.colima`,
    /// `~/.config/colima`.
    fn colima(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::env::var_os("COLIMA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .into_iter()
            .collect();
        v.push(self.home.join(".colima"));
        v.push(self.home.join(".config/colima"));
        v
    }
}

/// What a path says about the VM it belongs to: its manager, its name, and
/// its manager's environment (see [`Vm::env`]).
type Found = (Kind, String, Vec<(String, String)>);

/// `LIMA_HOME`, when it is not the default.
fn lima_env(homes: &Homes) -> Vec<(String, String)> {
    if homes.lima == homes.home.join(".lima") {
        Vec::new()
    } else {
        vec![(
            "LIMA_HOME".to_string(),
            homes.lima.to_string_lossy().into_owned(),
        )]
    }
}

/// The provider a Podman machine lives under, for its CLI.
fn podman_env(provider: &str) -> Vec<(String, String)> {
    vec![(
        "CONTAINERS_MACHINE_PROVIDER".to_string(),
        provider.to_string(),
    )]
}

/// The components of `p`, as text.
fn parts(p: &Path) -> Vec<String> {
    p.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

/// A Lima instance directory's name, from what follows the Lima home: the
/// instance, or `_disks/<instance>`; `_config`, `_networks`… are not VMs.
fn lima_instance(rest: &[String]) -> Option<String> {
    let first = rest.first()?;
    let inst = if first == "_disks" {
        rest.get(1)?
    } else {
        first
    };
    (!inst.starts_with('_') && !inst.is_empty()).then(|| inst.clone())
}

/// A Colima profile from its Lima instance: `colima` is `default`,
/// `colima-<profile>` the others.
fn colima_profile(inst: &str) -> String {
    match inst.strip_prefix("colima-") {
        Some(p) if !p.is_empty() => p.to_string(),
        _ if inst == "colima" => "default".to_string(),
        _ => inst.to_string(),
    }
}

/// `podman-machine-default-arm64.raw` → `podman-machine-default`; its EFI
/// variable store, `efi-bl-podman-machine-default`, the first file its VM
/// opens, names it too.
fn machine_name(file: &str) -> String {
    let mut s = file.strip_prefix("efi-bl-").unwrap_or(file).to_string();
    for ext in [".zst", ".xz", ".gz"] {
        if let Some(t) = s.strip_suffix(ext) {
            s = t.to_string();
        }
    }
    for ext in [".raw", ".qcow2", ".img", ".json", ".ign"] {
        if let Some(t) = s.strip_suffix(ext) {
            s = t.to_string();
            break;
        }
    }
    for arch in ["-arm64", "-aarch64", "-amd64", "-x86_64"] {
        if let Some(t) = s.strip_suffix(arch) {
            return t.to_string();
        }
    }
    s
}

/// A bundle-like component's name: `Ubuntu.utm` → `Ubuntu`.
fn stem_of(comp: &str, ext: &str) -> Option<String> {
    comp.strip_suffix(ext)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Which VM a file it holds open (or names in its arguments) belongs to.
fn from_path(p: &Path, homes: &Homes) -> Option<Found> {
    let c = parts(p);
    // Colima: <colima home>/_lima/<instance>/…, its own Lima home.
    if let Some(i) = c.iter().position(|s| s == "_lima") {
        if i > 0 && (c[i - 1] == ".colima" || c[i - 1] == "colima") {
            let inst = lima_instance(&c[i + 1..])?;
            return Some((Kind::Colima, colima_profile(&inst), Vec::new()));
        }
    }
    // Rancher Desktop: Lima under its Application Support.
    if c.windows(2)
        .any(|w| w[0] == "rancher-desktop" && w[1] == "lima")
    {
        return Some((Kind::Rancher, String::new(), Vec::new()));
    }
    // Lima: $LIMA_HOME/<instance>/…
    if let Ok(rest) = p.strip_prefix(&homes.lima) {
        let inst = lima_instance(&parts(rest))?;
        return Some((Kind::Lima, inst, lima_env(homes)));
    }
    // Docker Desktop's disk (Docker.raw, or .qcow2), not the logs and
    // settings its app keeps open in the same container.
    let file = c.last().map(String::as_str).unwrap_or("");
    if c.iter().any(|s| s == "com.docker.docker")
        && (c.windows(2).any(|w| w[0] == "Data" && w[1] == "vms") || file.starts_with("Docker."))
    {
        return Some((Kind::Docker, String::new(), Vec::new()));
    }
    // OrbStack's: data.img (data.img.raw), under ~/.orbstack or its group
    // container (<team id>.dev.orbstack); not its logs.
    if c.iter()
        .any(|s| s == ".orbstack" || s.ends_with(".dev.orbstack"))
        && file.starts_with("data.img")
    {
        return Some((Kind::OrbStack, String::new(), Vec::new()));
    }
    // Podman: …/containers/podman/machine/<provider>/<name>-<arch>.raw
    if let Some(i) = c
        .windows(3)
        .position(|w| w[0] == "containers" && w[1] == "podman" && w[2] == "machine")
    {
        let provider = c.get(i + 3)?;
        let entry = c.get(i + 4)?;
        return Some((Kind::Podman, machine_name(entry), podman_env(provider)));
    }
    if let Some(n) = c.iter().find_map(|s| stem_of(s, ".utm")) {
        return Some((Kind::Utm, n, Vec::new()));
    }
    if let Some(i) = c.windows(2).position(|w| w[0] == ".tart" && w[1] == "vms") {
        return Some((Kind::Tart, c.get(i + 2)?.clone(), Vec::new()));
    }
    if let Some(n) = c.iter().find_map(|s| stem_of(s, ".pvm")) {
        return Some((Kind::Parallels, n, Vec::new()));
    }
    if let Some(n) = c
        .iter()
        .find_map(|s| stem_of(s, ".vmwarevm").or_else(|| stem_of(s, ".vmx")))
    {
        return Some((Kind::Vmware, n, Vec::new()));
    }
    if let Some(i) = c.iter().position(|s| s == "VirtualBox VMs") {
        return Some((Kind::VirtualBox, c.get(i + 1)?.clone(), Vec::new()));
    }
    None
}

/// The paths inside an argument: `file=/a/disk,if=virtio` holds `/a/disk`.
fn arg_paths(arg: &str) -> Vec<PathBuf> {
    arg.split([',', '='])
        .filter(|s| s.starts_with('/'))
        .map(PathBuf::from)
        .collect()
}

/// A VM nothing above names: called after its disk (`ubuntu/disk.img` is
/// `ubuntu`).
fn disk_name(files: &[PathBuf]) -> Option<String> {
    const DISKS: [&str; 7] = ["img", "raw", "qcow2", "iso", "dmg", "vdi", "asif"];
    const GENERIC: [&str; 7] = ["disk", "data", "root", "main", "boot", "nvram", "efi"];
    let disk = files.iter().find(|f| {
        f.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| DISKS.contains(&e.to_ascii_lowercase().as_str()))
    })?;
    let stem = disk.file_stem()?.to_string_lossy().into_owned();
    if GENERIC.contains(&stem.to_ascii_lowercase().as_str()) {
        let dir = disk.parent()?.file_name()?.to_string_lossy().into_owned();
        // A bundle's extension is not part of the name.
        Some(
            dir.rsplit_once('.')
                .map_or(dir.clone(), |(n, _)| n.to_string()),
        )
    } else {
        Some(stem)
    }
}

/// The value after `flag` in `argv`.
fn flag_value(argv: &[String], flag: &str) -> Option<String> {
    argv.iter()
        .position(|a| a == flag)
        .and_then(|i| argv.get(i + 1))
        .cloned()
}

/// A process of Docker Desktop's or OrbStack's app: their VMMs are their
/// own, under names that change between releases (`com.docker.krun`, then
/// Docker VMM's; OrbStack's helper), so it is the disk they hold that tells.
fn app_vmm(exe: &Path) -> bool {
    let p = exe.to_string_lossy();
    p.contains("/Docker.app/Contents/") || p.contains("/OrbStack.app/Contents/")
}

/// Is a process with this executable a VM (or a VM's own VMM) worth asking
/// for its arguments and files? Cheap: the polling path asks it of every pid.
pub fn candidate(exe: &Path) -> bool {
    let Some(base) = exe.file_name().and_then(|b| b.to_str()) else {
        return false;
    };
    app_vmm(exe)
        || matches!(
            base,
            "com.apple.Virtualization.VirtualMachine"
                | "QEMULauncher"
                | "krunkit"
                | "com.docker.krun"
                | "prl_vm_app"
                | "vmware-vmx"
                | "VBoxHeadless"
                | "VirtualBoxVM"
        )
        || base.starts_with("qemu-system-")
}

/// Does `classify` need the files it holds open (the VMMs that name their
/// disk only there)?
fn wants_files(exe: &Path) -> bool {
    app_vmm(exe)
        || exe.file_name().and_then(|b| b.to_str()).is_some_and(|b| {
            matches!(
                b,
                "com.apple.Virtualization.VirtualMachine" | "QEMULauncher" | "krunkit"
            ) || b.starts_with("qemu-system-")
        })
}

/// Which VM a process is, from its executable, its arguments and the files
/// it holds open. None when it is not one.
pub fn classify(exe: &Path, argv: &[String], files: &[PathBuf], homes: &Homes) -> Option<Found> {
    let base = exe.file_name()?.to_str()?;
    if !candidate(exe) {
        return None;
    }
    let by_files = || files.iter().find_map(|f| from_path(f, homes));
    let by_args = || {
        argv.iter()
            .skip(1)
            .flat_map(|a| arg_paths(a))
            .find_map(|p| from_path(&p, homes))
    };
    let exe_text = exe.to_string_lossy();
    if app_vmm(exe) && base != "com.docker.krun" {
        // Only the one holding its VM's disk is the VM.
        return by_files().filter(|(k, _, _)| matches!(k, Kind::Docker | Kind::OrbStack));
    }
    match base {
        "com.apple.Virtualization.VirtualMachine" => by_files().or_else(|| {
            Some((
                Kind::Other,
                disk_name(files).unwrap_or_default(),
                Vec::new(),
            ))
        }),
        "com.docker.krun" => Some((Kind::Docker, String::new(), Vec::new())),
        "prl_vm_app" => by_args()
            .or_else(by_files)
            .or_else(|| Some((Kind::Parallels, String::new(), Vec::new()))),
        "vmware-vmx" => by_args().or_else(|| Some((Kind::Vmware, String::new(), Vec::new()))),
        "VBoxHeadless" | "VirtualBoxVM" => {
            let name = flag_value(argv, "--comment")
                .or_else(|| flag_value(argv, "--startvm"))
                .unwrap_or_default();
            Some((Kind::VirtualBox, name, Vec::new()))
        }
        _ if exe_text.contains("/UTM.app/") => {
            let name = match by_args().or_else(by_files) {
                Some((Kind::Utm, n, _)) => n,
                _ => flag_value(argv, "-name").unwrap_or_default(),
            };
            Some((Kind::Utm, name, Vec::new()))
        }
        // qemu-system-*, krunkit: a Lima, Colima or Podman VM, or one of
        // their own.
        _ => by_args().or_else(by_files).or_else(|| {
            let name = flag_value(argv, "-name")
                .map(|n| n.split(',').next().unwrap_or("").to_string())
                .filter(|n| !n.is_empty())
                .or_else(|| disk_name(files))
                .unwrap_or_default();
            Some((Kind::Qemu, name, Vec::new()))
        }),
    }
}

/// The VMs running now, by label. One `proc_pidpath` per process, and the
/// arguments and open files of the few that are VMs: cheap enough to poll.
pub fn running() -> Vec<Vm> {
    let homes = Homes::from_env();
    let mut out: Vec<Vm> = Vec::new();
    for pid in procs::all_pids() {
        let Some(exe) = procs::exe_of(pid) else {
            continue;
        };
        if !candidate(&exe) {
            continue;
        }
        let argv = procs::argv(pid).unwrap_or_default();
        let files = if wants_files(&exe) {
            // An app's VMM opens its logs and sockets first.
            procs::open_files(pid, if app_vmm(&exe) { 512 } else { 64 })
        } else {
            Vec::new()
        };
        let Some((kind, name, env)) = classify(&exe, &argv, &files, &homes) else {
            continue;
        };
        let vm = Vm {
            kind,
            name,
            env,
            pid,
            started: procs::start_time(pid).unwrap_or(0),
            memory: procs::footprint(pid).unwrap_or(0),
        };
        // One VM, two processes (a launcher's VMM and its XPC service):
        // the larger is the VM.
        match out.iter_mut().find(|v| v.id() == vm.id()) {
            Some(v) if vm.memory > v.memory => *v = vm,
            Some(_) => {}
            None => out.push(vm),
        }
    }
    out.sort_by_key(|v| v.label().to_ascii_lowercase());
    out
}

/// The VMs MinBar can start that are not in `running`: Colima profiles, Lima
/// instances, Podman machines, Docker Desktop and OrbStack when installed.
/// Reads directories only (and asks Launch Services about two apps).
pub fn stopped(running: &[Vm]) -> Vec<Vm> {
    let homes = Homes::from_env();
    let mut out: Vec<Vm> = Vec::new();
    let mut push = |vm: Vm| {
        if !running.iter().any(|r| r.id() == vm.id()) && !out.iter().any(|o| o.id() == vm.id()) {
            out.push(vm);
        }
    };
    let dirs = |base: &Path, marker: &str| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(base)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (!name.starts_with('_')
                    && !name.starts_with('.')
                    && e.path().join(marker).is_file())
                .then_some(name)
            })
            .collect();
        v.sort();
        v
    };
    for base in homes.colima() {
        for profile in dirs(&base, "colima.yaml") {
            push(Vm::stopped(Kind::Colima, &profile));
        }
    }
    for inst in dirs(&homes.lima, "lima.yaml") {
        let mut vm = Vm::stopped(Kind::Lima, &inst);
        vm.env = lima_env(&homes);
        push(vm);
    }
    for (n, provider) in podman_machines(&homes.home) {
        let mut vm = Vm::stopped(Kind::Podman, &n);
        vm.env = podman_env(&provider);
        push(vm);
    }
    if apps::installed(DOCKER_APP) {
        push(Vm::stopped(Kind::Docker, ""));
    }
    if apps::installed(ORBSTACK_APP) {
        push(Vm::stopped(Kind::OrbStack, ""));
    }
    out
}

/// Podman's machines, by their config: `<name>.json` per provider directory
/// (applehv, libkrun, qemu), under ~/.local/share (Podman 5) or ~/.config
/// (Podman 4).
fn podman_machines(home: &Path) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for base in [
        ".local/share/containers/podman/machine",
        ".config/containers/podman/machine",
    ] {
        for provider in std::fs::read_dir(home.join(base))
            .into_iter()
            .flatten()
            .flatten()
        {
            if !provider.path().is_dir() {
                continue;
            }
            let prov = provider.file_name().to_string_lossy().into_owned();
            for e in std::fs::read_dir(provider.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                let n = e.file_name().to_string_lossy().into_owned();
                if let Some(name) = n.strip_suffix(".json") {
                    if !found.iter().any(|(x, _)| x == name) {
                        found.push((name.to_string(), prov.clone()));
                    }
                }
            }
        }
    }
    found.sort();
    found
}

// ---------------------------------------------------------------- actions

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// The manager's own stop: the guest shuts down.
    Stop,
    /// Forced: the manager's force flag, or the VM's process killed.
    Kill,
    Restart,
    Start,
}

impl Verb {
    pub fn label(self) -> &'static str {
        match self {
            Verb::Stop => "Stop",
            Verb::Kill => "Kill",
            Verb::Restart => "Restart",
            Verb::Start => "Start",
        }
    }
}

const STOP_LIMIT: Duration = Duration::from_secs(180);
const KILL_GRACE: Duration = Duration::from_secs(3);

/// `name` on PATH, or why not.
fn tool(name: &str) -> Result<String, String> {
    procs::which(name)
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| format!("{name} not found on PATH"))
}

fn run(
    program: &str,
    args: &[&str],
    env: &[(String, String)],
    limit: Duration,
) -> Result<(), String> {
    crate::cmd::status_env(program, args, env, limit).map_err(|e| e.to_string())
}

/// Start `argv` on its own (`env` first when there is one), so a VM that is
/// starting outlives the bar: it takes a minute, and nothing waits for it.
fn detach(env: &[(String, String)], argv: &[&str]) -> Result<(), String> {
    let pairs: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mut full: Vec<&str> = Vec::new();
    if !pairs.is_empty() {
        full.push("/usr/bin/env");
        full.extend(pairs.iter().map(String::as_str));
    }
    full.extend(argv);
    procs::spawn_detached(&full)
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", argv.first().unwrap_or(&"")))
}

/// SIGTERM, then SIGKILL, every process of the app with `bundle_id`.
fn kill_app(bundle_id: &str) {
    let Some(app) = apps::path(bundle_id) else {
        return;
    };
    for pid in procs::all_pids() {
        if procs::exe_of(pid).is_some_and(|p| p.starts_with(&app)) {
            procs::terminate(pid, KILL_GRACE);
        }
    }
}

/// Does `argv` belong to Podman machine `name`: its disk, its EFI store or
/// its proxy's socket (`…/<name>-arm64.raw`, `efi-bl-<name>`,
/// `<name>-gvproxy.sock`)?
fn names_machine(argv: &[String], name: &str) -> bool {
    let file = format!("/{name}-");
    let efi = format!("efi-bl-{name}");
    argv.iter()
        .skip(1)
        .any(|a| a.contains(&file) || a.contains(&efi))
}

/// The processes Podman runs beside machine `name`'s VM: vfkit or krunkit,
/// and gvproxy.
fn podman_helpers(name: &str) -> Vec<i32> {
    procs::all_pids()
        .into_iter()
        .filter(|&pid| {
            procs::exe_of(pid)
                .and_then(|e| e.file_name().map(|b| b.to_string_lossy().into_owned()))
                .is_some_and(|b| matches!(b.as_str(), "vfkit" | "krunkit" | "gvproxy"))
                && procs::argv(pid).is_some_and(|a| names_machine(&a, name))
        })
        .collect()
}

/// OrbStack's CLI: `orbctl`, or its short name.
fn orb() -> Result<String, String> {
    tool("orbctl").or_else(|_| tool("orb"))
}

/// Do `verb` to `vm` through its manager. Blocks until the manager returns
/// (a start is left running on its own). An error says why, for the CLI.
pub fn act(vm: &Vm, verb: Verb) -> Result<(), String> {
    let n = vm.name.as_str();
    match vm.kind {
        Kind::Colima => {
            let colima = tool("colima")?;
            match verb {
                Verb::Stop => run(&colima, &["stop", "-p", n], &[], STOP_LIMIT),
                Verb::Kill => run(&colima, &["stop", "--force", "-p", n], &[], STOP_LIMIT),
                Verb::Restart => detach(&[], &[&colima, "restart", "-p", n]),
                Verb::Start => detach(&[], &[&colima, "start", "-p", n]),
            }
        }
        Kind::Lima => {
            let limactl = tool("limactl")?;
            let env = vm.env.clone();
            match verb {
                Verb::Stop => run(&limactl, &["stop", n], &env, STOP_LIMIT),
                Verb::Kill => run(&limactl, &["stop", "--force", n], &env, STOP_LIMIT),
                Verb::Restart => {
                    run(&limactl, &["stop", n], &env, STOP_LIMIT)?;
                    detach(&env, &[&limactl, "start", "--tty=false", n])
                }
                Verb::Start => detach(&env, &[&limactl, "start", "--tty=false", n]),
            }
        }
        Kind::Docker => {
            // `docker desktop` (4.37 and later), else the app itself.
            let cli = tool("docker").ok();
            let desktop = |verb: &str, limit: Duration| {
                cli.as_deref()
                    .is_some_and(|d| run(d, &["desktop", verb], &[], limit).is_ok())
            };
            match verb {
                Verb::Stop => {
                    if desktop("stop", STOP_LIMIT) || apps::quit(DOCKER_APP) {
                        Ok(())
                    } else {
                        Err("Docker Desktop did not stop".into())
                    }
                }
                Verb::Kill => {
                    procs::terminate(vm.pid, KILL_GRACE);
                    kill_app(DOCKER_APP);
                    Ok(())
                }
                Verb::Restart => {
                    if desktop("restart", STOP_LIMIT) {
                        return Ok(());
                    }
                    apps::quit(DOCKER_APP);
                    apps::launch(DOCKER_APP);
                    Ok(())
                }
                Verb::Start => {
                    if let Some(d) = &cli {
                        if detach(&[], &[d, "desktop", "start"]).is_ok() {
                            return Ok(());
                        }
                    }
                    apps::launch(DOCKER_APP);
                    Ok(())
                }
            }
        }
        Kind::OrbStack => match verb {
            Verb::Stop => match orb() {
                Ok(o) => run(&o, &["stop"], &[], STOP_LIMIT),
                Err(_) if apps::quit(ORBSTACK_APP) => Ok(()),
                Err(e) => Err(e),
            },
            Verb::Kill => {
                procs::terminate(vm.pid, KILL_GRACE);
                // So the app knows it is stopped.
                if let Ok(o) = orb() {
                    let _ = run(&o, &["stop"], &[], Duration::from_secs(20));
                }
                Ok(())
            }
            Verb::Restart => {
                let o = orb()?;
                run(&o, &["stop"], &[], STOP_LIMIT)?;
                detach(&[], &[&o, "start"])
            }
            Verb::Start => match orb() {
                Ok(o) => detach(&[], &[&o, "start"]),
                Err(_) => {
                    apps::launch(ORBSTACK_APP);
                    Ok(())
                }
            },
        },
        Kind::Podman => {
            let podman = tool("podman")?;
            let env = &vm.env;
            match verb {
                Verb::Stop => run(&podman, &["machine", "stop", n], env, STOP_LIMIT),
                Verb::Kill => {
                    procs::terminate(vm.pid, KILL_GRACE);
                    // Its launcher and network proxy outlive a killed VM.
                    for pid in podman_helpers(n) {
                        procs::terminate(pid, KILL_GRACE);
                    }
                    // Its state back to stopped; the VM is gone already.
                    let _ = run(
                        &podman,
                        &["machine", "stop", n],
                        env,
                        Duration::from_secs(30),
                    );
                    Ok(())
                }
                Verb::Restart => {
                    run(&podman, &["machine", "stop", n], env, STOP_LIMIT)?;
                    detach(env, &[&podman, "machine", "start", n])
                }
                Verb::Start => detach(env, &[&podman, "machine", "start", n]),
            }
        }
        _ => Err(format!(
            "MinBar does not drive {}: use its app",
            vm.kind.label()
        )),
    }
}

/// `s` as one shell word.
fn sh_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:/@".contains(&b))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// The command line that opens a shell in the VM, for a terminal to run.
pub fn shell_command(vm: &Vm) -> Option<String> {
    let n = sh_quote(&vm.name);
    // The manager's environment first: `LIMA_HOME=… limactl shell …`.
    let env: String = vm
        .env
        .iter()
        .map(|(k, v)| format!("{k}={} ", sh_quote(v)))
        .collect();
    Some(match vm.kind {
        Kind::Colima => format!("colima ssh -p {n}"),
        Kind::Lima => format!("{env}limactl shell {n}"),
        // The Docker VM's own namespaces, from a throwaway privileged container.
        Kind::Docker => {
            // Docker Desktop's context: another engine (Colima's) may be the
            // current one.
            "docker --context desktop-linux run -it --rm --privileged --pid=host alpine nsenter -t 1 -m -u -n -i sh".into()
        }
        Kind::OrbStack => "orb".into(),
        Kind::Podman => format!("{env}podman machine ssh {n}"),
        _ => return None,
    })
}

/// Bring up the app that shows `vm`; false when it has none.
pub fn show(vm: &Vm) -> bool {
    vm.kind.bundle_id().is_some_and(apps::show)
}

/// `19 d`, `5 h`, `12 min`, `now`.
pub fn human_uptime(secs: u64) -> String {
    match secs {
        s if s >= 2 * 86_400 => format!("{} d", s / 86_400),
        s if s >= 3600 => format!("{} h", s / 3600),
        s if s >= 60 => format!("{} min", s / 60),
        _ => "now".into(),
    }
}

/// `1.2 GB`, `640 MB`.
pub fn human_bytes(b: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let b = b as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else {
        format!("{:.0} MB", b / MB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VZ: &str = "/System/Library/Frameworks/Virtualization.framework/Versions/A/XPCServices/com.apple.Virtualization.VirtualMachine.xpc/Contents/MacOS/com.apple.Virtualization.VirtualMachine";

    fn homes() -> Homes {
        Homes {
            home: PathBuf::from("/home/me"),
            lima: PathBuf::from("/home/me/.lima"),
        }
    }

    fn vz(files: &[&str]) -> Option<Found> {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        classify(Path::new(VZ), &[VZ.to_string()], &files, &homes())
    }

    fn found(kind: Kind, name: &str) -> Option<Found> {
        Some((kind, name.to_string(), Vec::new()))
    }

    /// A Podman machine, with the provider its CLI needs.
    fn podman(name: &str, provider: &str) -> Option<Found> {
        Some((Kind::Podman, name.to_string(), podman_env(provider)))
    }

    #[test]
    fn colima_by_its_disks() {
        // What lsof shows a Colima VM's XPC service holding (fds 3 to 7).
        let f = [
            "/home/me/.colima/_lima/colima/vz-efi",
            "/home/me/.colima/_lima/colima/serialv.log",
            "/home/me/.colima/_lima/colima/disk",
            "/home/me/.colima/_lima/_disks/colima/datadisk",
        ];
        assert_eq!(vz(&f), found(Kind::Colima, "default"));
        assert_eq!(
            vz(&["/home/me/.colima/_lima/_disks/colima-k8s/datadisk"]),
            found(Kind::Colima, "k8s")
        );
        assert_eq!(
            vz(&["/home/me/.config/colima/_lima/colima-work/disk"]),
            found(Kind::Colima, "work")
        );
    }

    #[test]
    fn lima_and_rancher() {
        assert_eq!(
            vz(&["/home/me/.lima/default/diffdisk"]),
            found(Kind::Lima, "default")
        );
        assert_eq!(
            vz(&[
                "/home/me/.lima/_disks/data/datadisk",
                "/home/me/.lima/dev/disk"
            ]),
            found(Kind::Lima, "data")
        );
        // Another LIMA_HOME is kept, for limactl.
        let h = Homes {
            lima: PathBuf::from("/Volumes/x/lima"),
            ..homes()
        };
        let files = [PathBuf::from("/Volumes/x/lima/vm1/diffdisk")];
        assert_eq!(
            classify(Path::new(VZ), &[], &files, &h),
            Some((
                Kind::Lima,
                "vm1".into(),
                vec![("LIMA_HOME".into(), "/Volumes/x/lima".into())]
            ))
        );
        assert_eq!(
            vz(&["/home/me/Library/Application Support/rancher-desktop/lima/0/diffdisk"]),
            found(Kind::Rancher, "")
        );
    }

    #[test]
    fn docker_orbstack_podman() {
        assert_eq!(
            vz(&["/home/me/Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw"]),
            found(Kind::Docker, "")
        );
        let krun = Path::new("/Applications/Docker.app/Contents/MacOS/com.docker.krun");
        assert_eq!(classify(krun, &[], &[], &homes()), found(Kind::Docker, ""));
        // Docker VMM under whatever name, by the disk it holds; the backend,
        // with only logs and settings open, is not a VM.
        let raw = PathBuf::from(
            "/home/me/Library/Containers/com.docker.docker/Data/vms/0/data/Docker.raw",
        );
        let log = PathBuf::from(
            "/home/me/Library/Containers/com.docker.docker/Data/log/host/com.docker.backend.log",
        );
        let vmm = Path::new("/Applications/Docker.app/Contents/MacOS/com.docker.vmm");
        let backend = Path::new("/Applications/Docker.app/Contents/MacOS/com.docker.backend");
        assert!(candidate(vmm) && candidate(backend));
        assert_eq!(
            classify(vmm, &[], &[log.clone(), raw.clone()], &homes()),
            found(Kind::Docker, "")
        );
        assert_eq!(
            classify(backend, &[], std::slice::from_ref(&log), &homes()),
            None
        );
        // OrbStack's own VMM: its helper, while it holds data.img.raw.
        let helper = Path::new("/Applications/OrbStack.app/Contents/Frameworks/OrbStack Helper.app/Contents/MacOS/OrbStack Helper");
        let img = PathBuf::from(
            "/home/me/Library/Group Containers/HUAQ24HBR6.dev.orbstack/data/data.img.raw",
        );
        let vmgr_log = PathBuf::from("/home/me/.orbstack/log/vmgr.log");
        assert_eq!(
            classify(helper, &[], &[vmgr_log.clone(), img], &homes()),
            found(Kind::OrbStack, "")
        );
        assert_eq!(classify(helper, &[], &[vmgr_log], &homes()), None);
        assert_eq!(
            vz(&["/home/me/.orbstack/data/data.img"]),
            found(Kind::OrbStack, "")
        );
        assert_eq!(
            vz(&["/home/me/Library/Group Containers/HUAQ24HBR6.dev.orbstack/data/data.img.raw"]),
            found(Kind::OrbStack, "")
        );
        let disk = "/home/me/.local/share/containers/podman/machine/applehv/podman-machine-default-arm64.raw";
        assert_eq!(vz(&[disk]), podman("podman-machine-default", "applehv"));
        // libkrun: krunkit, the disk in its arguments.
        let krunkit = Path::new("/opt/homebrew/bin/krunkit");
        let argv = vec![
            "krunkit".to_string(),
            "--device".into(),
            format!(
                "virtio-blk,path={}",
                disk.replace("applehv", "libkrun").replace("default", "dev")
            ),
        ];
        assert_eq!(
            classify(krunkit, &argv, &[], &homes()),
            podman("podman-machine-dev", "libkrun")
        );
    }

    #[test]
    fn the_rest() {
        assert_eq!(
            vz(&["/home/me/Library/Containers/com.utmapp.UTM/Data/Documents/Ubuntu 24.utm/Data/disk.img"]),
            found(Kind::Utm, "Ubuntu 24")
        );
        assert_eq!(
            vz(&["/home/me/.tart/vms/sequoia-base/disk.img"]),
            found(Kind::Tart, "sequoia-base")
        );
        // Nothing known: called after its disk.
        assert_eq!(
            vz(&["/home/me/vms/arch/nvram.bin", "/home/me/vms/arch/disk.img"]),
            found(Kind::Other, "arch")
        );
        assert_eq!(vz(&["/home/me/vms/win11.raw"]), found(Kind::Other, "win11"));
        let qemu = Path::new("/Applications/UTM.app/Contents/XPCServices/QEMUHelper.xpc/Contents/MacOS/QEMULauncher.app/Contents/MacOS/QEMULauncher");
        let files = [PathBuf::from(
            "/home/me/Library/Containers/com.utmapp.UTM/Data/Documents/Debian.utm/Data/x.qcow2",
        )];
        assert_eq!(
            classify(qemu, &[], &files, &homes()),
            found(Kind::Utm, "Debian")
        );
        let prl = Path::new("/Applications/Parallels Desktop.app/Contents/MacOS/prl_vm_app");
        let argv = vec![
            "prl_vm_app".to_string(),
            "--openvm".into(),
            "/home/me/Parallels/Windows 11.pvm".into(),
        ];
        assert_eq!(
            classify(prl, &argv, &[], &homes()),
            found(Kind::Parallels, "Windows 11")
        );
        let vmx = Path::new("/Applications/VMware Fusion.app/Contents/Library/vmware-vmx");
        let argv = vec![
            "vmware-vmx".to_string(),
            "-s".into(),
            "/home/me/Virtual Machines.localized/Fedora.vmwarevm/Fedora.vmx".into(),
        ];
        assert_eq!(
            classify(vmx, &argv, &[], &homes()),
            found(Kind::Vmware, "Fedora")
        );
        let vbox = Path::new("/Applications/VirtualBox.app/Contents/Resources/VirtualBoxVM.app/Contents/MacOS/VBoxHeadless");
        let argv = vec![
            "VBoxHeadless".to_string(),
            "--comment".into(),
            "My VM".into(),
            "--startvm".into(),
            "1234".into(),
        ];
        assert_eq!(
            classify(vbox, &argv, &[], &homes()),
            found(Kind::VirtualBox, "My VM")
        );
        let q = Path::new("/opt/homebrew/bin/qemu-system-aarch64");
        let argv = vec![
            "qemu-system-aarch64".to_string(),
            "-name".into(),
            "router,debug-threads=on".into(),
        ];
        assert_eq!(
            classify(q, &argv, &[], &homes()),
            found(Kind::Qemu, "router")
        );
        let argv = vec![
            "qemu-system-aarch64".to_string(),
            "-drive".into(),
            "file=/home/me/.lima/qemu1/diffdisk,if=virtio".into(),
        ];
        assert_eq!(
            classify(q, &argv, &[], &homes()),
            found(Kind::Lima, "qemu1")
        );
    }

    #[test]
    fn not_vms() {
        for exe in [
            "/opt/homebrew/bin/limactl",
            "/opt/homebrew/bin/vfkit",
            "/usr/bin/ssh",
        ] {
            assert!(!candidate(Path::new(exe)), "{exe}");
            assert_eq!(classify(Path::new(exe), &[], &[], &homes()), None, "{exe}");
        }
        // Colima's other Lima directories are not instances.
        assert_eq!(
            from_path(
                Path::new("/home/me/.colima/_lima/_networks/user-v2/x.pid"),
                &homes()
            ),
            None
        );
        assert_eq!(
            from_path(Path::new("/home/me/.colima/_lima/_config/user"), &homes()),
            None
        );
    }

    #[test]
    fn names_ids_and_times() {
        let mut vm = Vm::stopped(Kind::Colima, "default");
        assert_eq!(vm.id(), "colima:default");
        assert_eq!(vm.label(), "Colima default");
        assert!(!vm.running() && !vm.stale(10_000_000, 12));
        vm.pid = 42;
        vm.started = 1_000_000;
        assert_eq!(vm.uptime(1_000_000 + 19 * 86_400), 19 * 86_400);
        assert!(vm.stale(1_000_000 + 13 * 3600, 12));
        assert!(!vm.stale(1_000_000 + 11 * 3600, 12));
        assert!(!vm.stale(1_000_000 + 99 * 3600, 0));
        assert_eq!(Vm::stopped(Kind::Docker, "").id(), "docker");
        assert_eq!(Vm::stopped(Kind::Docker, "").label(), "Docker Desktop");
        assert_eq!(Vm::stopped(Kind::Utm, "Ubuntu").label(), "UTM · Ubuntu");
        assert_eq!(
            Vm::stopped(Kind::Podman, "podman-machine-default").label(),
            "Podman"
        );
        assert_eq!(human_uptime(19 * 86_400 + 5), "19 d");
        assert_eq!(human_uptime(86_400 + 3600), "25 h");
        assert_eq!(human_uptime(12 * 60), "12 min");
        assert_eq!(human_uptime(5), "now");
        assert_eq!(human_bytes(1288490188), "1.2 GB");
        assert_eq!(human_bytes(640 * 1024 * 1024), "640 MB");
    }

    #[test]
    fn shells_and_actions() {
        let mut vm = Vm::stopped(Kind::Colima, "default");
        assert_eq!(shell_command(&vm).as_deref(), Some("colima ssh -p default"));
        vm.name = "it's mine".into();
        assert_eq!(
            shell_command(&vm).as_deref(),
            Some("colima ssh -p 'it'\\''s mine'")
        );
        let mut pod = Vm::stopped(Kind::Podman, "minbar-krun");
        pod.env = podman_env("libkrun");
        assert_eq!(
            shell_command(&pod).as_deref(),
            Some("CONTAINERS_MACHINE_PROVIDER=libkrun podman machine ssh minbar-krun")
        );
        let mut lima = Vm::stopped(Kind::Lima, "dev");
        lima.env = vec![("LIMA_HOME".into(), "/Volumes/x/lima".into())];
        assert_eq!(
            shell_command(&lima).as_deref(),
            Some("LIMA_HOME=/Volumes/x/lima limactl shell dev")
        );
        assert_eq!(shell_command(&Vm::stopped(Kind::Utm, "x")), None);
        assert!(act(&Vm::stopped(Kind::Utm, "x"), Verb::Stop).is_err());
        assert!(Kind::Colima.managed() && !Kind::Utm.managed());
    }

    #[test]
    fn podman_machines_from_their_configs() {
        let home = std::env::temp_dir().join(format!("mb-vms-podman-{}", std::process::id()));
        let five = home.join(".local/share/containers/podman/machine/applehv");
        let four = home.join(".config/containers/podman/machine/qemu");
        std::fs::create_dir_all(&five).unwrap();
        std::fs::create_dir_all(&four).unwrap();
        for f in ["dev.json", "dev-arm64.raw", "dev.ign", "dev.lock"] {
            std::fs::write(five.join(f), "").unwrap();
        }
        std::fs::create_dir_all(five.join("cache")).unwrap();
        std::fs::write(four.join("old.json"), "").unwrap();
        std::fs::write(
            home.join(".local/share/containers/podman/machine/port-alloc.dat"),
            "",
        )
        .unwrap();
        assert_eq!(
            podman_machines(&home),
            [
                ("dev".to_string(), "applehv".to_string()),
                ("old".to_string(), "qemu".to_string())
            ]
        );
        let _ = std::fs::remove_dir_all(&home);
        assert!(podman_machines(&home).is_empty());
    }

    #[test]
    fn podman_helpers_by_their_arguments() {
        let argv = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        // gvproxy and vfkit as Podman 5.8 starts them (ps).
        let gv = argv("gvproxy -mtu 1500 -listen-vfkit unixgram:///tmp/podman/dev-gvproxy.sock -forward-sock /tmp/podman/dev-api.sock");
        let vf = argv("vfkit --cpus 1 --bootloader efi,variable-store=/home/me/.local/share/containers/podman/machine/applehv/efi-bl-dev,create");
        assert!(names_machine(&gv, "dev") && names_machine(&vf, "dev"));
        assert!(!names_machine(&gv, "de") && !names_machine(&vf, "other"));
    }

    #[test]
    fn podman_machine_names() {
        assert_eq!(
            machine_name("podman-machine-default-arm64.raw"),
            "podman-machine-default"
        );
        assert_eq!(machine_name("dev-amd64.qcow2.zst"), "dev");
        assert_eq!(machine_name("plain.json"), "plain");
        assert_eq!(machine_name("efi-bl-minbar-test"), "minbar-test");
        // What a Podman 5.8 applehv VM's XPC service holds, in order (lsof).
        let dir = "/home/me/.local/share/containers/podman/machine/applehv";
        assert_eq!(
            vz(&[
                &format!("{dir}/efi-bl-minbar-test"),
                "/private/tmp/podman/minbar-test.log",
                &format!("{dir}/minbar-test-arm64.raw"),
            ]),
            podman("minbar-test", "applehv")
        );
    }
}
