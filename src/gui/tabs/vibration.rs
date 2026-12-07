//! Register „Schwingung“: Bewertung nach ISO 10816/20816, Integration a → v → s,
//! Diagnosekennwerte, Hüllkurvenanalyse mit Lagerfrequenzen, Ordnungsanalyse,
//! Ganzkörperschwingung nach ISO 2631-1 und Schock/Vibration nach DIN EN 60068.

use eframe::egui;

use super::{aligned_pair, channel_hint, combo, num, primary, run_tip, section};
use crate::analysis::quantity::Quantity;
use crate::analysis::vibration::{self, BearingGeometry, SpeedSource};
use crate::analysis::{norms, vibration::integration_analysis};
use crate::data::{Channel, XAxis};
use crate::gui::app::App;
use crate::gui::worker::Output;

const MOTION: [Quantity; 3] = [Quantity::Acceleration, Quantity::Velocity, Quantity::Displacement];

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    channel_hint(ui, app, &MOTION, "Schwingungsanalysen");
    ui.horizontal_wrapped(|ui| {
        section(ui, "ISO 10816 / 20816");
        combo(
            ui,
            "machine",
            "Maschinenklasse",
            &mut app.state.p.machine_class,
            &norms::MachineClass::ALL,
            norms::MachineClass::name,
        );
        num(ui, "ab", &mut app.state.p.f_low, 0.1..=1000.0, 0.5, "Hz");
        if run_tip(
            ui,
            "Zustand bewerten",
            "Effektivwert der Schwinggeschwindigkeit (10/2 Hz … 1 kHz) mit Zonen A–D.\nBeschleunigung (g, m/s²) wird automatisch integriert.",
        ) {
            let (c, f) = (app.state.p.machine_class, app.state.p.f_low);
            if let Some(s) = primary(app) {
                app.analyze("ISO 10816", move || Ok(vec![norms::iso_10816(&s, c, f)?]));
            }
        }
        if run_tip(ui, "Diagnose", "Kurtosis, Crest-Faktor, K(t)-Kennwert und die stärksten Spektrallinien")
            && let Some(s) = primary(app)
        {
            app.analyze("Schwingungsdiagnose", move || Ok(vec![vibration::diagnostics(&s)]));
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Integration");
        num(ui, "Band", &mut app.state.p.f_low, 0.1..=1000.0, 0.5, "");
        num(ui, "…", &mut app.state.p.f_high, 1.0..=1e6, 10.0, "Hz");
        if run_tip(
            ui,
            "a → v → s",
            "Beschleunigung, Geschwindigkeit und Weg im Band (Integration im Frequenzbereich, ohne Drift)",
        ) {
            let (f1, f2) = (app.state.p.f_low, app.state.p.f_high);
            if let Some(s) = primary(app) {
                app.analyze("Integration", move || Ok(vec![integration_analysis(&s, f1, f2)?]));
            }
        }
        if run_tip(ui, "v als Kanal", "Schwinggeschwindigkeit in mm/s als neuen Kanal anlegen") {
            velocity_channel(app);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Hüllkurve / Wälzlager");
        num(ui, "Band", &mut app.state.p.env_f1, 1.0..=1e6, 50.0, "");
        num(ui, "…", &mut app.state.p.env_f2, 1.0..=1e6, 50.0, "Hz");
        num(ui, "Wellendrehzahl", &mut app.state.p.shaft_rpm, 0.0..=1e6, 5.0, "1/min");
        ui.checkbox(&mut app.state.p.use_bearing, "Lagergeometrie");
        if app.state.p.use_bearing {
            let p = &mut app.state.p;
            num(ui, "Wälzkörper", &mut p.bearing_z, 3.0..=100.0, 1.0, "");
            num(ui, "Ø Wälzkörper", &mut p.bearing_d, 0.01..=1000.0, 0.01, "mm");
            num(ui, "Ø Teilkreis", &mut p.bearing_dp, 0.01..=5000.0, 0.01, "mm");
            num(ui, "Druckwinkel", &mut p.bearing_alpha, 0.0..=60.0, 0.5, "°");
        }
        if run_tip(
            ui,
            "Hüllkurvenspektrum",
            "Bandpass im Resonanzbereich → Hüllkurve → Spektrum.\nMit Lagergeometrie werden BPFO, BPFI, BSF und FTF markiert und bewertet.",
        ) {
            let p = &app.state.p;
            let band = (p.env_f1, p.env_f2);
            let shaft = (p.shaft_rpm > 0.0).then_some(p.shaft_rpm / 60.0);
            let bearing = p.use_bearing.then_some(BearingGeometry {
                rolling_elements: p.bearing_z,
                ball_diameter: p.bearing_d,
                pitch_diameter: p.bearing_dp,
                contact_angle_deg: p.bearing_alpha,
            });
            if bearing.is_some() && shaft.is_none() {
                super::log_err(app, anyhow::anyhow!("Für Lagerfrequenzen bitte die Wellendrehzahl angeben"));
            } else if let Some(s) = primary(app) {
                app.analyze("Hüllkurve", move || Ok(vec![vibration::envelope_spectrum(&s, band, shaft, bearing)?]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Ordnungsanalyse");
        num(ui, "bis Ordnung", &mut app.state.p.order_max, 1.0..=200.0, 0.5, "");
        ui.checkbox(&mut app.state.p.order_use_tacho, "Drehzahl aus Tacho (Zweitkanal)");
        if app.state.p.order_use_tacho {
            num(ui, "Impulse/U", &mut app.state.p.pulses_per_rev, 0.01..=10_000.0, 1.0, "");
        } else {
            ui.weak(format!("konstant {} 1/min", crate::report::fmt_num(app.state.p.shaft_rpm)));
        }
        if run_tip(
            ui,
            "Ordnungsspektrum",
            "Amplituden über Vielfachen der Drehfrequenz.\nMit Tacho: winkelsynchrones Resampling – auch bei Hochlauf/Auslauf scharf.",
        ) {
            order_action(app);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "ISO 2631-1");
        combo(
            ui,
            "weighting",
            "Bewertung",
            &mut app.state.p.weighting,
            &norms::Weighting::ALL,
            norms::Weighting::name,
        );
        num(ui, "Exposition", &mut app.state.p.exposure_h, 0.01..=24.0, 0.25, "h/Tag");
        if run_tip(
            ui,
            "Ganzkörperschwingung",
            "Frequenzbewertete Beschleunigung a_w, VDV, MTVV, Tagesexposition A(8) und Komfortstufe",
        ) {
            let (w, h) = (app.state.p.weighting, app.state.p.exposure_h);
            if let Some(s) = primary(app) {
                app.analyze("ISO 2631-1", move || Ok(vec![norms::iso_2631(&s, w, h)?]));
            }
        }
        ui.separator();
        section(ui, "DIN EN 60068");
        num(ui, "Grenzwert", &mut app.state.p.din_limit_g, 0.0..=10_000.0, 0.5, "g");
        if run_tip(
            ui,
            "Schock/Vibration prüfen",
            "Spitzenwerte, Effektivwert und Überschreitungen gegenüber dem Prüfgrenzwert",
        ) {
            let l = app.state.p.din_limit_g;
            if let Some(s) = primary(app) {
                app.analyze("DIN EN 60068", move || Ok(vec![norms::din_en_60068(&s, (l > 0.0).then_some(l))]));
            }
        }
    });
}

fn velocity_channel(app: &mut App) {
    let Some(revision) = app.state.active_data().map(|d| d.revision.clone()) else {
        return;
    };
    let (f1, f2) = (app.state.p.f_low, app.state.p.f_high);
    let Some(s) = primary(app) else { return };
    app.spawn(format!("Geschwindigkeit aus {}", s.name), move || {
        let v = norms::velocity_mm_s(&s, f1, f2)?;
        let channel = Channel {
            name: format!("{} v", s.name),
            unit: "mm/s".into(),
            comment: format!(
                "berechnet: Schwinggeschwindigkeit aus „{}“, Band {}–{} Hz",
                s.name,
                crate::report::fmt_num(f1),
                crate::report::fmt_num(f2)
            ),
            values: v,
            x: XAxis::Uniform { dx: 1.0 / s.fs, x0: s.t0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
        };
        Ok(Output::NewChannel {
            revision,
            channel,
            result: None,
        })
    });
}

fn order_action(app: &mut App) {
    let max_order = app.state.p.order_max;
    if app.state.p.order_use_tacho {
        let ppr = app.state.p.pulses_per_rev;
        let Some((sig, tacho)) = aligned_pair(app) else { return };
        app.analyze("Ordnungsanalyse", move || {
            Ok(vec![vibration::order_analysis(
                &sig,
                SpeedSource::Tacho {
                    values: &tacho.values,
                    pulses_per_rev: ppr,
                    level: None,
                },
                max_order,
            )?])
        });
    } else {
        let rpm = app.state.p.shaft_rpm;
        if rpm <= 0.0 {
            super::log_err(app, anyhow::anyhow!("Bitte eine Wellendrehzahl > 0 angeben oder den Tachokanal verwenden"));
            return;
        }
        if let Some(s) = primary(app) {
            app.analyze("Ordnungsanalyse", move || {
                Ok(vec![vibration::order_analysis(&s, SpeedSource::Constant(rpm), max_order)?])
            });
        }
    }
}
