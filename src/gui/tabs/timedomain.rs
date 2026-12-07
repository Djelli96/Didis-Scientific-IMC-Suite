//! Register „Zeitbereich“: Kennwerte, Statistik der Auswahl, Verteilung,
//! Spitzensuche, gleitender Trend, Hüllkurve und Autokorrelation.

use eframe::egui;

use super::{int, log_err, num, opt_num, primary, run_button, run_tip, section};
use crate::analysis::{statistics, timedomain};
use crate::dsp::peaks::PeakOptions;
use crate::gui::app::App;

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Überblick", "Overview"));
        if run_tip(
            ui,
            tr!("Kennwerte", "Signal metrics"),
            tr!(
                "Mittelwert, Effektivwert, Spitze, Crest-Faktor, Kurtosis, Schiefe … des Hauptkanals",
                "Mean, RMS, peak, crest factor, kurtosis, skewness and more for the primary channel"
            ),
        ) && let Some(s) = primary(app)
        {
            app.analyze(tr!("Zeitbereich", "Time domain"), move || Ok(vec![timedomain::time_domain(&s)]));
        }
        if run_button(ui, tr!("Statistik der Auswahl", "Statistics for selected channels")) {
            match app.state.checked_signals() {
                Ok(v) => app.analyze(tr!("Statistik", "Statistics"), move || Ok(vec![statistics::statistics_table(&v)])),
                Err(e) => log_err(app, e),
            }
        }
        if run_button(ui, tr!("Hüllkurve", "Envelope"))
            && let Some(s) = primary(app)
        {
            app.analyze(tr!("Hüllkurve", "Envelope"), move || Ok(vec![timedomain::envelope(&s)]));
        }
        if run_button(ui, tr!("Autokorrelation", "Autocorrelation"))
            && let Some(s) = primary(app)
        {
            app.analyze(tr!("Autokorrelation", "Autocorrelation"), move || Ok(vec![timedomain::autocorrelation(&s)]));
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Verteilung", "Distribution"));
        int(ui, tr!("Klassen", "Bins"), &mut app.state.p.hist_bins, 5..=500);
        if run_button(ui, tr!("Histogramm", "Histogram")) {
            let bins = app.state.p.hist_bins;
            if let Some(s) = primary(app) {
                app.analyze(tr!("Verteilung", "Distribution"), move || Ok(vec![statistics::distribution(&s, bins)]));
            }
        }
        ui.separator();
        section(ui, "Trend");
        num(ui, tr!("Fenster", "Window"), &mut app.state.p.trend_window_s, 0.001..=1e6, 0.05, "s");
        if run_button(ui, tr!("Gleitender Trend", "Moving trend")) {
            let w = app.state.p.trend_window_s;
            if let Some(s) = primary(app) {
                app.analyze("Trend", move || Ok(vec![timedomain::trend(&s, w)]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Spitzen", "Peaks"));
        opt_num(ui, tr!("Mindesthöhe", "Minimum height"), &mut app.state.p.peak_height, 0.0);
        num(
            ui,
            tr!("Mindestabstand", "Minimum spacing"),
            &mut app.state.p.peak_distance_s,
            0.0..=1e6,
            0.001,
            "s",
        );
        opt_num(ui, tr!("Mindestprominenz", "Minimum prominence"), &mut app.state.p.peak_prominence, 0.0);
        if run_button(ui, tr!("Spitzen suchen", "Find peaks")) {
            let (h, d, pr) = (app.state.p.peak_height, app.state.p.peak_distance_s, app.state.p.peak_prominence);
            if let Some(s) = primary(app) {
                let distance = (d > 0.0).then(|| ((d * s.fs).round() as usize).max(1));
                let opt = PeakOptions {
                    height: h,
                    distance,
                    prominence: pr,
                };
                app.analyze(tr!("Spitzensuche", "Peak detection"), move || Ok(vec![timedomain::peak_analysis(&s, &opt)]));
            }
        }
    });
}
