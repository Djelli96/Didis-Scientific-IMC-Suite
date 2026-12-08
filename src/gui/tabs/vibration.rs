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
    channel_hint(ui, app, &MOTION, tr!("Schwingungsanalysen", "vibration analysis"));
    ui.horizontal_wrapped(|ui| {
        section(ui, "ISO 10816 / 20816");
        combo(
            ui,
            "machine",
            tr!("Maschinenklasse", "Machine class"),
            &mut app.state.p.machine_class,
            &norms::MachineClass::ALL,
            norms::MachineClass::name,
        );
        num(ui, tr!("ab", "from"), &mut app.state.p.f_low, 0.1..=1000.0, 0.5, "Hz");
        if run_tip(
            ui,
            tr!("Zustand bewerten", "Assess condition"),
            tr!(
                "Effektivwert der Schwinggeschwindigkeit (10/2 Hz … 1 kHz) mit Zonen A–D.\nBeschleunigung (g, m/s²) wird automatisch integriert.",
                "RMS vibration velocity (10/2 Hz … 1 kHz) with zones A–D.\nAcceleration (g, m/s²) is integrated automatically."
            ),
        ) {
            let (c, f) = (app.state.p.machine_class, app.state.p.f_low);
            if let Some(s) = primary(app) {
                app.analyze("ISO 10816", move || Ok(vec![norms::iso_10816(&s, c, f)?]));
            }
        }
        if run_tip(
            ui,
            tr!("Diagnose", "Diagnostics"),
            tr!(
                "Kurtosis, Crest-Faktor, K(t)-Kennwert und die stärksten Spektrallinien",
                "Kurtosis, crest factor, K(t) metric and the strongest spectral lines"
            ),
        ) && let Some(s) = primary(app)
        {
            app.analyze(tr!("Schwingungsdiagnose", "Vibration diagnostics"), move || {
                Ok(vec![vibration::diagnostics(&s)])
            });
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Integration");
        num(ui, "Band", &mut app.state.p.f_low, 0.1..=1000.0, 0.5, "");
        num(ui, "…", &mut app.state.p.f_high, 1.0..=1e6, 10.0, "Hz");
        if run_tip(
            ui,
            "a → v → s",
            tr!(
                "Beschleunigung, Geschwindigkeit und Weg im Band (Integration im Frequenzbereich, ohne Drift)",
                "Acceleration, velocity and displacement in the selected band (drift-free integration in the frequency domain)"
            ),
        ) {
            let (f1, f2) = (app.state.p.f_low, app.state.p.f_high);
            if let Some(s) = primary(app) {
                app.analyze("Integration", move || Ok(vec![integration_analysis(&s, f1, f2)?]));
            }
        }
        if run_tip(
            ui,
            tr!("v als Kanal", "Save velocity as channel"),
            tr!(
                "Schwinggeschwindigkeit in mm/s als neuen Kanal anlegen",
                "Create a new channel for vibration velocity in mm/s"
            ),
        ) {
            velocity_channel(app);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Hüllkurve / Wälzlager", "Envelope / rolling bearings"));
        num(ui, "Band", &mut app.state.p.env_f1, 1.0..=1e6, 50.0, "");
        num(ui, "…", &mut app.state.p.env_f2, 1.0..=1e6, 50.0, "Hz");
        num(ui, tr!("Wellendrehzahl", "Shaft speed"), &mut app.state.p.shaft_rpm, 0.0..=1e6, 5.0, "1/min");
        ui.checkbox(&mut app.state.p.use_bearing, tr!("Lagergeometrie", "Bearing geometry"));
        if app.state.p.use_bearing {
            let p = &mut app.state.p;
            num(ui, tr!("Wälzkörper", "Rolling elements"), &mut p.bearing_z, 3.0..=100.0, 1.0, "");
            num(ui, tr!("Ø Wälzkörper", "Rolling element diameter"), &mut p.bearing_d, 0.01..=1000.0, 0.01, "mm");
            num(ui, tr!("Ø Teilkreis", "Pitch diameter"), &mut p.bearing_dp, 0.01..=5000.0, 0.01, "mm");
            num(ui, tr!("Druckwinkel", "Contact angle"), &mut p.bearing_alpha, 0.0..=60.0, 0.5, "°");
        }
        if run_tip(
            ui,
            tr!("Hüllkurvenspektrum", "Envelope spectrum"),
            tr!(
                "Bandpass im Resonanzbereich → Hüllkurve → Spektrum.\nMit Lagergeometrie werden BPFO, BPFI, BSF und FTF markiert und bewertet.",
                "Band-pass filter around the resonance, then calculate the envelope and its spectrum.\nBearing geometry lets you identify and assess BPFO, BPFI, BSF and FTF.",
            ),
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
                super::log_err(app, anyhow::anyhow!(tr!("Für Lagerfrequenzen bitte die Wellendrehzahl angeben", "Enter the shaft speed to calculate bearing frequencies")));
            } else if let Some(s) = primary(app) {
                app.analyze(tr!("Hüllkurve", "Envelope"), move || Ok(vec![vibration::envelope_spectrum(&s, band, shaft, bearing)?]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Ordnungsanalyse", "Order analysis"));
        num(ui, tr!("bis Ordnung", "Maximum order"), &mut app.state.p.order_max, 1.0..=200.0, 0.5, "");
        ui.checkbox(&mut app.state.p.order_use_tacho, tr!("Drehzahl aus Tacho (Zweitkanal)", "Speed from tachometer (secondary channel)"));
        if app.state.p.order_use_tacho {
            num(ui, tr!("Impulse/U", "Pulses/rev"), &mut app.state.p.pulses_per_rev, 0.01..=10_000.0, 1.0, "");
        } else {
            ui.weak(tr_fmt!("konstant {} 1/min", "constant {} rpm", crate::report::fmt_num(app.state.p.shaft_rpm)));
        }
        if run_tip(
            ui,
            tr!("Ordnungsspektrum", "Order spectrum"),
            tr!(
                "Amplituden über Vielfachen der Drehfrequenz.\nMit Tacho: Winkelabtastung mit Anti-Aliasing und bei ausreichender Drehzahlvariation eine Ordnungskarte.",
                "Amplitude versus multiples of the rotational frequency.\nWith a tachometer: angle resampling with anti-aliasing and an order map when speed varies sufficiently.",
            ),
        ) {
            order_action(app);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "ISO 2631-1");
        combo(
            ui,
            "weighting",
            tr!("Bewertung", "Weighting"),
            &mut app.state.p.weighting,
            &norms::Weighting::ALL,
            norms::Weighting::name,
        );
        num(
            ui,
            tr!("Exposition", "Exposure"),
            &mut app.state.p.exposure_h,
            0.01..=24.0,
            0.25,
            tr!("h/Tag", "h/day"),
        );
        if run_tip(
            ui,
            tr!("Ganzkörperschwingung", "Whole-body vibration"),
            tr!(
                "Frequenzbewertete Beschleunigung a_w, VDV, MTVV, Tagesexposition A(8) und Komfortstufe",
                "Frequency-weighted acceleration a_w, VDV, MTVV, daily exposure A(8) and comfort level"
            ),
        ) {
            let (w, h) = (app.state.p.weighting, app.state.p.exposure_h);
            if let Some(s) = primary(app) {
                app.analyze("ISO 2631-1", move || Ok(vec![norms::iso_2631(&s, w, h)?]));
            }
        }
        ui.separator();
        section(ui, "DIN EN 60068");
        num(ui, tr!("Grenzwert", "Limit"), &mut app.state.p.din_limit_g, 0.0..=10_000.0, 0.5, "g");
        if run_tip(
            ui,
            tr!("Schock/Vibration prüfen", "Check shock and vibration"),
            tr!(
                "Spitzenwerte, Effektivwert und Überschreitungen gegenüber dem Prüfgrenzwert",
                "Peak and RMS values, plus instances where the test limit was exceeded"
            ),
        ) {
            let l = app.state.p.din_limit_g;
            if let Some(s) = primary(app) {
                app.analyze("DIN EN 60068", move || Ok(vec![norms::din_en_60068(&s, (l > 0.0).then_some(l))]));
            }
        }
    });
}

fn velocity_channel(app: &mut App) {
    let Some(data) = app.state.active_data() else { return };
    let revision = data.revision.clone();
    let source_index = app.state.primary;
    let Some(source) = data.ds.channels.get(source_index) else { return };
    let source_name = source.name.clone();
    let source_grid = match source.x {
        XAxis::Uniform { dx, x0 } => Some((dx, x0, source.len())),
        XAxis::Explicit(_) => None,
    };
    let mut metadata = source.metadata.for_derived_channel(true);
    metadata.trigger_time = metadata.trigger_time.or_else(|| data.ds.trigger_time.clone());
    let dataset = data.ds.clone();
    let (f1, f2) = (app.state.p.f_low, app.state.p.f_high);
    let Some(s) = primary(app) else { return };
    metadata.derivation = Some(crate::data::Derivation::new(
        vec![source_name],
        crate::data::DerivationOperation::Velocity {
            lower_hz: f1,
            upper_hz: f2,
            sample_rate_hz: s.fs,
        },
    ));
    // Signal preparation can trim missing endpoints or replace an overridden
    // sample grid. Original segment indexes then no longer address this output.
    if source_grid.is_none_or(|(dx, x0, len)| dx != 1.0 / s.fs || x0 != s.t0 || len != s.values.len()) {
        metadata.segments.clear();
    }
    app.spawn_analysis(tr_fmt!("Geschwindigkeit aus {}", "Velocity from {}", s.name), move || {
        let mut v = norms::velocity_mm_s(&s, f1, f2)?;
        restore_velocity_gaps(&dataset.channels[source_index].values, &mut v);
        let channel = Channel {
            name: format!("{} v", s.name),
            unit: "mm/s".into(),
            comment: tr_fmt!(
                "berechnet: Schwinggeschwindigkeit aus „{}“, Band {}–{} Hz",
                "calculated: vibration velocity from “{}”, band {}–{} Hz",
                s.name,
                crate::report::fmt_num(f1),
                crate::report::fmt_num(f2)
            ),
            values: v,
            x: XAxis::Uniform { dx: 1.0 / s.fs, x0: s.t0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata,
        };
        Ok(Output::NewChannel {
            revision,
            channel: Box::new(channel),
            result: None,
        })
    });
}

fn restore_velocity_gaps(source: &[f64], velocity: &mut [f64]) {
    // Signal::from_channel trims leading/trailing nonfinite samples before
    // filtering, so the first output sample matches the first valid input.
    let first = source.iter().position(|sample| sample.is_finite()).unwrap_or(source.len());
    for (original, output) in source[first..].iter().zip(velocity) {
        if !original.is_finite() {
            *output = f64::NAN;
        }
    }
}

fn order_action(app: &mut App) {
    let max_order = app.state.p.order_max;
    if app.state.p.order_use_tacho {
        let ppr = app.state.p.pulses_per_rev;
        let Some((sig, tacho)) = aligned_pair(app) else { return };
        app.analyze(tr!("Ordnungsanalyse", "Order analysis"), move || {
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
            super::log_err(
                app,
                anyhow::anyhow!(tr!(
                    "Bitte eine Wellendrehzahl > 0 angeben oder den Tachokanal verwenden",
                    "Enter a shaft speed above zero or use the tachometer channel"
                )),
            );
            return;
        }
        if let Some(s) = primary(app) {
            app.analyze(tr!("Ordnungsanalyse", "Order analysis"), move || {
                Ok(vec![vibration::order_analysis(&s, SpeedSource::Constant(rpm), max_order)?])
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_velocity_retains_original_gaps_after_signal_trimming() {
        let measurements = [f64::NAN, 1.0, f64::NAN, 4.0, f64::INFINITY, 2.0, f64::NAN];
        let mut velocity = [3.0; 5];
        restore_velocity_gaps(&measurements, &mut velocity);
        assert_eq!([velocity[0], velocity[2], velocity[4]], [3.0; 3]);
        assert!(velocity[1].is_nan() && velocity[3].is_nan());
    }
}
