//! macOS events into bar events: front app, spaces, displays, sleep and
//! wake, volume, Wi-Fi, power source (mb_sys::watch, SketchyBar's sources).

use mb_sys::watch::{self, SysEvent};

use crate::app::{on_main, with_app, App};
use crate::model::Model;

pub fn start() {
    watch::start(|ev| {
        if with_app(|app| app.system(ev.clone())).is_none() {
            on_main(move |app| app.system(ev));
        }
    });
}

fn trigger(m: &mut Model, ev: &SysEvent) {
    let info = |s: String| Some(vec![("INFO".to_string(), s)]);
    match ev {
        SysEvent::FrontAppSwitched { name } => m.trigger("front_app_switched", info(name.clone())),
        SysEvent::SpaceChanged => {
            let s = m
                .displays
                .iter()
                .map(|d| format!("\t\"display-{}\": {}", d.adid, d.adid))
                .collect::<Vec<_>>()
                .join(",\n");
            m.trigger("space_change", info(format!("{{\n{s}\n}}")));
        }
        SysEvent::DisplayChanged => {
            let a = m.active_adid.to_string();
            m.trigger("display_change", info(a));
        }
        SysEvent::SystemWoke => m.trigger("system_woke", None),
        SysEvent::SystemWillSleep => m.trigger("system_will_sleep", None),
        SysEvent::VolumeChanged { percent } => {
            m.trigger("volume_change", info(percent.to_string()))
        }
        SysEvent::WifiChanged { ssid } => m.trigger("wifi_change", info(ssid.clone())),
        SysEvent::PowerSourceChanged { source } => {
            m.trigger("power_source_change", info(source.clone()))
        }
    }
}

impl App {
    pub fn system(&mut self, ev: SysEvent) {
        match ev {
            SysEvent::DisplayChanged | SysEvent::SystemWoke => self.displays_changed(),
            SysEvent::SpaceChanged => {
                self.model.active_adid = self.ui_active_adid();
                // A fullscreen space hides the bar there (show_in_fullscreen aside).
                let all = self.model.bar.show_in_fullscreen;
                for d in &mut self.model.displays {
                    let shown = all || !crate::sky::fullscreen_space(d.did);
                    if shown != d.shown {
                        d.shown = shown;
                        self.model.bar_dirty = true;
                        self.model.needs_refresh = true;
                    }
                }
            }
            _ => {}
        }
        trigger(&mut self.model, &ev);
        self.after();
    }
}

/// A forced event (`--trigger volume_change`, `--update`): the current value.
pub fn forced(m: &mut Model, name: &str) {
    let snap = watch::snapshot();
    if name == "--update" {
        trigger(m, &SysEvent::SpaceChanged);
        for ev in &snap {
            trigger(m, ev);
        }
        return;
    }
    match name {
        "space_change" => trigger(m, &SysEvent::SpaceChanged),
        "display_change" => trigger(m, &SysEvent::DisplayChanged),
        _ => {
            for ev in snap.iter().filter(|e| e.name() == name) {
                trigger(m, ev);
            }
        }
    }
}
