//! Register „Mechanik & Ereignisse“: Rainflow-Zählung mit Wöhlerlinie,
//! Schwellwert-Ereignisse, Nulldurchgänge, Drehzahl aus Tacho, Sprungantwort
//! und Kanalrechner (Temperatur, Kraft, Druck, Dehnung … beliebig verrechnen).

use eframe::egui::{self, RichText};

use super::{int, log_err, num, opt_num, primary, run_tip, section};
use crate::analysis::{Signal, calculator, events, fatigue, time_series_plot};
use crate::data::{Channel, XAxis};
use crate::gui::app::App;
use crate::gui::worker::Output;
use crate::report::{AnalysisOutput, PlotSpec, fmt_num};

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Betriebsfestigkeit", "Fatigue"));
        int(ui, tr!("Klassen", "Bins"), &mut app.state.p.rainflow_bins, 4..=128);
        ui.checkbox(&mut app.state.p.use_sn, tr!("Wöhlerlinie", "S–N curve"));
        if app.state.p.use_sn {
            let sn = &mut app.state.p.sn;
            num(ui, tr!("Neigung k", "Slope k"), &mut sn.slope, 1.0..=20.0, 0.1, "");
            num(ui, tr!("Schwingbreite", "Cycle range"), &mut sn.s_ref, 1e-9..=1e12, 1.0, "");
            num(ui, tr!("bei N =", "at N ="), &mut sn.n_ref, 1.0..=1e12, 1e5, "");
            opt_num(ui, tr!("Dauerfestigkeit", "Endurance limit"), &mut sn.endurance, sn.s_ref * 0.5);
        }
        if run_tip(
            ui,
            tr!("Rainflow-Zählung", "Rainflow counting"),
            tr!(
                "Zählung der Schwingspiele nach ASTM E1049 (Drei-Punkt-Verfahren), Kollektiv und Rainflow-Matrix.\nMit Wöhlerlinie: Schadenssumme nach Palmgren-Miner. Schwingbreite in der Einheit des Kanals.",
                "Count load cycles according to ASTM E1049 (three-point method) and display the cycle distribution and rainflow matrix.\nWith an S–N curve, calculate cumulative Palmgren–Miner damage. Cycle ranges use the channel's unit.",
            ),
        ) {
            let (b, sn) = (app.state.p.rainflow_bins, app.state.p.use_sn.then_some(app.state.p.sn));
            if let Some(data) = app.state.active_data() {
                let dataset = data.ds.clone();
                let index = app.state.primary;
                app.analyze(tr!("Rainflow-Zählung", "Rainflow counting"), move || {
                    let channel = dataset.channels.get(index).ok_or_else(|| {
                        anyhow::anyhow!(tr!("Hauptkanal fehlt", "Primary channel not available"))
                    })?;
                    Ok(vec![fatigue::rainflow_channel_analysis(channel, b, sn)?])
                });
            }
        }
    });
    rainflow_matrix_controls(ui, app);
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Ereignisse", "Events"));
        ui.label(tr!("Schwelle", "Threshold"));
        ui.add(egui::DragValue::new(&mut app.state.p.threshold).speed(0.1).max_decimals(6));
        ui.radio_value(&mut app.state.p.threshold_above, true, tr!("überschritten", "above"));
        ui.radio_value(&mut app.state.p.threshold_above, false, tr!("unterschritten", "below"));
        num(ui, tr!("mind.", "min."), &mut app.state.p.threshold_min_s, 0.0..=1e6, 0.01, "s");
        if run_tip(
            ui,
            tr!("Schwellwert-Ereignisse", "Threshold events"),
            tr!(
                "Wann, wie lange und wie stark wurde die Schwelle verletzt (z. B. Temperatur > 80 °C, Druck < 2 bar)?",
                "When, for how long, and by how much was the threshold crossed (e.g. temperature > 80 °C or pressure < 2 bar)?"
            ),
        ) {
            let (l, a, m) = (app.state.p.threshold, app.state.p.threshold_above, app.state.p.threshold_min_s);
            if let Some(s) = primary(app) {
                app.analyze(tr!("Schwellwert", "Threshold"), move || Ok(vec![events::threshold_events(&s, l, a, m)]));
            }
        }
        if run_tip(
            ui,
            tr!("Nulldurchgänge", "Mean crossings"),
            tr!(
                "Anzahl, Rate und Frequenz aus den Durchgängen durch den Mittelwert",
                "Count, rate and frequency of crossings through the mean value"
            ),
        ) && let Some(s) = primary(app)
        {
            app.analyze(tr!("Nulldurchgänge", "Mean crossings"), move || Ok(vec![events::zero_crossings(&s)]));
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Drehzahl", "Rotational speed"));
        num(ui, tr!("Impulse/U", "Pulses/rev"), &mut app.state.p.pulses_per_rev, 0.01..=10_000.0, 1.0, "");
        if run_tip(
            ui,
            tr!("Drehzahl aus Tacho (Hauptkanal)", "Speed from tachometer (primary channel)"),
            tr!(
                "Erkennt die Impulsflanken und legt den Drehzahlverlauf in 1/min als neuen Kanal an",
                "Detect pulse edges and create a channel for rotational speed in rpm"
            ),
        ) {
            tacho_action(app);
        }
        ui.separator();
        section(ui, tr!("Sprungantwort", "Step response"));
        num(
            ui,
            tr!("Toleranzband ±", "Tolerance band ±"),
            &mut app.state.p.step_band_pct,
            0.1..=50.0,
            0.1,
            "%",
        );
        if run_tip(
            ui,
            tr!("Sprungantwort", "Step response"),
            tr!(
                "Anstiegszeit (10–90 %), t50, Überschwingen, Einschwingzeit – z. B. für Temperatur-, Druck- oder Kraftsprünge",
                "Rise time (10–90%), t50, overshoot and settling time, e.g. for step changes in temperature, pressure or force"
            ),
        ) {
            let b = app.state.p.step_band_pct;
            if let Some(s) = primary(app) {
                app.analyze(tr!("Sprungantwort", "Step response"), move || Ok(vec![events::step_response(&s, b, None)?]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, tr!("Kanalrechner", "Channel calculator"));
        ui.add(
            egui::TextEdit::singleline(&mut app.state.p.calc_formula)
                .desired_width(320.0)
                .hint_text(tr!("z. B. [Spannung L1] * [Strom L1]", "e.g. [Spannung L1] * [Strom L1]")),
        );
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut app.state.p.calc_name).desired_width(120.0));
        ui.label(tr!("Einheit", "Unit"));
        ui.add(egui::TextEdit::singleline(&mut app.state.p.calc_unit).desired_width(60.0));
        if run_tip(
            ui,
            tr!("Kanal berechnen", "Calculate channel"),
            tr!("Legt das Ergebnis der Formel als neuen Kanal an", "Create a new channel from the formula"),
        ) {
            calc_action(app);
        }
    });
    egui::CollapsingHeader::new(tr!("Formelhilfe", "Formula help"))
        .id_salt("calc-help")
        .show(ui, |ui| {
            ui.label(
                RichText::new(tr!(
                    "Kanäle: Name direkt (z. B. ax) oder in eckigen Klammern bei Leerzeichen: [Strom L1]",
                    "Channels: use the name directly (e.g. ax) or put it in brackets if it contains spaces: [Strom L1]"
                ))
                .weak(),
            );
            ui.label(
                RichText::new(tr!(
                    "Operatoren: + − * / ^ und Klammern · Konstanten: pi, e, g0 (9,80665), t (Zeit in s)",
                    "Operators: + − * / ^ and parentheses · Constants: pi, e, g0 (9.80665), t (time in s)"
                ))
                .weak(),
            );
            ui.label(
                RichText::new(tr!(
                    "Funktionen: abs sqrt sin cos tan exp ln log db sign min max atan2 pow · mean rms detrend diff integral",
                    "Functions: abs sqrt sin cos tan exp ln log db sign min max atan2 pow · mean rms detrend diff integral"
                ))
                .weak(),
            );
            ui.label(
                RichText::new(tr!(
                    "Beispiele: [Kraft] / [Fläche] · db([Spannung L1]) · integral([Beschl] * g0) · ([T1] + [T2]) / 2 · diff([Weg]) – Dezimalpunkt: 0.5",
                    "Examples: [Kraft] / [Fläche] · db([Spannung L1]) · integral([Beschl] * g0) · ([T1] + [T2]) / 2 · diff([Weg]) – use a decimal point: 0.5"
                ))
                .weak(),
            );
            ui.label(
                RichText::new(tr!(
                    "Kanäle mit anderer Abtastrate werden auf das Raster des ersten Kanals der Formel interpoliert.",
                    "Channels with different sample rates are interpolated onto the time grid of the first channel in the formula."
                ))
                .weak(),
            );
        });
}

fn rainflow_matrix_controls(ui: &mut egui::Ui, app: &mut App) {
    egui::CollapsingHeader::new(tr!("Rainflow-Matrix: Amplitude × Mittelwert", "Rainflow matrix: amplitude × mean"))
        .id_salt("rainflow-amplitude-mean")
        .show(ui, |ui| {
            let settings = &mut app.state.p.rainflow_matrix;
            ui.horizontal_wrapped(|ui| {
                int(ui, tr!("Amplitudenklassen", "Amplitude bins"), &mut settings.amplitude_bins, 2..=128);
                int(ui, tr!("Mittelwertklassen", "Mean bins"), &mut settings.mean_bins, 2..=128);
                ui.label(tr!("Hysterese (Schwingbreite)", "Hysteresis (full range)"));
                ui.add(egui::DragValue::new(&mut settings.hysteresis).speed(0.1).range(0.0..=f64::MAX));
                let mut fixed = settings.bounds.is_some();
                if ui.checkbox(&mut fixed, tr!("Feste Grenzen", "Fixed limits")).changed() {
                    settings.bounds = fixed.then(fatigue::MatrixBounds::default);
                }
            });
            if let Some(bounds) = &mut settings.bounds {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr!("Amplitude von", "Amplitude from"));
                    ui.add(egui::DragValue::new(&mut bounds.amplitude[0]).speed(0.1).range(0.0..=f64::MAX));
                    ui.label(tr!("bis", "to"));
                    ui.add(egui::DragValue::new(&mut bounds.amplitude[1]).speed(0.1).range(0.0..=f64::MAX));
                    ui.label(tr!("Mittelwert von", "Mean from"));
                    ui.add(egui::DragValue::new(&mut bounds.mean[0]).speed(0.1));
                    ui.label(tr!("bis", "to"));
                    ui.add(egui::DragValue::new(&mut bounds.mean[1]).speed(0.1));
                });
            }
            let settings = *settings;
            if run_tip(
                ui,
                tr!("Matrix berechnen", "Calculate matrix"),
                tr!(
                    "Originalwerte des Hauptkanals; Hysterese und Grenzen in seiner Einheit. Feste Grenzen und gleiche Klassenzahlen erlauben einen Vergleich per Excel-Export. Außerhalb liegende Zyklen werden separat ausgewiesen.",
                    "Original samples from the primary channel; hysteresis and limits are in its unit. Fixed limits and identical bin counts support comparison via Excel. Cycles outside the limits are reported separately."
                ),
            ) {
                rainflow_matrix_action(app, settings);
            }
        });
}

fn rainflow_matrix_action(app: &mut App, settings: fatigue::MatrixSettings) {
    let Some(active) = app.state.active_data() else { return };
    let index = app.state.primary;
    if active.ds.channels.get(index).is_none() {
        return;
    }
    let dataset = active.ds.clone();
    app.analyze(tr!("Rainflow-Matrix", "Rainflow matrix"), move || {
        Ok(vec![fatigue::rainflow_matrix_analysis(&dataset.channels[index], settings)?])
    });
}

fn tacho_action(app: &mut App) {
    let Some(data) = app.state.active_data() else { return };
    let revision = data.revision.clone();
    let Some(source) = data.ds.channels.get(app.state.primary) else { return };
    let source_name = source.name.clone();
    let mut metadata = source.metadata.for_derived_channel(false);
    metadata.trigger_time = metadata.trigger_time.or_else(|| data.ds.trigger_time.clone());
    let ppr = app.state.p.pulses_per_rev;
    let Some(s) = primary(app) else { return };
    metadata.derivation = Some(crate::data::Derivation::new(
        vec![source_name],
        crate::data::DerivationOperation::Tachometer {
            pulses_per_revolution: ppr,
            sample_rate_hz: s.fs,
        },
    ));
    app.spawn_analysis(tr_fmt!("Drehzahl aus {}", "Rotational speed from {}", s.name), move || {
        let (t, rpm, out) = events::tacho_speed(&s, ppr, None)?;
        let channel = Channel {
            name: tr_fmt!("Drehzahl ({})", "Rotational speed ({})", s.name),
            unit: "1/min".into(),
            comment: tr_fmt!(
                "berechnet: Drehzahl aus Tachokanal „{}“, {} Impulse/U",
                "calculated: rotational speed from tachometer channel “{}”, {} pulses/rev",
                s.name,
                fmt_num(ppr)
            ),
            values: rpm,
            x: XAxis::Explicit(t),
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
            metadata,
        };
        Ok(Output::NewChannel {
            revision,
            channel: Box::new(channel),
            result: Some(out),
        })
    });
}

fn calc_action(app: &mut App) {
    let Some(data) = app.state.active_data() else { return };
    let (ds, revision) = (data.ds.clone(), data.revision.clone());
    let (f, name, unit) = (
        app.state.p.calc_formula.trim().to_string(),
        app.state.p.calc_name.trim().to_string(),
        app.state.p.calc_unit.trim().to_string(),
    );
    if f.is_empty() {
        log_err(app, anyhow::anyhow!(tr!("Bitte eine Formel eingeben", "Enter a formula")));
        return;
    }
    if name.is_empty() || ds.find(&name).is_some() {
        log_err(
            app,
            anyhow::anyhow!(tr!(
                "Bitte einen neuen, noch nicht vergebenen Kanalnamen angeben",
                "Enter a channel name that is not already in use"
            )),
        );
        return;
    }
    app.spawn_analysis(tr_fmt!("Kanalrechner {name}", "Channel calculator {name}"), move || {
        let channel = calculator::compute(&ds, &f, &name, &unit)?;
        let mut out = AnalysisOutput::new(tr!("Kanalrechner", "Channel calculator"), format!("{name} = {f}"), channel.label());
        let fin: Vec<f64> = channel.values.iter().copied().filter(|v| v.is_finite()).collect();
        let (lo, hi) = fin.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
        out.summary.push(tr_fmt!(
            "Neuer Kanal „{name}“: {} Werte, {} … {} {unit}.",
            "New channel “{name}”: {} samples, {} … {} {unit}.",
            channel.len(),
            fmt_num(lo),
            fmt_num(hi)
        ));
        if fin.len() < channel.len() {
            out.summary.push(tr_fmt!(
                "{} Werte sind ungültig (z. B. Division durch 0 oder Wurzel aus negativen Zahlen).",
                "{} samples are invalid (e.g. division by zero or the square root of a negative number).",
                channel.len() - fin.len()
            ));
        }
        if let Ok(s) = Signal::from_channel(&channel, None) {
            out.plots.push(PlotSpec::xy(
                format!("{name} = {f}"),
                tr!("Zeit [s]", "Time [s]"),
                s.y_label(),
                vec![time_series_plot(&s, 4000)],
            ));
        }
        Ok(Output::NewChannel {
            revision,
            channel: Box::new(channel),
            result: Some(out),
        })
    });
}
