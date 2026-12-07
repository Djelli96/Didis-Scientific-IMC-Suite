//! Ereignisse im Zeitbereich: Schwellwertüberschreitungen, Nulldurchgänge,
//! Drehzahl aus Tachopulsen und Kennwerte einer Sprungantwort.

use anyhow::{Result, bail, ensure};

use crate::dsp;
use crate::report::{AnalysisOutput, DataBlock, PlotSpec, Series, SeriesStyle, Table, Value, fmt_num};

use super::{Signal, time_series_plot};

/// Durchgänge durch `level` mit Hysterese. Rückgabe: gebrochene Indizes (linear
/// interpoliert), an denen das Signal `level` in steigender (`rising = true`) bzw.
/// fallender Richtung kreuzt. Ein neuer Durchgang zählt erst, nachdem das Signal
/// die Hysterese-Schwelle auf der Gegenseite erreicht hat (entprellt Rauschen).
pub fn crossings(x: &[f64], level: f64, hysteresis: f64, rising: bool) -> Vec<f64> {
    let h = hysteresis.abs();
    let s = if rising { 1.0 } else { -1.0 };
    // In „steigender“ Normalform arbeiten: y = s·(x − level)
    let mut armed = false;
    let mut out = Vec::new();
    for i in 0..x.len() {
        let y = s * (x[i] - level);
        if !y.is_finite() {
            continue;
        }
        if y < -h || (h == 0.0 && y < 0.0) {
            armed = true;
        } else if armed && y >= 0.0 && i > 0 {
            let y0 = s * (x[i - 1] - level);
            let frac = if y0 < 0.0 && y > y0 { -y0 / (y - y0) } else { 0.0 };
            out.push((i - 1) as f64 + frac.clamp(0.0, 1.0));
            armed = false;
        }
    }
    out
}

pub fn rising_edges(x: &[f64], level: f64, hysteresis: f64) -> Vec<f64> {
    crossings(x, level, hysteresis, true)
}

/// Mittlere Frequenz aus steigenden Durchgängen durch den Mittelwert (ganze Perioden).
pub fn frequency_from_crossings(x: &[f64], fs: f64) -> Option<f64> {
    let m = dsp::mean(x);
    let r = dsp::rms(&dsp::detrend_constant(x));
    let e = rising_edges(x, m, 0.1 * r);
    if e.len() < 2 {
        return None;
    }
    let periods = (e.len() - 1) as f64;
    Some(periods * fs / (e[e.len() - 1] - e[0]))
}

#[derive(Clone, Debug)]
pub struct Event {
    pub start: f64,
    pub end: f64,
    pub peak: f64,
    pub peak_time: f64,
}

/// Bereiche, in denen das Signal über (`above`) bzw. unter einem Grenzwert liegt.
pub fn threshold_events(sig: &Signal, level: f64, above: bool, min_duration_s: f64) -> AnalysisOutput {
    let x = &sig.values;
    let s = if above { 1.0 } else { -1.0 };
    let mut events: Vec<Event> = Vec::new();
    let mut i = 0;
    while i < x.len() {
        if s * (x[i] - level) > 0.0 {
            let start = i;
            let mut pk = i;
            while i < x.len() && s * (x[i] - level) > 0.0 {
                if s * x[i] > s * x[pk] {
                    pk = i;
                }
                i += 1;
            }
            // Ein- und Austrittszeit linear interpolieren
            let t_in = if start > 0 {
                start as f64 - 1.0 + frac(x[start - 1], x[start], level)
            } else {
                0.0
            };
            let t_out = if i < x.len() {
                (i - 1) as f64 + frac(x[i - 1], x[i], level)
            } else {
                (x.len() - 1) as f64
            };
            let ev = Event {
                start: sig.t0 + t_in / sig.fs,
                end: sig.t0 + t_out / sig.fs,
                peak: x[pk],
                peak_time: sig.t0 + pk as f64 / sig.fs,
            };
            if ev.end - ev.start >= min_duration_s {
                events.push(ev);
            }
        } else {
            i += 1;
        }
    }
    let u = sig.unit.as_str();
    let dir = if above { "über" } else { "unter" };
    let mut out = AnalysisOutput::new("Ereignisse", format!("Schwellwert-Ereignisse ({dir} {} {u})", fmt_num(level)), sig.label());
    let total: f64 = events.iter().map(|e| e.end - e.start).sum();
    out.tables.push(Table::key_values(
        "Übersicht",
        vec![
            ("Grenzwert", level.into(), u),
            ("Richtung", Value::Text(format!("Werte {dir} dem Grenzwert")), ""),
            ("Mindestdauer", min_duration_s.into(), "s"),
            ("Anzahl Ereignisse", events.len().into(), ""),
            ("Gesamtdauer", total.into(), "s"),
            ("Zeitanteil", (100.0 * total / sig.duration().max(f64::MIN_POSITIVE)).into(), "%"),
            (
                "Extremwert",
                events
                    .iter()
                    .map(|e| e.peak)
                    .fold(f64::NAN, |a, b| if a.is_nan() || s * b > s * a { b } else { a })
                    .into(),
                u,
            ),
        ],
    ));
    let mut t = Table::new(
        "Ereignisliste",
        &[
            "Nr.",
            "Beginn [s]",
            "Ende [s]",
            "Dauer [s]",
            &format!("Extremwert [{u}]"),
            "Zeitpunkt Extremwert [s]",
        ],
    );
    for (k, e) in events.iter().enumerate() {
        t.push(vec![
            (k + 1).into(),
            e.start.into(),
            e.end.into(),
            (e.end - e.start).into(),
            e.peak.into(),
            e.peak_time.into(),
        ]);
    }
    out.tables.push(t);
    out.summary.push(format!(
        "{} Ereignisse {dir} {} {u}, zusammen {} s.",
        events.len(),
        fmt_num(level),
        fmt_num(total)
    ));
    let marks = Series::line(
        "Extremwerte",
        events.iter().map(|e| e.peak_time).collect(),
        events.iter().map(|e| e.peak).collect(),
    )
    .with_style(SeriesStyle::Points);
    out.plots.push(
        PlotSpec::xy(
            format!("Schwellwert-Ereignisse – {}", sig.name),
            "Zeit [s]",
            sig.y_label(),
            vec![time_series_plot(sig, 4000), marks],
        )
        .with_hlines(vec![(level, "Grenzwert".into())]),
    );
    out
}

fn frac(a: f64, b: f64, level: f64) -> f64 {
    if b != a { ((level - a) / (b - a)).clamp(0.0, 1.0) } else { 0.0 }
}

pub fn zero_crossings(sig: &Signal) -> AnalysisOutput {
    let x = &sig.values;
    let m = dsp::mean(x);
    let r = dsp::rms(&dsp::detrend_constant(x));
    let up = crossings(x, m, 0.05 * r, true);
    let down = crossings(x, m, 0.05 * r, false);
    let periods: Vec<f64> = up.windows(2).map(|w| (w[1] - w[0]) / sig.fs).collect();
    let mut out = AnalysisOutput::new("Ereignisse", "Nulldurchgänge (um den Mittelwert)", sig.label());
    let f = if periods.is_empty() { f64::NAN } else { 1.0 / dsp::mean(&periods) };
    let (pmin, pmax) = if periods.is_empty() { (f64::NAN, f64::NAN) } else { dsp::min_max(&periods) };
    out.tables.push(Table::key_values(
        "Nulldurchgänge",
        vec![
            ("Bezugsniveau (Mittelwert)", m.into(), &sig.unit),
            ("Steigende Durchgänge", up.len().into(), ""),
            ("Fallende Durchgänge", down.len().into(), ""),
            ("Durchgangsrate gesamt", ((up.len() + down.len()) as f64 / sig.duration()).into(), "1/s"),
            ("Mittlere Frequenz", f.into(), "Hz"),
            ("Kürzeste Periode", pmin.into(), "s"),
            ("Längste Periode", pmax.into(), "s"),
        ],
    ));
    if periods.len() >= 2 {
        let t: Vec<f64> = up[1..].iter().map(|i| sig.t0 + i / sig.fs).collect();
        let fr: Vec<f64> = periods.iter().map(|p| 1.0 / p).collect();
        out.plots.push(PlotSpec::xy(
            format!("Momentanfrequenz – {}", sig.name),
            "Zeit [s]",
            "Frequenz [Hz]",
            vec![Series::line("f(t)", t, fr)],
        ));
    }
    out
}

/// Drehzahl aus einem Tacho-/Impulskanal.
pub fn tacho_speed(sig: &Signal, pulses_per_rev: f64, level: Option<f64>) -> Result<(Vec<f64>, Vec<f64>, AnalysisOutput)> {
    ensure!(pulses_per_rev > 0.0, "Impulse pro Umdrehung müssen > 0 sein");
    let (lo, hi) = dsp::min_max(&sig.values);
    ensure!(hi > lo, "Tachokanal '{}' ist konstant", sig.name);
    let level = level.unwrap_or((lo + hi) / 2.0);
    let edges = rising_edges(&sig.values, level, 0.1 * (hi - lo));
    if edges.len() < 3 {
        bail!("Im Kanal '{}' wurden nur {} Impulse gefunden – Schwelle prüfen", sig.name, edges.len());
    }
    let t: Vec<f64> = edges.windows(2).map(|w| sig.t0 + (w[0] + w[1]) / 2.0 / sig.fs).collect();
    let rpm: Vec<f64> = edges.windows(2).map(|w| 60.0 * sig.fs / ((w[1] - w[0]) * pulses_per_rev)).collect();
    let (rmin, rmax) = dsp::min_max(&rpm);
    let mut out = AnalysisOutput::new("Ereignisse", "Drehzahl aus Tachopulsen", sig.label());
    out.tables.push(Table::key_values(
        "Drehzahl",
        vec![
            ("Impulse pro Umdrehung", pulses_per_rev.into(), ""),
            ("Schaltschwelle", level.into(), &sig.unit),
            ("Erkannte Impulse", edges.len().into(), ""),
            ("Umdrehungen gesamt", ((edges.len() - 1) as f64 / pulses_per_rev).into(), ""),
            ("Mittlere Drehzahl", dsp::mean(&rpm).into(), "1/min"),
            ("Minimale Drehzahl", rmin.into(), "1/min"),
            ("Maximale Drehzahl", rmax.into(), "1/min"),
            ("Mittlere Drehfrequenz", (dsp::mean(&rpm) / 60.0).into(), "Hz"),
        ],
    ));
    out.summary.push(format!(
        "Drehzahl {} … {} 1/min (Mittel {} 1/min).",
        fmt_num(rmin),
        fmt_num(rmax),
        fmt_num(dsp::mean(&rpm))
    ));
    out.plots.push(PlotSpec::xy(
        format!("Drehzahlverlauf – {}", sig.name),
        "Zeit [s]",
        "Drehzahl [1/min]",
        vec![Series::line("n(t)", t.clone(), rpm.clone())],
    ));
    out.data.push(DataBlock {
        name: "Drehzahl".into(),
        columns: vec![("Zeit [s]".into(), t.clone()), ("Drehzahl [1/min]".into(), rpm.clone())],
        chart: true,
        log_y: false,
    });
    Ok((t, rpm, out))
}

#[derive(Clone, Debug)]
pub struct StepMetrics {
    pub initial: f64,
    pub final_value: f64,
    pub t10: f64,
    pub t50: f64,
    pub t90: f64,
    pub rise_time: f64,
    pub overshoot_percent: f64,
    pub peak: f64,
    pub peak_time: f64,
    pub settling_time: f64,
}

/// Kennwerte einer Sprungantwort. Anfangswert = Mittel der ersten 5 %, Endwert =
/// Mittel der letzten 10 % (oder vorgegeben). Einschwingzeit = Zeit ab dem
/// 10 %-Durchgang, nach der das Signal das Toleranzband (± `band_percent` der
/// Sprunghöhe um den Endwert) nicht mehr verlässt.
pub fn step_metrics(sig: &Signal, band_percent: f64, final_override: Option<f64>) -> Result<StepMetrics> {
    let x = &sig.values;
    let n = x.len();
    ensure!(n >= 20, "Zu wenige Werte für eine Sprungantwort");
    let initial = dsp::mean(&x[..(n / 20).max(1)]);
    let final_value = final_override.unwrap_or_else(|| dsp::mean(&x[n - (n / 10).max(1)..]));
    let h = final_value - initial;
    ensure!(
        h.abs() > 1e-12 * (initial.abs() + final_value.abs() + 1.0),
        "Kein Sprung erkennbar (Anfangs- = Endwert)"
    );
    // normierte Antwort 0 → 1
    let y: Vec<f64> = x.iter().map(|v| (v - initial) / h).collect();
    let cross = |lvl: f64| -> Option<f64> {
        (1..n)
            .find(|&i| y[i - 1] < lvl && y[i] >= lvl)
            .map(|i| (i - 1) as f64 + frac(y[i - 1], y[i], lvl))
    };
    let (Some(i10), Some(i50), Some(i90)) = (cross(0.1), cross(0.5), cross(0.9)) else {
        bail!("Sprungantwort erreicht 10/50/90 % der Sprunghöhe nicht");
    };
    let start = i10.floor() as usize;
    let (pk, _) = y[start..]
        .iter()
        .enumerate()
        .fold((0usize, f64::MIN), |a, (i, v)| if *v > a.1 { (i, *v) } else { a });
    let pk = pk + start;
    let band = band_percent / 100.0;
    let last_out = (start..n).rev().find(|&i| (y[i] - 1.0).abs() > band);
    let settling = match last_out {
        Some(i) if i + 1 < n => (i + 1) as f64 - i10,
        Some(_) => f64::NAN, // verlässt das Band bis zum Ende
        None => 0.0,
    };
    let to_t = |i: f64| sig.t0 + i / sig.fs;
    Ok(StepMetrics {
        initial,
        final_value,
        t10: to_t(i10),
        t50: to_t(i50),
        t90: to_t(i90),
        rise_time: (i90 - i10) / sig.fs,
        overshoot_percent: (100.0 * (y[pk] - 1.0)).max(0.0),
        peak: x[pk],
        peak_time: to_t(pk as f64),
        settling_time: settling / sig.fs,
    })
}

pub fn step_response(sig: &Signal, band_percent: f64, final_override: Option<f64>) -> Result<AnalysisOutput> {
    let m = step_metrics(sig, band_percent, final_override)?;
    let u = sig.unit.as_str();
    let mut out = AnalysisOutput::new("Ereignisse", "Sprungantwort", sig.label());
    out.tables.push(Table::key_values(
        "Kennwerte der Sprungantwort",
        vec![
            ("Anfangswert", m.initial.into(), u),
            ("Endwert", m.final_value.into(), u),
            ("Sprunghöhe", (m.final_value - m.initial).into(), u),
            ("Zeitpunkt 10 %", m.t10.into(), "s"),
            ("Totzeit bis 50 % (ab 10 %)", (m.t50 - m.t10).into(), "s"),
            ("Anstiegszeit 10–90 %", m.rise_time.into(), "s"),
            ("Überschwingen", m.overshoot_percent.into(), "%"),
            ("Spitzenwert", m.peak.into(), u),
            ("Zeitpunkt Spitzenwert", m.peak_time.into(), "s"),
            ("Toleranzband", Value::Text(format!("± {} %", fmt_num(band_percent))), ""),
            ("Einschwingzeit (ab 10 %)", m.settling_time.into(), "s"),
        ],
    ));
    if m.settling_time.is_nan() {
        out.summary
            .push("Das Signal bleibt bis zum Messende nicht im Toleranzband – Einschwingzeit nicht bestimmbar.".into());
    }
    out.summary.push(format!(
        "Anstiegszeit {} s, Überschwingen {} %, Einschwingzeit {} s.",
        fmt_num(m.rise_time),
        fmt_num(m.overshoot_percent),
        fmt_num(m.settling_time)
    ));
    let h = m.final_value - m.initial;
    let b = band_percent / 100.0 * h.abs();
    out.plots.push(
        PlotSpec::xy(
            format!("Sprungantwort – {}", sig.name),
            "Zeit [s]",
            sig.y_label(),
            vec![time_series_plot(sig, 4000)],
        )
        .with_hlines(vec![
            (m.final_value, "Endwert".into()),
            (m.final_value + b, String::new()),
            (m.final_value - b, String::new()),
            (m.initial + 0.1 * h, "10 %".into()),
            (m.initial + 0.9 * h, "90 %".into()),
        ])
        .with_vlines(vec![(m.t10, "t10".into()), (m.t90, "t90".into())]),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn sig(values: Vec<f64>, fs: f64) -> Signal {
        Signal {
            name: "x".into(),
            unit: "V".into(),
            values,
            fs,
            t0: 0.0,
            processing: None,
        }
    }

    #[test]
    fn crossings_interpolated() {
        let x = [-1.0, 1.0, -1.0, 1.0];
        let e = rising_edges(&x, 0.0, 0.1);
        assert_eq!(e, vec![0.5, 2.5]);
    }

    #[test]
    fn tacho_rpm() {
        // 2 Impulse/U, 25 Hz Pulsfolge → 12,5 U/s = 750 1/min
        let fs = 10_000.0;
        let x: Vec<f64> = (0..10_000)
            .map(|i| if (2.0 * PI * 25.0 * i as f64 / fs).sin() > 0.0 { 5.0 } else { 0.0 })
            .collect();
        let (_, rpm, _) = tacho_speed(&sig(x, fs), 2.0, None).unwrap();
        let m = dsp::mean(&rpm);
        assert!((m - 750.0).abs() < 1.0, "{m}");
    }

    #[test]
    fn first_order_step() {
        // PT1 mit τ = 0,1 s: Anstiegszeit 10–90 % = τ·ln 9 = 0,2197 s, kein Überschwingen
        let fs = 1000.0;
        let x: Vec<f64> = (0..3000)
            .map(|i| {
                let t = i as f64 / fs - 0.5;
                if t < 0.0 { 0.0 } else { 2.0 * (1.0 - (-t / 0.1).exp()) }
            })
            .collect();
        let m = step_metrics(&sig(x, fs), 2.0, Some(2.0)).unwrap();
        assert!((m.rise_time - 0.2197).abs() < 0.002, "{}", m.rise_time);
        assert!(m.overshoot_percent < 0.01);
        // 2 %-Band: t = τ·ln 50 = 0,391 s ab Sprung, 10 % bei τ·ln(1/0,9) = 0,0105 s
        assert!((m.settling_time - (0.391 - 0.0105)).abs() < 0.003, "{}", m.settling_time);
    }

    #[test]
    fn threshold_counts() {
        let fs = 100.0;
        let x: Vec<f64> = (0..400).map(|i| (2.0 * PI * 1.0 * i as f64 / fs).sin()).collect();
        let out = threshold_events(&sig(x, fs), 0.5, true, 0.0);
        assert_eq!(out.tables[1].rows.len(), 4);
    }
}
