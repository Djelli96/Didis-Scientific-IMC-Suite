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
        section(ui, "Betriebsfestigkeit");
        int(ui, "Klassen", &mut app.state.p.rainflow_bins, 4..=128);
        ui.checkbox(&mut app.state.p.use_sn, "Wöhlerlinie");
        if app.state.p.use_sn {
            let sn = &mut app.state.p.sn;
            num(ui, "Neigung k", &mut sn.slope, 1.0..=20.0, 0.1, "");
            num(ui, "Schwingbreite", &mut sn.s_ref, 1e-9..=1e12, 1.0, "");
            num(ui, "bei N =", &mut sn.n_ref, 1.0..=1e12, 1e5, "");
            opt_num(ui, "Dauerfestigkeit", &mut sn.endurance, sn.s_ref * 0.5);
        }
        if run_tip(ui, "Rainflow-Zählung", "Zählung der Schwingspiele nach ASTM E1049 (Drei-Punkt-Verfahren), Kollektiv und Rainflow-Matrix.\nMit Wöhlerlinie: Schadenssumme nach Palmgren-Miner. Schwingbreite in der Einheit des Kanals.") {
            let (b, sn) = (app.state.p.rainflow_bins, app.state.p.use_sn.then_some(app.state.p.sn));
            if let Some(s) = primary(app) {
                app.analyze("Rainflow", move || Ok(vec![fatigue::rainflow_analysis(&s, b, sn)]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Ereignisse");
        ui.label("Schwelle");
        ui.add(egui::DragValue::new(&mut app.state.p.threshold).speed(0.1).max_decimals(6));
        ui.radio_value(&mut app.state.p.threshold_above, true, "überschritten");
        ui.radio_value(&mut app.state.p.threshold_above, false, "unterschritten");
        num(ui, "mind.", &mut app.state.p.threshold_min_s, 0.0..=1e6, 0.01, "s");
        if run_tip(
            ui,
            "Schwellwert-Ereignisse",
            "Wann, wie lange und wie stark wurde die Schwelle verletzt (z. B. Temperatur > 80 °C, Druck < 2 bar)?",
        ) {
            let (l, a, m) = (app.state.p.threshold, app.state.p.threshold_above, app.state.p.threshold_min_s);
            if let Some(s) = primary(app) {
                app.analyze("Schwellwert", move || Ok(vec![events::threshold_events(&s, l, a, m)]));
            }
        }
        if run_tip(ui, "Nulldurchgänge", "Anzahl, Rate und Frequenz aus den Durchgängen durch den Mittelwert")
            && let Some(s) = primary(app)
        {
            app.analyze("Nulldurchgänge", move || Ok(vec![events::zero_crossings(&s)]));
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Drehzahl");
        num(ui, "Impulse/U", &mut app.state.p.pulses_per_rev, 0.01..=10_000.0, 1.0, "");
        if run_tip(
            ui,
            "Drehzahl aus Tacho (Hauptkanal)",
            "Erkennt die Impulsflanken und legt den Drehzahlverlauf in 1/min als neuen Kanal an",
        ) {
            tacho_action(app);
        }
        ui.separator();
        section(ui, "Sprungantwort");
        num(ui, "Toleranzband ±", &mut app.state.p.step_band_pct, 0.1..=50.0, 0.1, "%");
        if run_tip(
            ui,
            "Sprungantwort",
            "Anstiegszeit (10–90 %), t50, Überschwingen, Einschwingzeit – z. B. für Temperatur-, Druck- oder Kraftsprünge",
        ) {
            let b = app.state.p.step_band_pct;
            if let Some(s) = primary(app) {
                app.analyze("Sprungantwort", move || Ok(vec![events::step_response(&s, b, None)?]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Kanalrechner");
        ui.add(
            egui::TextEdit::singleline(&mut app.state.p.calc_formula)
                .desired_width(320.0)
                .hint_text("z. B. [Spannung L1] * [Strom L1]"),
        );
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut app.state.p.calc_name).desired_width(120.0));
        ui.label("Einheit");
        ui.add(egui::TextEdit::singleline(&mut app.state.p.calc_unit).desired_width(60.0));
        if run_tip(ui, "Kanal berechnen", "Legt das Ergebnis der Formel als neuen Kanal an") {
            calc_action(app);
        }
    });
    egui::CollapsingHeader::new("Formelhilfe").id_salt("calc-help").show(ui, |ui| {
        ui.label(RichText::new("Kanäle: Name direkt (z. B. ax) oder in eckigen Klammern bei Leerzeichen: [Strom L1]").weak());
        ui.label(RichText::new("Operatoren: + − * / ^ und Klammern · Konstanten: pi, e, g0 (9,80665), t (Zeit in s)").weak());
        ui.label(RichText::new("Funktionen: abs sqrt sin cos tan exp ln log db sign min max atan2 pow · mean rms detrend diff integral").weak());
        ui.label(
            RichText::new("Beispiele: [Kraft] / [Fläche] · db([Spannung L1]) · integral([Beschl] * g0) · ([T1] + [T2]) / 2 · diff([Weg]) – Dezimalpunkt: 0.5")
                .weak(),
        );
        ui.label(RichText::new("Kanäle mit anderer Abtastrate werden auf das Raster des ersten Kanals der Formel interpoliert.").weak());
    });
}

fn tacho_action(app: &mut App) {
    let Some(revision) = app.state.active_data().map(|d| d.revision.clone()) else {
        return;
    };
    let ppr = app.state.p.pulses_per_rev;
    let Some(s) = primary(app) else { return };
    app.spawn(format!("Drehzahl aus {}", s.name), move || {
        let (t, rpm, out) = events::tacho_speed(&s, ppr, None)?;
        let channel = Channel {
            name: format!("Drehzahl ({})", s.name),
            unit: "1/min".into(),
            comment: format!("berechnet: Drehzahl aus Tachokanal „{}“, {} Impulse/U", s.name, fmt_num(ppr)),
            values: rpm,
            x: XAxis::Explicit(t),
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "s".into(),
        };
        Ok(Output::NewChannel {
            revision,
            channel,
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
        log_err(app, anyhow::anyhow!("Bitte eine Formel eingeben"));
        return;
    }
    if name.is_empty() || ds.find(&name).is_some() {
        log_err(app, anyhow::anyhow!("Bitte einen neuen, noch nicht vergebenen Kanalnamen angeben"));
        return;
    }
    app.spawn(format!("Kanalrechner {name}"), move || {
        let channel = calculator::compute(&ds, &f, &name, &unit)?;
        let mut out = AnalysisOutput::new("Kanalrechner", format!("{name} = {f}"), channel.label());
        let fin: Vec<f64> = channel.values.iter().copied().filter(|v| v.is_finite()).collect();
        let (lo, hi) = fin.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
        out.summary.push(format!(
            "Neuer Kanal „{name}“: {} Werte, {} … {} {unit}.",
            channel.len(),
            fmt_num(lo),
            fmt_num(hi)
        ));
        if fin.len() < channel.len() {
            out.summary.push(format!(
                "{} Werte sind ungültig (z. B. Division durch 0 oder Wurzel aus negativen Zahlen).",
                channel.len() - fin.len()
            ));
        }
        if let Ok(s) = Signal::from_channel(&channel, None) {
            out.plots
                .push(PlotSpec::xy(format!("{name} = {f}"), "Zeit [s]", s.y_label(), vec![time_series_plot(&s, 4000)]));
        }
        Ok(Output::NewChannel {
            revision,
            channel,
            result: Some(out),
        })
    });
}
