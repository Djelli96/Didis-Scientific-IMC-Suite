//! Register „Zeitbereich“: Kennwerte, Statistik der Auswahl, Verteilung,
//! Spitzensuche, gleitender Trend, Hüllkurve und Autokorrelation.

use eframe::egui;

use super::{int, log_err, num, opt_num, primary, run_button, run_tip, section};
use crate::analysis::{statistics, timedomain};
use crate::dsp::peaks::PeakOptions;
use crate::gui::app::App;

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal_wrapped(|ui| {
        section(ui, "Überblick");
        if run_tip(
            ui,
            "Kennwerte",
            "Mittelwert, Effektivwert, Spitze, Crest-Faktor, Kurtosis, Schiefe … des Hauptkanals",
        ) && let Some(s) = primary(app)
        {
            app.analyze("Zeitbereich", move || Ok(vec![timedomain::time_domain(&s)]));
        }
        if run_button(ui, "Statistik der Auswahl") {
            match app.state.checked_signals() {
                Ok(v) => app.analyze("Statistik", move || Ok(vec![statistics::statistics_table(&v)])),
                Err(e) => log_err(app, e),
            }
        }
        if run_button(ui, "Hüllkurve")
            && let Some(s) = primary(app)
        {
            app.analyze("Hüllkurve", move || Ok(vec![timedomain::envelope(&s)]));
        }
        if run_button(ui, "Autokorrelation")
            && let Some(s) = primary(app)
        {
            app.analyze("Autokorrelation", move || Ok(vec![timedomain::autocorrelation(&s)]));
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Verteilung");
        int(ui, "Klassen", &mut app.state.p.hist_bins, 5..=500);
        if run_button(ui, "Histogramm") {
            let bins = app.state.p.hist_bins;
            if let Some(s) = primary(app) {
                app.analyze("Verteilung", move || Ok(vec![statistics::distribution(&s, bins)]));
            }
        }
        ui.separator();
        section(ui, "Trend");
        num(ui, "Fenster", &mut app.state.p.trend_window_s, 0.001..=1e6, 0.05, "s");
        if run_button(ui, "Gleitender Trend") {
            let w = app.state.p.trend_window_s;
            if let Some(s) = primary(app) {
                app.analyze("Trend", move || Ok(vec![timedomain::trend(&s, w)]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Spitzen");
        opt_num(ui, "Mindesthöhe", &mut app.state.p.peak_height, 0.0);
        num(ui, "Mindestabstand", &mut app.state.p.peak_distance_s, 0.0..=1e6, 0.001, "s");
        opt_num(ui, "Mindestprominenz", &mut app.state.p.peak_prominence, 0.0);
        if run_button(ui, "Spitzen suchen") {
            let (h, d, pr) = (app.state.p.peak_height, app.state.p.peak_distance_s, app.state.p.peak_prominence);
            if let Some(s) = primary(app) {
                let distance = (d > 0.0).then(|| ((d * s.fs).round() as usize).max(1));
                let opt = PeakOptions {
                    height: h,
                    distance,
                    prominence: pr,
                };
                app.analyze("Spitzensuche", move || Ok(vec![timedomain::peak_analysis(&s, &opt)]));
            }
        }
    });
}
