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
    let mut out = AnalysisOutput::new(
        tr!("Zeitbereich", "Time domain"),
        tr!("Zeitbereichs-Kennwerte", "Time-domain metrics"),
        sig.label(),
    );
    out.tables.push(Table::key_values(
        tr!("Kennwerte", "Metrics"),
        vec![
            (tr!("Dauer", "Duration"), Value::Num(sig.duration()), "s"),
            (tr!("Abtastrate", "Sampling rate"), Value::Num(sig.fs), "Hz"),
            (tr!("Mittelwert (DC)", "Mean (DC)"), c.mean.into(), u),
            (tr!("Effektivwert (RMS)", "RMS"), c.rms.into(), u),
            (tr!("Effektivwert AC (ohne DC)", "AC RMS (excluding DC)"), c.rms_ac.into(), u),
            (tr!("Spitzenwert |x|max", "Peak value |x|max"), c.peak.into(), u),
            (tr!("Spitze-Spitze", "Peak to peak"), c.peak_to_peak.into(), u),
            (tr!("Scheitelfaktor (Crest)", "Crest factor"), c.crest.into(), ""),
            (tr!("Impulsfaktor", "Impulse factor"), c.impulse.into(), ""),
            (tr!("Formfaktor", "Form factor"), c.form.into(), ""),
            (tr!("Spielraumfaktor (Clearance)", "Clearance factor"), c.clearance.into(), ""),
            (
                tr!("Kurtosis (Normalverteilung = 3)", "Kurtosis (normal distribution = 3)"),
                c.kurtosis.into(),
                "",
            ),
            (tr!("Anzahl lokaler Maxima", "Local maximum count"), c.peak_count.into(), ""),
        ],
    ));
    if c.kurtosis > 4.0 {
        out.summary.push(tr_fmt!(
            "Kurtosis {} > 4: impulsartige Anteile (z. B. Stöße, Lagerschaden im Frühstadium) wahrscheinlich.",
            "Kurtosis {} > 4: impulsive components (e.g. impacts or early bearing damage) are likely.",
            fmt_num(c.kurtosis)
        ));
    }
    if c.crest > 6.0 {
        out.summary.push(tr_fmt!(
            "Scheitelfaktor {} > 6: ausgeprägte Spitzen.",
            "Crest factor {} > 6: pronounced peaks.",
            fmt_num(c.crest)
        ));
    }
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Zeitsignal – {}", "Time signal – {}", sig.name),
        tr!("Zeit [s]", "Time [s]"),
        sig.y_label(),
        vec![time_series_plot(sig, 4000)],
    ));
    out
}

/// Peak-Analyse mit Höhe, Breite, Prominenz, Abstand und Energie je Peak.
pub fn peak_analysis(sig: &Signal, opt: &peaks::PeakOptions) -> AnalysisOutput {
    let x = &sig.values;
    let pk = peaks::find_peaks(x, opt);
    let mut out = AnalysisOutput::new(tr!("Zeitbereich", "Time domain"), tr!("Peak-Analyse", "Peak analysis"), sig.label());
    out.summary.push(tr_fmt!("{} Peaks gefunden.", "{} peaks found.", pk.len()));
    if pk.len() > 1 {
        let d: Vec<f64> = pk.windows(2).map(|w| (w[1].index - w[0].index) as f64 / sig.fs).collect();
        let mean_d = dsp::mean(&d);
        out.summary.push(tr_fmt!(
            "Mittlerer Peak-Abstand {} s (entspricht {} Hz).",
            "Mean peak spacing {} s (equivalent to {} Hz).",
            fmt_num(mean_d),
            fmt_num(1.0 / mean_d)
        ));
    }
    let mut t = Table::new(
        "Peaks",
        &[
            tr!("Nr.", "No."),
            "Index",
            tr!("Zeit [s]", "Time [s]"),
            tr!("Höhe", "Height"),
            tr!("Prominenz", "Prominence"),
            tr!("Breite [s]", "Width [s]"),
            tr!("Abstand zum vorigen [s]", "Spacing from previous peak [s]"),
            tr!("Energie Σx²", "Energy Σx²"),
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
        tr!("Zeit [s]", "Time [s]"),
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
    let mut out = AnalysisOutput::new(tr!("Zeitbereich", "Time domain"), "Trend", sig.label());
    let u = sig.unit.as_str();
    out.tables.push(Table::key_values(
        "Trend",
        vec![
            (tr!("Steigung", "Slope"), Value::Num(slope * sig.fs), &format!("{u}/s")),
            (
                tr!("Änderung über Messdauer", "Change over measurement duration"),
                Value::Num(slope * (x.len() - 1) as f64),
                u,
            ),
            (tr!("Startwert (Regression)", "Initial value (regression)"), Value::Num(icpt), u),
            (tr!("Fenster gleitender Mittelwert", "Moving-average window"), Value::Num(window_s), "s"),
        ],
    ));
    let (tx, ty) = dsp::decimate_minmax(&t, &ma, 3000);
    out.plots.push(PlotSpec::xy(
        format!("Trend – {}", sig.name),
        tr!("Zeit [s]", "Time [s]"),
        sig.y_label(),
        vec![
            time_series_plot(sig, 3000),
            Series::line(tr_fmt!("Gleitender Mittelwert ({} s)", "Moving average ({} s)", fmt_num(window_s)), tx, ty),
            Series::line(
                tr!("Linearer Trend", "Linear trend"),
                vec![t[0], *t.last().unwrap()],
                vec![lin[0], *lin.last().unwrap()],
            ),
        ],
    ));
    out
}

/// Hüllkurve (Hilbert) im Zeitbereich.
pub fn envelope(sig: &Signal) -> AnalysisOutput {
    let env = dsp::hilbert::envelope(&dsp::detrend_constant(&sig.values));
    let mut out = AnalysisOutput::new(tr!("Zeitbereich", "Time domain"), tr!("Hüllkurve", "Envelope"), sig.label());
    let t = sig.time();
    let (ex, ey) = dsp::decimate_minmax(&t, &env, 3000);
    out.tables.push(Table::key_values(
        tr!("Hüllkurve", "Envelope"),
        vec![
            ("Maximum", dsp::min_max(&env).1.into(), sig.unit.as_str()),
            (tr!("Mittelwert", "Mean"), dsp::mean(&env).into(), sig.unit.as_str()),
        ],
    ));
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Hüllkurve – {}", "Envelope – {}", sig.name),
        tr!("Zeit [s]", "Time [s]"),
        sig.y_label(),
        vec![time_series_plot(sig, 3000), Series::line(tr!("Hüllkurve", "Envelope"), ex, ey)],
    ));
    out
}

/// Autokorrelation (Periodizität erkennen).
pub fn autocorrelation(sig: &Signal) -> AnalysisOutput {
    let r = dsp::correlation::autocorr(&sig.values);
    let max_lag = r.len().min((sig.fs * 2.0) as usize).max(10).min(r.len());
    let lags: Vec<f64> = (0..max_lag).map(|k| k as f64 / sig.fs).collect();
    let mut out = AnalysisOutput::new(tr!("Zeitbereich", "Time domain"), tr!("Autokorrelation", "Autocorrelation"), sig.label());
    // erstes Maximum nach dem ersten Nulldurchgang = Periode
    let period_peak = r[..max_lag].iter().position(|v| *v < 0.0).and_then(|z| {
        peaks::find_peaks(&r[z..max_lag], &Default::default())
            .into_iter()
            .max_by(|a, b| a.height.total_cmp(&b.height))
            .map(|best| (z + best.index, best.height))
    });
    if let Some((index, height)) = period_peak {
        let period = index as f64 / sig.fs;
        out.summary.push(tr_fmt!(
            "Dominante Periode {} s ({} Hz), Korrelation {}.",
            "Dominant period {} s ({} Hz), correlation {}.",
            fmt_num(period),
            fmt_num(1.0 / period),
            fmt_num(height)
        ));
    } else {
        out.summary.push(
            tr!(
                "Im dargestellten Verschiebungsbereich konnte keine Periode bestimmt werden.",
                "No period could be estimated within the displayed lag range."
            )
            .into(),
        );
    }
    let (lx, ly) = dsp::decimate_minmax(&lags, &r[..max_lag], 3000);
    out.plots.push(PlotSpec::xy(
        tr_fmt!("Autokorrelation – {}", "Autocorrelation – {}", sig.name),
        tr!("Verschiebung [s]", "Lag [s]"),
        tr!("Korrelation", "Correlation"),
        vec![Series::line("r(τ)", lx, ly)],
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autocorrelation_slow_sine_reports_no_period_in_displayed_range() {
        let fs = 100.0;
        let sig = Signal {
            name: "Slow sine".into(),
            unit: "V".into(),
            values: (0..6000).map(|i| (std::f64::consts::TAU * 0.1 * i as f64 / fs).sin()).collect(),
            fs,
            t0: 0.0,
            processing: None,
        };
        let result = autocorrelation(&sig);
        assert_eq!(result.plots.len(), 1);
        assert!(
            result
                .summary
                .iter()
                .any(|message| message.contains("keine Periode") || message.contains("No period"))
        );
    }
}
