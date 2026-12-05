//! The status bar at the bottom: the last event with its time (failures in red), the recent ones in its tooltip, and
//! a link opening the log (debug builds).

use eframe::egui::{self, Align, Layout, RichText, Ui};

use super::GameFocusApp;
use crate::engine::event::{Event, EventKind, StartFailure};
use crate::i18n::{Text, fill};
use crate::system::shell;
use crate::ui::theme;

/// How many recent events the status bar's tooltip lists.
const SHOWN_IN_TOOLTIP: usize = 15;

impl GameFocusApp {
    /// The status bar: the last event on the left, the log link on the right (debug builds only).
    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        let palette: &theme::Palette = theme::palette(ui.ctx());
        let (muted, text, red): (egui::Color32, egui::Color32, egui::Color32) =
            (palette.muted, palette.text, palette.red);
        let log: Option<std::path::PathBuf> = self.log_path.clone().filter(|_| cfg!(debug_assertions));
        ui.horizontal(|ui: &mut Ui| {
            if let Some(log) = log {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    let link: egui::Response = ui
                        .link(RichText::new(self.text(Text::OpenLog)).color(muted))
                        .on_hover_text(fill(self.text(Text::OpenLogHint), &[&log.display().to_string()]));
                    if link.clicked() {
                        shell::open(&log);
                    }
                    self.last_event(ui, muted, text, red);
                });
            } else {
                self.last_event(ui, muted, text, red);
            }
        });
    }

    /// The last event, left-aligned in what is left of the bar; the recent ones in its tooltip.
    fn last_event(&self, ui: &mut Ui, muted: egui::Color32, text: egui::Color32, red: egui::Color32) {
        let Some(last) = self.events.last() else { return };
        ui.with_layout(Layout::left_to_right(Align::Center), |ui: &mut Ui| {
            ui.label(RichText::new(last.at.to_string()).font(theme::display(14.0)).color(muted));
            let color: egui::Color32 = if last.kind.is_failure() { red } else { text };
            let history: String = self
                .events
                .iter()
                .rev()
                .take(SHOWN_IN_TOOLTIP)
                .map(|event: &Event| format!("{}  {}", event.at, self.event_text(&event.kind)))
                .collect::<Vec<String>>()
                .join("\n");
            ui.add(egui::Label::new(RichText::new(self.event_text(&last.kind)).color(color)).truncate())
                .on_hover_text(history);
        });
    }

    /// What the event `kind` says, in the interface language.
    pub(super) fn event_text(&self, kind: &EventKind) -> String {
        match kind {
            EventKind::Started => self.text(Text::EventStarted).to_owned(),
            EventKind::GameRunning(game) => fill(self.text(Text::EventGameRunning), &[game]),
            EventKind::GameEnded(game) => fill(self.text(Text::EventGameEnded), &[game]),
            EventKind::Launched(game) => fill(self.text(Text::EventLaunched), &[game]),
            EventKind::AppsClosed { count, freed } => {
                fill(self.text(Text::EventAppsClosed), &[&count.to_string(), &self.size_text(*freed)])
            }
            EventKind::UpdatesPaused => self.text(Text::EventUpdatesPaused).to_owned(),
            EventKind::UpdatesResumed => self.text(Text::EventUpdatesResumed).to_owned(),
            EventKind::UpdatesLeftAlone => self.text(Text::EventUpdatesLeftAlone).to_owned(),
            EventKind::MemoryFreed(freed) => fill(self.text(Text::EventMemoryFreed), &[&self.size_text(*freed)]),
            EventKind::AppsStarted(count) => fill(self.text(Text::EventAppsStarted), &[&count.to_string()]),
            EventKind::NotClosed(apps) => fill(self.text(Text::EventNotClosed), &[&apps.join(", ")]),
            EventKind::NotStarted(app, StartFailure::Missing(path)) => {
                fill(self.text(Text::EventMissing), &[app, &path.display().to_string()])
            }
            EventKind::NotStarted(app, StartFailure::Refused(why)) => fill(self.text(Text::EventRefused), &[app, why]),
            EventKind::NotStarted(app, StartFailure::NoExePath) => fill(self.text(Text::EventNoExePath), &[app]),
            EventKind::NotStarted(app, StartFailure::NoDesktop) => fill(self.text(Text::EventNoDesktop), &[app]),
            EventKind::NotStarted(app, StartFailure::DesktopElevated) => {
                fill(self.text(Text::EventDesktopElevated), &[app])
            }
            EventKind::UpdateAvailable { version, .. } => fill(self.text(Text::UpdateAvailable), &[version]),
            EventKind::WatchingStopped => self.text(Text::EventWatchingStopped).to_owned(),
            EventKind::Problem(text, values) => {
                let values: Vec<&str> = values.iter().map(String::as_str).collect();
                fill(self.text(*text), &values)
            }
        }
    }
}
