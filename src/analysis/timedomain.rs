//! Zeitbereich: Kennwerte (RMS, Scheitelfaktor …), Peaks, Trend, Hüllkurve,
//! Autokorrelation.

use crate::dsp::{self, peaks};
use crate::report::{AnalysisOutput, PlotSpec, Series, SeriesStyle, Table, Value, fmt_num};

use super::{Signal, time_series_plot};

#[derive(Clone, Debug, Default)]
pub struct Characteristics {
    pub mean: f64,
    pub rms: f64,
    pub rms_ac: f64,
    pub peak: f64,
    pub peak_to_peak: f64,
    pub crest: f64,
    pub impulse: f64,
    pub form: f64,
    pub clearance: f64,
    pub kurtosis: f64,
    pub peak_count: usize,
}

pub fn characteristics(x: &[f64]) -> Characteristics {
    if x.is_empty() {
        return Characteristics::default();
    }
    let mean = dsp::mean(x);
    let rms = dsp::rms(x);
    let ac: Vec<f64> = x.iter().map(|v| v - mean).collect();
    let rms_ac = dsp::rms(&ac);
    let peak = dsp::max_abs(x);
    let (lo, hi) = dsp::min_max(x);
    let mean_abs = x.iter().map(|v| v.abs()).sum::<f64>() / x.len() as f64;
    let sqrt_mean = (x.iter().map(|v| v.abs().sqrt()).sum::<f64>() / x.len() as f64).powi(2);
    let m2 = ac.iter().map(|v| v * v).sum::<f64>() / x.len() as f64;
    let m4 = ac.iter().map(|v| v.powi(4)).sum::<f64>() / x.len() as f64;
    Characteristics {
        mean,
        rms,
        rms_ac,
        peak,
        peak_to_peak: hi - lo,
        crest: if rms > 0.0 { peak / rms } else { 0.0 },
        impulse: if mean_abs > 0.0 { peak / mean_abs } else { 0.0 },
        form: if mean_abs > 0.0 { rms / mean_abs } else { 0.0 },
        clearance: if sqrt_mean > 0.0 { peak / sqrt_mean } else { 0.0 },
        kurtosis: if m2 > 0.0 { m4 / (m2 * m2) } else { 0.0 },
        peak_count: peaks::find_peaks(x, &Default::default()).len(),
    }
}

/// Kennwerte eines Kanals inkl. Zeitverlauf.
pub fn time_domain(sig: &Signal) -> AnalysisOutput {
    let c = characteristics(&sig.values);
    let u = sig.unit.as_str();
    let mut out = AnalysisOutput::new("Zeitbereich", "Zeitbereichs-Kennwerte", sig.label());
    out.tables.push(Table::key_values(
        "Kennwerte",
        vec![
            ("Dauer", Value::Num(sig.duration()), "s"),
            ("Abtastrate", Value::Num(sig.fs), "Hz"),
            ("Mittelwert (DC)", c.mean.into(), u),
            ("Effektivwert (RMS)", c.rms.into(), u),
            ("Effektivwert AC (ohne DC)", c.rms_ac.into(), u),
            ("Spitzenwert |x|max", c.peak.into(), u),
            ("Spitze-Spitze", c.peak_to_peak.into(), u),
            ("Scheitelfaktor (Crest)", c.crest.into(), ""),
            ("Impulsfaktor", c.impulse.into(), ""),
            ("Formfaktor", c.form.into(), ""),
            ("Spielraumfaktor (Clearance)", c.clearance.into(), ""),
            ("Kurtosis (Normalverteilung = 3)", c.kurtosis.into(), ""),
            ("Anzahl lokaler Maxima", c.peak_count.into(), ""),
        ],
    ));
    if c.kurtosis > 4.0 {
        out.summary.push(format!(
            "Kurtosis {} > 4: impulsartige Anteile (z. B. Stöße, Lagerschaden im Frühstadium) wahrscheinlich.",
            fmt_num(c.kurtosis)
        ));
    }
    if c.crest > 6.0 {
        out.summary.push(format!("Scheitelfaktor {} > 6: ausgeprägte Spitzen.", fmt_num(c.crest)));
    }
    out.plots.push(PlotSpec::xy(
        format!("Zeitsignal – {}", sig.name),
        "Zeit [s]",
        sig.y_label(),
        vec![time_series_plot(sig, 4000)],
    ));
    out
}

/// Peak-Analyse mit Höhe, Breite, Prominenz, Abstand und Energie je Peak.
pub fn peak_analysis(sig: &Signal, opt: &peaks::PeakOptions) -> AnalysisOutput {
    let x = &sig.values;
    let pk = peaks::find_peaks(x, opt);
    let mut out = AnalysisOutput::new("Zeitbereich", "Peak-Analyse", sig.label());
    out.summary.push(format!("{} Peaks gefunden.", pk.len()));
    if pk.len() > 1 {
        let d: Vec<f64> = pk.windows(2).map(|w| (w[1].index - w[0].index) as f64 / sig.fs).collect();
        let mean_d = dsp::mean(&d);
        out.summary.push(format!(
            "Mittlerer Peak-Abstand {} s (entspricht {} Hz).",
            fmt_num(mean_d),
            fmt_num(1.0 / mean_d)
        ));
    }
    let mut t = Table::new(
        "Peaks",
        &[
            "Nr.",
            "Index",
            "Zeit [s]",
            "Höhe",
            "Prominenz",
            "Breite [s]",
            "Abstand zum vorigen [s]",
            "Energie Σx²",
        ],
    );
    for (i, p) in pk.iter().enumerate() {
        let half = (p.width / 2.0).round().max(1.0) as usize;
        let lo = p.index.saturating_sub(half);
        let hi = (p.index + half + 1).min(x.len());
        let energy: f64 = x[lo..hi].iter().map(|v| v * v).sum();
        let dist = if i > 0 { (p.index - pk[i - 1].index) as f64 / sig.fs } else { f64::NAN };
        t.push(vec![
            Value::Int(i as i64 + 1),
            Value::Int(p.index as i64),
            Value::Num(sig.t0 + p.index as f64 / sig.fs),
            Value::Num(p.height),
            Value::Num(p.prominence),
            Value::Num(p.width / sig.fs),
            Value::Num(dist),
            Value::Num(energy),
        ]);
    }
    out.tables.push(t);
    let px: Vec<f64> = pk.iter().map(|p| sig.t0 + p.index as f64 / sig.fs).collect();
    let py: Vec<f64> = pk.iter().map(|p| p.height).collect();
    out.plots.push(PlotSpec::xy(
        format!("Peaks – {}", sig.name),
        "Zeit [s]",
        sig.y_label(),
        vec![time_series_plot(sig, 4000), Series::line("Peaks", px, py).with_style(SeriesStyle::Points)],
    ));
    out
}

/// Linearer Trend und gleitender Mittelwert.
pub fn trend(sig: &Signal, window_s: f64) -> AnalysisOutput {
    let x = &sig.values;
    let (slope, icpt) = dsp::linear_fit(x);
    let win = ((window_s * sig.fs) as usize).max(1);
    let ma = dsp::filter::smooth::moving_average(x, win);
    let t = sig.time();
    let lin: Vec<f64> = (0..x.len()).map(|i| icpt + slope * i as f64).collect();
    let mut out = AnalysisOutput::new("Zeitbereich", "Trend", sig.label());
    let u = sig.unit.as_str();
    out.tables.push(Table::key_values(
        "Trend",
        vec![
            ("Steigung", Value::Num(slope * sig.fs), &format!("{u}/s")),
            ("Änderung über Messdauer", Value::Num(slope * (x.len() - 1) as f64), u),
            ("Startwert (Regression)", Value::Num(icpt), u),
            ("Fenster gleitender Mittelwert", Value::Num(window_s), "s"),
        ],
    ));
    let (tx, ty) = dsp::decimate_minmax(&t, &ma, 3000);
    out.plots.push(PlotSpec::xy(
        format!("Trend – {}", sig.name),
        "Zeit [s]",
        sig.y_label(),
        vec![
            time_series_plot(sig, 3000),
            Series::line(format!("Gleitender Mittelwert ({} s)", fmt_num(window_s)), tx, ty),
            Series::line("Linearer Trend", vec![t[0], *t.last().unwrap()], vec![lin[0], *lin.last().unwrap()]),
        ],
    ));
    out
}

/// Hüllkurve (Hilbert) im Zeitbereich.
pub fn envelope(sig: &Signal) -> AnalysisOutput {
    let env = dsp::hilbert::envelope(&dsp::detrend_constant(&sig.values));
    let mut out = AnalysisOutput::new("Zeitbereich", "Hüllkurve", sig.label());
    let t = sig.time();
    let (ex, ey) = dsp::decimate_minmax(&t, &env, 3000);
    out.tables.push(Table::key_values(
        "Hüllkurve",
        vec![
            ("Maximum", dsp::min_max(&env).1.into(), sig.unit.as_str()),
            ("Mittelwert", dsp::mean(&env).into(), sig.unit.as_str()),
        ],
    ));
    out.plots.push(PlotSpec::xy(
        format!("Hüllkurve – {}", sig.name),
        "Zeit [s]",
        sig.y_label(),
        vec![time_series_plot(sig, 3000), Series::line("Hüllkurve", ex, ey)],
    ));
    out
}

/// Autokorrelation (Periodizität erkennen).
pub fn autocorrelation(sig: &Signal) -> AnalysisOutput {
    let r = dsp::correlation::autocorr(&sig.values);
    let max_lag = r.len().min((sig.fs * 2.0) as usize).max(10).min(r.len());
    let lags: Vec<f64> = (0..max_lag).map(|k| k as f64 / sig.fs).collect();
    let mut out = AnalysisOutput::new("Zeitbereich", "Autokorrelation", sig.label());
    // erstes Maximum nach dem ersten Nulldurchgang = Periode
    if let Some(z) = r.iter().position(|v| *v < 0.0) {
        let pk = peaks::find_peaks(&r[z..max_lag], &Default::default());
        if let Some(best) = pk.iter().max_by(|a, b| a.height.total_cmp(&b.height)) {
            let period = (z + best.index) as f64 / sig.fs;
            out.summary.push(format!(
                "Dominante Periode {} s ({} Hz), Korrelation {}.",
                fmt_num(period),
                fmt_num(1.0 / period),
                fmt_num(best.height)
            ));
        }
    }
    let (lx, ly) = dsp::decimate_minmax(&lags, &r[..max_lag], 3000);
    out.plots.push(PlotSpec::xy(
        format!("Autokorrelation – {}", sig.name),
        "Verschiebung [s]",
        "Korrelation",
        vec![Series::line("r(τ)", lx, ly)],
    ));
    out
}
