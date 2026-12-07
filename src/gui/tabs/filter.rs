//! Register „Filter & Qualität“: Filter als neuer Kanal, Datenqualität,
//! Ausreißersuche und Messunsicherheit nach GUM.

use eframe::egui;

use super::{combo, int, log_err, num, primary, run_tip, section};
use crate::analysis::uncertainty::{Distribution, TypeB};
use crate::analysis::{anomaly, quality, uncertainty};
use crate::data::Channel;
use crate::dsp::decimate_minmax;
use crate::dsp::filter::{FilterKind, FilterSpec};
use crate::gui::app::App;
use crate::gui::worker::Output;
use crate::report::{AnalysisOutput, PlotSpec, Series, Table, fmt_num};

/// Lücken (NaN) linear überbrücken, damit IIR-Filter nicht „vergiftet“ werden.
/// Rückgabe: gefüllte Werte und Anzahl ersetzter Stellen.
pub fn fill_gaps(v: &[f64]) -> anyhow::Result<(Vec<f64>, usize)> {
    let good: Vec<usize> = (0..v.len()).filter(|&i| v[i].is_finite()).collect();
    anyhow::ensure!(good.len() >= 2, "Zu wenige gültige Werte zum Filtern");
    if good.len() == v.len() {
        return Ok((v.to_vec(), 0));
    }
    let mut out = v.to_vec();
    let mut n = 0;
    for i in 0..v.len() {
        if v[i].is_finite() {
            continue;
        }
        n += 1;
        let p = good.partition_point(|&k| k < i);
        out[i] = if p == 0 {
            v[good[0]]
        } else if p >= good.len() {
            v[good[good.len() - 1]]
        } else {
            let (a, b) = (good[p - 1], good[p]);
            let w = (i - a) as f64 / (b - a) as f64;
            v[a] * (1.0 - w) + v[b] * w
        };
    }
    Ok((out, n))
}

fn rms(v: &[f64]) -> f64 {
    let f: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    (f.iter().map(|x| x * x).sum::<f64>() / f.len().max(1) as f64).sqrt()
}

fn span(v: &[f64]) -> f64 {
    let (lo, hi) = v
        .iter()
        .filter(|x| x.is_finite())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |a, x| (a.0.min(*x), a.1.max(*x)));
    hi - lo
}

/// Filtert einen Kanal und liefert den neuen Kanal samt Vergleich.
pub fn filter_channel(ch: &Channel, fs: f64, spec: &FilterSpec) -> anyhow::Result<(Channel, AnalysisOutput)> {
    if spec.kind.uses_frequency() {
        let nyq = fs / 2.0;
        anyhow::ensure!(
            spec.f1 > 0.0 && spec.f1 < nyq,
            "Grenzfrequenz {} Hz muss zwischen 0 und fs/2 = {} Hz liegen",
            fmt_num(spec.f1),
            fmt_num(nyq)
        );
        if spec.kind.needs_second_freq() {
            anyhow::ensure!(
                spec.f2 > spec.f1 && spec.f2 < nyq,
                "Obere Grenzfrequenz muss über {} Hz und unter fs/2 = {} Hz liegen",
                fmt_num(spec.f1),
                fmt_num(nyq)
            );
        }
    }
    let (filled, gaps) = fill_gaps(&ch.values)?;
    let mut y = spec.apply(&filled, fs)?;
    // Lücken bleiben Lücken – es werden keine Messwerte erfunden
    for (o, v) in y.iter_mut().zip(&ch.values) {
        if !v.is_finite() {
            *o = f64::NAN;
        }
    }
    let desc = spec.describe();
    let new = Channel {
        name: format!("{} gefiltert", ch.name),
        unit: ch.unit.clone(),
        comment: format!("gefiltert: {desc} (aus „{}“)", ch.name),
        values: y,
        x: ch.x.clone(),
        x_is_time: ch.x_is_time,
        x_unit: ch.x_unit.clone(),
        source_x_unit: ch.source_x_unit.clone(),
    };
    let mut out = AnalysisOutput::new("Signalaufbereitung", format!("Filter: {desc}"), ch.label());
    let u = ch.unit.as_str();
    let (r0, r1) = (rms(&ch.values), rms(&new.values));
    out.tables.push(Table::key_values(
        "Filterwirkung",
        vec![
            ("Filter", desc.clone().into(), ""),
            ("Abtastrate", fs.into(), "Hz"),
            ("Effektivwert vorher", r0.into(), u),
            ("Effektivwert nachher", r1.into(), u),
            ("Schwingbreite vorher", span(&ch.values).into(), u),
            ("Schwingbreite nachher", span(&new.values).into(), u),
            ("Überbrückte Lücken (NaN)", gaps.into(), "Werte"),
        ],
    ));
    out.summary
        .push(format!("Neuer Kanal „{}“ angelegt (steht links in der Kanalauswahl).", new.name));
    if r0 > 0.0 {
        out.summary.push(format!(
            "Effektivwert {} → {} {u} ({} % bleiben erhalten).",
            fmt_num(r0),
            fmt_num(r1),
            fmt_num((r1 / r0 * 1000.0).round() / 10.0)
        ));
    }
    if spec.kind.uses_frequency() {
        out.summary
            .push("Nullphasig gefiltert (vorwärts und rückwärts) – keine zeitliche Verschiebung.".into());
    }
    if gaps > 0 {
        out.summary
            .push(format!("{gaps} fehlende Werte wurden zum Filtern überbrückt und bleiben im Ergebnis leer."));
    }
    let x = ch.x_values();
    let (xa, ya) = decimate_minmax(&x, &ch.values, 4000);
    let (xb, yb) = decimate_minmax(&x, &new.values, 4000);
    let x_label = if ch.x_is_time { "Zeit [s]".to_string() } else { format!("x [{}]", ch.x_unit) };
    out.plots.push(PlotSpec::xy(
        format!("Vergleich – {}", ch.name),
        x_label,
        if u.is_empty() { "Amplitude".to_string() } else { format!("Amplitude [{u}]") },
        vec![Series::line("Original", xa, ya), Series::line("gefiltert", xb, yb)],
    ));
    Ok((new, out))
}

pub fn params(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal_wrapped(|ui| {
        section(ui, "Filter");
        let f = &mut app.state.p.filter;
        combo(ui, "filter-kind", "", &mut f.kind, &FilterKind::ALL, FilterKind::name);
        if f.kind.uses_frequency() {
            let l1 = if f.kind.needs_second_freq() { "von" } else { "Grenzfrequenz" };
            num(ui, l1, &mut f.f1, 0.0001..=1e9, 0.5, "Hz");
            if f.kind.needs_second_freq() {
                num(ui, "bis", &mut f.f2, 0.0001..=1e9, 0.5, "Hz");
            }
            int(ui, "Ordnung", &mut f.order, 1..=10);
            if f.kind.is_chebyshev() {
                num(ui, "Welligkeit", &mut f.ripple_db, 0.01..=6.0, 0.05, "dB");
            }
        } else {
            int(ui, "Fensterlänge", &mut f.order, 3..=100_001);
            ui.label("Werte");
            if f.kind == FilterKind::SavitzkyGolay {
                int(ui, "Polynomgrad", &mut f.poly, 1..=10);
            }
        }
        if run_tip(
            ui,
            "Filtern → neuer Kanal",
            "Legt den gefilterten Hauptkanal als zusätzlichen Kanal an.\nDanach steht er für alle anderen Auswertungen zur Verfügung.",
        ) {
            filter_action(app);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Qualität");
        if run_tip(
            ui,
            "Datenqualität prüfen",
            "Signal-Rausch-Abstand, Klirrfaktor, Drift, Offset, Rauschboden, Ausreißer und Übersteuerung (Clipping) mit Gesamtbewertung",
        ) && let Some(s) = primary(app)
        {
            app.analyze("Datenqualität", move || Ok(vec![quality::quality_analysis(&s)]));
        }
        ui.separator();
        section(ui, "Ausreißer");
        num(ui, "Erwarteter Anteil", &mut app.state.p.contamination, 0.0001..=0.5, 0.001, "");
        if run_tip(
            ui,
            "Ausreißer suchen",
            "Vergleich mehrerer Verfahren: Z-Score, robuster Z-Score, IQR, Isolation Forest, DBSCAN, LOF",
        ) {
            let c = app.state.p.contamination;
            if let Some(s) = primary(app) {
                app.analyze("Ausreißer", move || Ok(vec![anomaly::anomaly_analysis(&s, c)]));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        section(ui, "Messunsicherheit (GUM)");
        num(ui, "Erweiterungsfaktor k", &mut app.state.p.coverage_k, 1.0..=4.0, 0.05, "");
        if run_tip(
            ui,
            "Unsicherheit berechnen",
            "Typ A aus der Streuung der Messwerte, Typ B aus den Beiträgen unten (Kalibrierschein, Datenblatt …)",
        ) {
            let (tb, k) = (app.state.p.type_b.clone(), app.state.p.coverage_k);
            if let Some(s) = primary(app) {
                app.analyze("Messunsicherheit", move || Ok(vec![uncertainty::gum(&s, &tb, k)]));
            }
        }
    });
    egui::CollapsingHeader::new(format!("Beiträge Typ B ({})", app.state.p.type_b.len()))
        .id_salt("typeb")
        .show(ui, |ui| {
            ui.weak("Halbbreite bei Rechteck/Dreieck, erweiterte Unsicherheit (k = 2) bei Normalverteilung – in der Einheit des Hauptkanals.");
            let mut remove = None;
            for (i, b) in app.state.p.type_b.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut b.name).desired_width(200.0));
                    ui.add(egui::DragValue::new(&mut b.half_width).speed(0.001).max_decimals(6));
                    combo(ui, &format!("tb-dist-{i}"), "", &mut b.distribution, &Distribution::ALL, Distribution::name);
                    if ui.small_button("✖").on_hover_text("Beitrag entfernen").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                app.state.p.type_b.remove(i);
            }
            if ui.button("➕ Beitrag").clicked() {
                app.state.p.type_b.push(TypeB {
                    name: format!("Beitrag {}", app.state.p.type_b.len() + 1),
                    half_width: 0.0,
                    distribution: Distribution::Rectangular,
                });
            }
        });
}

fn filter_action(app: &mut App) {
    let Some(data) = app.state.active_data() else { return };
    let Some(ch) = data.ds.channels.get(app.state.primary).cloned() else {
        return;
    };
    let revision = data.revision.clone();
    let Some(fs) = app.state.fs_override().or(ch.sample_rate()) else {
        log_err(
            app,
            anyhow::anyhow!("Kanal '{}': Abtastrate unbekannt – bitte links „Abtastrate überschreiben“ setzen", ch.name),
        );
        return;
    };
    if ch.sampling_irregularity() > 0.01 && app.state.p.filter.kind.uses_frequency() {
        app.state.log(
            crate::gui::state::LogLevel::Warn,
            format!(
                "Kanal '{}' ist ungleichmäßig abgetastet – Filter rechnet mit der mittleren Abtastrate {} Hz",
                ch.name,
                fmt_num(fs)
            ),
        );
    }
    let spec = app.state.p.filter.clone();
    app.spawn(format!("Filter {}", ch.name), move || {
        let (channel, result) = filter_channel(&ch, fs, &spec)?;
        Ok(Output::NewChannel {
            revision,
            channel,
            result: Some(result),
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::XAxis;

    #[test]
    fn gaps_are_bridged_and_restored() {
        let (f, n) = fill_gaps(&[1.0, f64::NAN, 3.0, f64::NAN]).unwrap();
        assert_eq!(n, 2);
        assert_eq!(f, vec![1.0, 2.0, 3.0, 3.0]);

        let fs = 1000.0;
        let mut v: Vec<f64> = (0..2000)
            .map(|i| (2.0 * std::f64::consts::PI * 5.0 * i as f64 / fs).sin() + 0.5 * (2.0 * std::f64::consts::PI * 200.0 * i as f64 / fs).sin())
            .collect();
        v[500] = f64::NAN;
        let ch = Channel {
            name: "a".into(),
            unit: "V".into(),
            comment: String::new(),
            values: v,
            x: XAxis::Uniform { dx: 1.0 / fs, x0: 0.0 },
            x_is_time: true,
            x_unit: "s".into(),
            source_x_unit: "ms".into(),
        };
        let spec = FilterSpec {
            kind: FilterKind::ButterLowpass,
            f1: 20.0,
            ..Default::default()
        };
        let (new, out) = filter_channel(&ch, fs, &spec).unwrap();
        assert!(new.values[500].is_nan());
        assert!(new.values.iter().enumerate().all(|(i, v)| i == 500 || v.is_finite()));
        // 200-Hz-Anteil entfernt: RMS ≈ 1/√2
        let r = rms(&new.values[200..1800]);
        assert!((r - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.02, "rms {r}");
        assert!(new.comment.starts_with("gefiltert"));
        assert_eq!(out.plots.len(), 1);
        assert!(filter_channel(&ch, fs, &FilterSpec { f1: 600.0, ..spec }).is_err());
    }
}
