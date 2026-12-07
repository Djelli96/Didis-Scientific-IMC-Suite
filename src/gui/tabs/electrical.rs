//! Register „Strom & Spannung“: Effektivwerte und Oberschwingungen, Leistung aus
//! Spannung (Hauptkanal) und Strom (Zweitkanal), Welligkeit und Einschaltstrom.

use eframe::egui;

use super::{aligned_pair, channel_hint, int, primary, run_tip, secondary, section};
use crate::analysis::electrical;
use crate::analysis::quantity::{self, Quantity};
use crate::gui::app::App;
use crate::gui::state::LogLevel;

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    channel_hint(ui, app, &[Quantity::Voltage, Quantity::Current, Quantity::Power], "elektrische Analysen");
    ui.horizontal_wrapped(|ui| {
        section(ui, "Wechselgrößen");
        int(ui, "bis Harmonische", &mut app.state.p.max_harmonic, 2..=100);
        if run_tip(ui, "Effektivwert & Oberschwingungen", "Echt-Effektivwert, Gleichanteil, Formfaktor, Netzfrequenz, Harmonische, THD.\nAuswertung über ganze Perioden (rechteckiges Fenster, angelehnt an IEC 61000-4-7).") {
            let n = app.state.p.max_harmonic;
            if let Some(s) = primary(app) {
                app.analyze("Oberschwingungen", move || Ok(vec![electrical::ac_analysis(&s, n)?]));
            }
        }
        if run_tip(ui, "… für Haupt- und Zweitkanal", "Dieselbe Auswertung für Spannung und Strom nebeneinander") {
            let n = app.state.p.max_harmonic;
            if let (Some(a), Some(b)) = (primary(app), secondary(app)) {
                app.analyze("Oberschwingungen", move || Ok(vec![electrical::ac_analysis(&a, n)?, electrical::ac_analysis(&b, n)?]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Leistung");
        let names = app.state.channel_names();
        let u = names.get(app.state.primary).cloned().unwrap_or_default();
        let i = names.get(app.state.secondary).cloned().unwrap_or_default();
        ui.label(format!("U = {u}  ·  I = {i}"));
        if run_tip(ui, "Leistung berechnen", "Wirk-, Schein-, Grundschwingungsblind- und Verzerrungsleistung, Leistungsfaktor λ und cos φ₁.\nHauptkanal = Spannung, Zweitkanal = Strom (links wählen). mV/kV bzw. mA/kA werden umgerechnet.") {
            power_action(app);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Gleichgrößen & Ereignisse");
        if run_tip(
            ui,
            "Welligkeit (Ripple)",
            "Gleichanteil, Restwelligkeit Spitze-Spitze und Effektivwert, Welligkeitsfaktor",
        ) && let Some(s) = primary(app)
        {
            app.analyze("Welligkeit", move || Ok(vec![electrical::ripple(&s)]));
        }
        if run_tip(
            ui,
            "Einschaltstrom",
            "Spitzenwert beim Einschalten, Verhältnis zum stationären Wert und Abklingzeit",
        ) && let Some(s) = primary(app)
        {
            app.analyze("Einschaltstrom", move || Ok(vec![electrical::inrush(&s, None)?]));
        }
    });
}

fn power_action(app: &mut App) {
    let Some((u, i)) = aligned_pair(app) else { return };
    let (qu, qi) = (quantity::quantity(&u.unit), quantity::quantity(&i.unit));
    if qu == Quantity::Current && qi == Quantity::Voltage {
        app.state.log(
            LogLevel::Warn,
            "Hauptkanal ist ein Strom, Zweitkanal eine Spannung – Kanäle werden für die Leistung getauscht.",
        );
        app.analyze("Leistung", move || Ok(vec![electrical::power_analysis(&i, &u)?]));
        return;
    }
    if qu != Quantity::Voltage || qi != Quantity::Current {
        app.state.log(
            LogLevel::Warn,
            format!(
                "Erwartet: Hauptkanal Spannung, Zweitkanal Strom – gefunden „{}“ [{}] und „{}“ [{}]. Ergebnis bitte prüfen.",
                u.name, u.unit, i.name, i.unit
            ),
        );
    }
    app.analyze("Leistung", move || Ok(vec![electrical::power_analysis(&u, &i)?]));
}
