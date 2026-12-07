//! Register „Strom & Spannung“: Effektivwerte und Oberschwingungen, Leistung aus
//! Spannung (Hauptkanal) und Strom (Zweitkanal), Welligkeit und Einschaltstrom.

use eframe::egui;

use super::{aligned_pair, channel_hint, int, primary, run_tip, secondary, section};
use crate::analysis::electrical;
use crate::analysis::quantity::{self, Quantity};
use crate::gui::app::App;
use crate::gui::state::LogLevel;

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    channel_hint(
        ui,
        app,
        &[Quantity::Voltage, Quantity::Current, Quantity::Power],
        tr!("elektrische Analysen", "electrical analysis"),
    );
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Wechselgrößen", "AC measurements"));
        int(ui, tr!("bis Harmonische", "Maximum harmonic"), &mut app.state.p.max_harmonic, 2..=100);
        if run_tip(
            ui,
            tr!("Effektivwert & Oberschwingungen", "RMS and harmonics"),
            tr!(
                "Echt-Effektivwert, Gleichanteil, Formfaktor, Netzfrequenz, Harmonische, THD.\nAuswertung über ganze Perioden (rechteckiges Fenster, angelehnt an IEC 61000-4-7).",
                "True RMS, DC component, form factor, line frequency, harmonics and THD.\nAnalyzes complete periods using a rectangular window, based on IEC 61000-4-7.",
            ),
        ) {
            let n = app.state.p.max_harmonic;
            if let Some(s) = primary(app) {
                app.analyze(tr!("Oberschwingungen", "Harmonics"), move || Ok(vec![electrical::ac_analysis(&s, n)?]));
            }
        }
        if run_tip(
            ui,
            tr!("… für Haupt- und Zweitkanal", "… for primary and secondary"),
            tr!("Dieselbe Auswertung für Spannung und Strom nebeneinander", "Show the same analysis side by side for voltage and current"),
        ) {
            let n = app.state.p.max_harmonic;
            if let (Some(a), Some(b)) = (primary(app), secondary(app)) {
                app.analyze(tr!("Oberschwingungen", "Harmonics"), move || Ok(vec![electrical::ac_analysis(&a, n)?, electrical::ac_analysis(&b, n)?]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Leistung", "Power"));
        let names = app.state.channel_names();
        let u = names.get(app.state.primary).cloned().unwrap_or_default();
        let i = names.get(app.state.secondary).cloned().unwrap_or_default();
        ui.label(format!("U = {u}  ·  I = {i}"));
        if run_tip(
            ui,
            tr!("Leistung berechnen", "Calculate power"),
            tr!(
                "Wirk-, Schein-, Grundschwingungsblind- und Verzerrungsleistung, Leistungsfaktor λ und cos φ₁.\nHauptkanal = Spannung, Zweitkanal = Strom (links wählen). mV/kV bzw. mA/kA werden umgerechnet.",
                "Active, apparent, fundamental reactive and distortion power, power factor λ and cos φ₁.\nSelect voltage as the primary channel and current as the secondary channel on the left. mV/kV and mA/kA are converted automatically.",
            ),
        ) {
            power_action(app);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Gleichgrößen & Ereignisse", "DC measurements and events"));
        if run_tip(
            ui,
            tr!("Welligkeit (Ripple)", "Ripple"),
            tr!(
                "Gleichanteil, Restwelligkeit Spitze-Spitze und Effektivwert, Welligkeitsfaktor",
                "DC component, peak-to-peak and RMS ripple, and ripple factor"
            ),
        ) && let Some(s) = primary(app)
        {
            app.analyze(tr!("Welligkeit", "Ripple"), move || Ok(vec![electrical::ripple(&s)]));
        }
        if run_tip(
            ui,
            tr!("Einschaltstrom", "Inrush current"),
            tr!(
                "Spitzenwert beim Einschalten, Verhältnis zum stationären Wert und Abklingzeit",
                "Peak at startup, ratio to steady-state level, and settling time"
            ),
        ) && let Some(s) = primary(app)
        {
            app.analyze(tr!("Einschaltstrom", "Inrush current"), move || Ok(vec![electrical::inrush(&s, None)?]));
        }
    });
}

fn power_action(app: &mut App) {
    let Some((u, i)) = aligned_pair(app) else { return };
    let (qu, qi) = (quantity::quantity(&u.unit), quantity::quantity(&i.unit));
    if qu == Quantity::Current && qi == Quantity::Voltage {
        app.state.log(
            LogLevel::Warn,
            tr!(
                "Hauptkanal ist ein Strom, Zweitkanal eine Spannung – Kanäle werden für die Leistung getauscht.",
                "The primary channel is current and the secondary channel is voltage. They will be swapped for the power calculation."
            ),
        );
        app.analyze(tr!("Leistung", "Power"), move || Ok(vec![electrical::power_analysis(&i, &u)?]));
        return;
    }
    if qu != Quantity::Voltage || qi != Quantity::Current {
        app.state.log(
            LogLevel::Warn,
            tr_fmt!(
                "Erwartet: Hauptkanal Spannung, Zweitkanal Strom – gefunden „{}“ [{}] und „{}“ [{}]. Ergebnis bitte prüfen.",
                "Expected voltage as primary and current as secondary. Found “{}” [{}] and “{}” [{}]. Check the result.",
                u.name,
                u.unit,
                i.name,
                i.unit
            ),
        );
    }
    app.analyze(tr!("Leistung", "Power"), move || Ok(vec![electrical::power_analysis(&u, &i)?]));
}
