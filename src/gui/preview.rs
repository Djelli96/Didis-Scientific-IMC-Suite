use std::time::Duration;

use eframe::egui;
use egui_plot::{Line, Plot, Points};

use crate::studio_preview::{PreviewListener, StreamState};

pub(super) struct PreviewDialog {
    pub open: bool,
    port: u16,
    listener: Option<PreviewListener>,
    selected: Option<usize>,
    error: Option<String>,
}

impl Default for PreviewDialog {
    fn default() -> Self {
        Self {
            open: false,
            port: 47821,
            listener: None,
            selected: None,
            error: None,
        }
    }
}

impl PreviewDialog {
    pub fn show(&mut self, ctx: &egui::Context) {
        let mut open = self.open;
        if !open {
            return;
        }
        egui::Window::new(tr!("Messdatenvorschau · lokaler Stream", "Measurement preview · local stream"))
            .open(&mut open)
            .id(egui::Id::unique("local-measurement-stream"))
            .default_width(650.0)
            .show(ctx, |ui| self.contents(ui));
        self.open = open;
        if !open {
            self.listener = None;
        }
    }

    fn contents(&mut self, ui: &mut egui::Ui) {
        ui.weak(tr!(
            "Nur Vorschau über localhost. Keine Verbindung zu einem laufenden STUDIO und keine Gerätesteuerung.",
            "Localhost preview only. Does not connect to a running STUDIO or control a device."
        ));
        let preview = self.listener.as_ref().map(PreviewListener::snapshot);
        let active = preview
            .as_ref()
            .is_some_and(|p| matches!(p.state, StreamState::Waiting | StreamState::Connected | StreamState::Receiving));
        ui.horizontal(|ui| {
            ui.label("127.0.0.1:");
            ui.add_enabled(!active, egui::DragValue::new(&mut self.port).range(1..=65535));
            if ui
                .add_enabled(!active, egui::Button::new(tr!("Auf Sender warten", "Listen for sender")))
                .clicked()
            {
                match PreviewListener::bind(self.port) {
                    Ok(listener) => {
                        self.listener = Some(listener);
                        self.error = None;
                        self.selected = None;
                        ui.ctx().request_repaint();
                    }
                    Err(error) => self.error = Some(format!("{error:#}")),
                }
            }
            if active
                && ui.button(tr!("Vorschau beenden", "Stop preview")).clicked()
                && let Some(listener) = &self.listener
            {
                listener.stop();
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if active || (self.listener.is_some() && preview.is_none()) {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let Some(preview) = preview else { return };
        let status = match &preview.state {
            StreamState::Waiting => tr!("Warte auf lokalen Sender", "Waiting for a local sender"),
            StreamState::Connected => tr!("Sender verbunden · warte auf Session", "Sender connected · waiting for session"),
            StreamState::Receiving => tr!("Vorschaudaten werden empfangen", "Receiving preview samples"),
            StreamState::Finished => tr!("Vorschaustream abgeschlossen", "Preview stream finished"),
            StreamState::Disconnected => tr!("Verbindung ohne Abschluss beendet", "Connection ended without completion"),
            StreamState::Stopped => tr!("Vorschau beendet", "Preview stopped"),
            StreamState::Error(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return;
            }
        };
        let origin = match preview.mode.as_str() {
            "file" => tr!("Dateiwiedergabe", "File replay"),
            "simulation" => tr!("Simulation", "Simulation"),
            _ => tr!("Lokaler Sender", "Local sender"),
        };
        ui.label(format!("{status} · {origin}"));
        if !preview.source.is_empty() {
            ui.label(preview.source);
        }

        if let Some((&first, initial)) = preview.channels.first_key_value() {
            let mut selected = self.selected.filter(|key| preview.channels.contains_key(key)).unwrap_or(first);
            egui::ComboBox::from_id_salt("local-preview-channel")
                .selected_text(&preview.channels.get(&selected).unwrap_or(initial).name)
                .show_ui(ui, |ui| {
                    for (&id, channel) in &preview.channels {
                        ui.selectable_value(&mut selected, id, &channel.name);
                    }
                });
            self.selected = Some(selected);
            let channel = &preview.channels[&selected];
            ui.label(tr_fmt!(
                "{} Werte empfangen · {} fehlende Folgenummern · {} Punkte im Vorschaupuffer",
                "{} samples received · {} missing sample indices · {} points in preview buffer",
                channel.received,
                channel.missing,
                channel.points.len()
            ));
            let points: Vec<_> = channel.points.iter().copied().collect();
            Plot::new(("local-measurement-channel", selected))
                .height(275.0)
                .x_axis_label(&channel.x_unit)
                .y_axis_label(&channel.unit)
                .show(ui, |plot| {
                    let color = egui::Color32::from_rgb(28, 121, 171);
                    for part in points.split(|point| !point[1].is_finite()).filter(|part| !part.is_empty()) {
                        if part.len() == 1 {
                            plot.points(Points::new(&channel.name, part.to_vec()).color(color).radius(2.0));
                        } else {
                            plot.line(Line::new(&channel.name, part.to_vec()).color(color));
                        }
                    }
                });
        }

        if !preview.triggers.is_empty() {
            egui::CollapsingHeader::new(tr!("Empfangene Trigger", "Received triggers")).show(ui, |ui| {
                for (id, timestamp) in preview.triggers.iter().rev().take(12) {
                    let name = id
                        .and_then(|id| preview.channels.get(&id))
                        .map(|channel| channel.name.as_str())
                        .unwrap_or(tr!("Aufnahme", "Recording"));
                    ui.label(format!("{name}: {timestamp}"));
                }
            });
        }
    }
}
