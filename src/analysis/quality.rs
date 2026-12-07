//! Signalqualität (SNR, THD, Drift, Offset, Rauschboden) und automatische Bewertung.

use crate::dsp::{self, special, window::Window};
use crate::report::{AnalysisOutput, Table, Value, fmt_num};

use super::{Signal, anomaly, frequency};

#[derive(Clone, Debug, Default)]
pub struct Quality {
    pub snr_db: f64,
    pub thd_percent: f64,
    pub drift_total: f64,
    pub drift_per_s: f64,
    pub offset: f64,
    pub baseline: f64,
    pub noise_floor: f64,
    pub outliers: usize,
    pub clipping_percent: f64,
}

pub fn assess(sig: &Signal) -> Quality {
    let x = &sig.values;
    let sp = frequency::spectrum(x, sig.fs, Window::Hann, 5);
    let power: Vec<f64> = sp.amp.iter().map(|a| a * a / 2.0).collect();
    // Signalband: Grundwelle ± max(2 %, 3 Bins) (Hann-Fenster verbreitert den Peak)
    let half = (sp.dominant_freq * 0.02).max(3.0 * sp.df);
    let (mut ps, mut pn) = (0.0, 0.0);
    for (f, p) in sp.freq.iter().zip(&power).skip(1) {
        if (f - sp.dominant_freq).abs() <= half {
            ps += p;
        } else {
            pn += p;
        }
    }
    let snr_db = if pn > 0.0 { 10.0 * (ps / pn).log10() } else { f64::INFINITY };
    let thd = if sp.dominant_amp > 0.0 {
        100.0 * sp.harmonics.iter().map(|h| h.amplitude.powi(2)).sum::<f64>().sqrt() / sp.dominant_amp
    } else {
        f64::NAN
    };
    let (slope, _) = dsp::linear_fit(x);
    let sorted_amp = special::sorted_copy(&sp.amp);
    let thr = special::percentile_sorted(&sorted_amp, 25.0);
    let low: Vec<f64> = sp.amp.iter().copied().filter(|a| *a <= thr).collect();
    let (lo, hi) = dsp::min_max(x);
    let at_limits = x.iter().filter(|v| **v == lo || **v == hi).count();
    Quality {
        snr_db,
        thd_percent: thd,
        drift_total: slope * (x.len() - 1) as f64,
        drift_per_s: slope * sig.fs,
        offset: dsp::mean(x),
        baseline: special::percentile_sorted(&special::sorted_copy(x), 10.0),
        noise_floor: dsp::mean(&low),
        outliers: anomaly::zscore(x, 3.0).len(),
        clipping_percent: 100.0 * at_limits as f64 / x.len() as f64,
    }
}

#[derive(Clone, Debug)]
pub struct Assessment {
    pub score: f64,
    pub noise: &'static str,
    pub drift: &'static str,
    pub quality: &'static str,
    pub recommendation: &'static str,
    pub notes: Vec<String>,
}

pub fn evaluate(sig: &Signal, q: &Quality, drift_threshold: f64) -> Assessment {
    let (lo, hi) = dsp::min_max(&sig.values);
    let range = if hi > lo { hi - lo } else { 1.0 };
    let drift_ratio = q.drift_total.abs() / range;
    let mut score = 100.0;
    score -= if q.snr_db.is_finite() { (20.0 - q.snr_db).max(0.0) * 1.5 } else { 0.0 };
    score -= (drift_ratio / drift_threshold * 10.0).min(30.0);
    // Ausreißer relativ zur Signallänge bewerten (bei 1 Mio. Werten sind 5 Ausreißer unkritisch)
    let outlier_pct = 100.0 * q.outliers as f64 / sig.values.len() as f64;
    score -= (outlier_pct * 20.0).min(30.0);
    let mut notes = Vec::new();
    if q.clipping_percent > 0.5 {
        score -= 20.0;
        notes.push(format!(
            "{} % der Werte liegen exakt auf Minimum/Maximum – Übersteuerung (Clipping) des Messbereichs prüfen.",
            fmt_num(q.clipping_percent)
        ));
    }
    let score = score.clamp(0.0, 100.0);
    Assessment {
        score,
        noise: if q.snr_db > 30.0 {
            "niedrig"
        } else if q.snr_db > 15.0 {
            "mittel"
        } else {
            "hoch"
        },
        drift: if drift_ratio < drift_threshold { "keine" } else { "vorhanden" },
        quality: if score >= 90.0 {
            "sehr gut"
        } else if score >= 75.0 {
            "gut"
        } else if score >= 50.0 {
            "ausreichend"
        } else {
            "mangelhaft"
        },
        recommendation: if score >= 75.0 {
            "Sensor geeignet für Serienprüfung"
        } else if score >= 50.0 {
            "Sensor bedingt geeignet – erneute Prüfung empfohlen"
        } else {
            "Sensor nicht geeignet – Ursachenanalyse erforderlich"
        },
        notes,
    }
}

pub fn quality_analysis(sig: &Signal) -> AnalysisOutput {
    let q = assess(sig);
    let a = evaluate(sig, &q, 0.05);
    let u = sig.unit.as_str();
    let mut out = AnalysisOutput::new("Signalqualität", "Signalqualität und Bewertung", sig.label());
    out.tables.push(Table::key_values(
        "Signalqualität",
        vec![
            ("Signal-Rausch-Abstand (SNR)", q.snr_db.into(), "dB"),
            ("Klirrfaktor (THD)", q.thd_percent.into(), "%"),
            ("Drift über Messdauer", q.drift_total.into(), u),
            ("Driftrate", Value::Num(q.drift_per_s), &format!("{u}/s")),
            ("Offset (Mittelwert)", q.offset.into(), u),
            ("Grundlinie (10 %-Quantil)", q.baseline.into(), u),
            ("Rauschboden (Spektrum)", q.noise_floor.into(), u),
            ("Ausreißer (|z| > 3)", q.outliers.into(), ""),
            ("Werte am Messbereichsrand", q.clipping_percent.into(), "%"),
        ],
    ));
    out.tables.push(Table::key_values(
        "Automatische Bewertung",
        vec![
            ("Qualitätsscore", a.score.into(), "%"),
            ("Rauschen", a.noise.into(), ""),
            ("Drift", a.drift.into(), ""),
            ("Signalqualität", a.quality.into(), ""),
            ("Empfehlung", a.recommendation.into(), ""),
        ],
    ));
    out.summary
        .push(format!("Qualitätsscore {} % – {}. {}", fmt_num(a.score), a.quality, a.recommendation));
    out.summary.extend(a.notes);
    out
}
