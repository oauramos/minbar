//! plugins/mic_cam.sh: the microphone / camera indicator, drawn only while
//! something records. macOS's own privacy dots shrink to a few pixels in the
//! screen corner once the native menu bar is hidden.
//!
//! The daemon watches CoreAudio and CoreMediaIO itself (the shell needed the
//! `mic-cam --watch` launchd agent to trigger mic_cam_change); the event is
//! still honoured. A click lists the apps recording sound.

use mb_conf::theme::FG;
use mb_native::miccam::State;
use sbar::{Batch, Event};

use crate::daemon::{Daemon, Msg};
use crate::popup::RowAction;

const GLYPH_MIC: &str = "󰍬";
const GLYPH_CAM: &str = "󰕧";

impl Daemon {
    /// Follow the devices; every change is drawn on the loop.
    pub(crate) fn watch_mic_cam(&self) {
        let tx = self.sender();
        let _ = mb_native::miccam::watch(move |s: &State| {
            let s = s.clone();
            let _ = tx.send(Msg::Call(Box::new(move |d: &mut Daemon| d.draw_mic_cam(s))));
        });
    }

    pub(crate) fn on_mic_cam(&mut self, name: &str, ev: &Event) {
        if ev.sender() == "mouse.clicked" {
            if self.popup_is_open("mic_cam.1") {
                self.popup_close("mic_cam");
            } else {
                self.popup_start("mic_cam", name);
                self.set("mic_cam.1", ["popup.drawing=on"]);
            }
            return;
        }
        if name != "mic_cam.1" {
            return;
        }
        self.spawn(mb_native::miccam::state, |d, s| d.draw_mic_cam(s));
    }

    fn draw_mic_cam(&mut self, s: State) {
        let mut b = Batch::new();
        if !s.mic && !s.cam {
            self.popup_forget("mic_cam");
            b.set("mic_cam.1", ["popup.drawing=off"])
                .set("/mic_cam.*/", ["drawing=off"]);
            self.send(&b);
            self.miccam = Some(s);
            return;
        }
        let first = if s.mic { GLYPH_MIC } else { GLYPH_CAM };
        let second = if s.mic && s.cam { "on" } else { "off" };
        b.remove("/mic_cam\\.row\\..*/");
        self.forget_rows("mic_cam.row.");
        let row = |glyph: &str, label: &str, helper: &str, theme: &mb_conf::Theme| {
            vec![
                format!("mach_helper={helper}"),
                format!("icon.font={}", theme.font_icon),
                format!("label.font={}", theme.font_text),
                format!("label.color={FG}"),
                "icon.padding_left=10".into(),
                "icon.padding_right=6".into(),
                "label.padding_left=0".into(),
                "label.padding_right=12".into(),
                format!("icon={glyph}"),
                format!("icon.color={FG}"),
                format!("label={label}"),
            ]
        };
        let mut n = 0;
        let mut lines: Vec<(&str, String)> = s
            .apps
            .iter()
            .filter(|a| !a.is_empty())
            .map(|a| (GLYPH_MIC, a.clone()))
            .collect();
        if s.cam {
            lines.push((GLYPH_CAM, "Camera in use".into()));
        }
        for (glyph, label) in lines {
            n += 1;
            let name = format!("mic_cam.row.{n}");
            b.add_item(&name, "popup.mic_cam.1")
                .set(&name, row(glyph, &label, &self.helper, &self.theme))
                .subscribe(&name, ["mouse.entered", "mouse.exited"]);
            self.rows.insert(name, RowAction::Inert);
        }
        b.set("/mic_cam.*/", ["drawing=on"])
            .set(
                "mic_cam.1",
                [format!("icon={first}"), format!("icon.color={FG}")],
            )
            .set("mic_cam.2", [format!("drawing={second}")]);
        self.send(&b);
        self.miccam = Some(s);
    }
}
